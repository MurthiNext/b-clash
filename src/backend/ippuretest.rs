use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::{StreamExt, stream};
use reqwest::{Client, Proxy as HttpProxy};
use serde::Deserialize;
use serde_json::json;
use serde_yaml_ng::{Mapping, Value};
use tokio::{net::TcpStream, time};

use super::{Context, Paths, process::Process};
use crate::{
    domain::{Catalog, IpPurity, NoticeKind, ProxyProviders, TestProgress},
    i18n,
    settings::IpPuritySite,
};

const IPPURE_URL: &str = "https://my.ippure.com/v1/info";
const PING0_URL: &str = "https://ping0.cc/";
const TIMEOUT: Duration = Duration::from_secs(12);
const START_TIMEOUT: Duration = Duration::from_secs(15);
const LOG_TAIL_LINES: usize = 5;
const LOG_TAIL_CHARS: usize = 600;
const CONCURRENCY: usize = 8;
const MAX_RESPONSE: usize = 1024 * 1024;
const CACHE: &str = "ip-purity.json";

pub(super) fn load(paths: &Paths, context: &Context) {
    let result = File::open(paths.config_dir.join(CACHE))
        .and_then(|file| serde_json::from_reader(BufReader::new(file)).map_err(io::Error::from));
    match result {
        Ok(results) => context.update(|state| state.ip_purity = results),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => context.notify(
            NoticeKind::Error,
            i18n::format("bclash.ippuretest.cache_read", &[&error.kind()]),
        ),
    }
}

pub(super) async fn run(
    paths: &Paths,
    context: &Context,
    site: IpPuritySite,
    config_source: Arc<[u8]>,
    catalog: Catalog,
    providers: ProxyProviders,
    targets: Vec<(String, Option<String>)>,
) -> Result<(), String> {
    if targets.is_empty() {
        return Err(i18n::get("bclash.ippuretest.no_targets").to_owned());
    }
    let root = paths.work.clone();
    let probe_targets = targets.clone();
    let probe = tokio::task::spawn_blocking(move || {
        prepare(&root, &config_source, &catalog, &providers, &probe_targets)
    })
    .await
    .map_err(|error| i18n::format("bclash.ippuretest.prepare", &[&error]))?;
    let ProbeConfig {
        work: staging,
        path,
        address,
        password,
    } = probe.map_err(|error| i18n::format("bclash.ippuretest.prepare", &[&error.kind()]))?;
    let log = staging.path().join("startup.log");
    let mut process = Process::spawn(
        &paths.binary(),
        staging.path(),
        &path,
        None,
        Some(&log),
        #[cfg(windows)]
        false,
    )
    .await
    .map_err(|error| i18n::format("bclash.ippuretest.prepare", &[&error.kind()]))?;
    let ready = time::timeout(START_TIMEOUT, async {
        while TcpStream::connect(address).await.is_err() {
            time::sleep(Duration::from_millis(80)).await;
        }
    });
    let ready = tokio::select! {
        biased;
        status = process.wait() => {
            let reason = match status {
                Ok(status) => i18n::format("bclash.ippuretest.start_exit", &[&status]),
                Err(error) => i18n::format("bclash.ippuretest.start_exit", &[&error.kind()]),
            };
            return Err(startup_error(reason, &log));
        }
        result = ready => result.is_ok(),
    };
    if !ready {
        let _ = process.stop().await;
        let reason = i18n::format(
            "bclash.ippuretest.start_timeout",
            &[&START_TIMEOUT.as_secs()],
        );
        return Err(startup_error(reason, &log));
    }

    let total = targets.len();
    let proxy = format!("http://{address}");
    context.update(|state| {
        state.ip_purity_testing = Some(TestProgress {
            total,
            ..TestProgress::default()
        });
    });
    let mut pending = stream::iter(targets.into_iter().enumerate().map(|(index, (name, _))| {
        let proxy = &proxy;
        let password = &password;
        async move {
            let result = query(site, proxy, &format!("node-{index}"), password).await;
            (name, result)
        }
    }))
    .buffer_unordered(CONCURRENCY);
    let mut results = BTreeMap::new();
    let mut last_error = None;
    while let Some((name, result)) = pending.next().await {
        let available = result.is_ok();
        match result {
            Ok(result) => {
                results.insert(name, result);
            }
            Err(error) => last_error = Some(error),
        }
        context.update(|state| {
            if let Some(progress) = &mut state.ip_purity_testing {
                progress.done += 1;
                progress.available += usize::from(available);
            }
        });
    }
    let _ = process.stop().await;
    if results.is_empty()
        && let Some(error) = last_error
    {
        return Err(error);
    }

    let count = results.len();
    let message = if total == 1 {
        let (name, result) = results.first_key_value().expect("A result exists");
        i18n::format("bclash.ippuretest.result", &[&result.score_label(), name])
    } else {
        i18n::format("bclash.ippuretest.completed", &[&count, &total])
    };
    context.update(|state| state.ip_purity.entry(site).or_default().extend(results));
    let results = context.state().ip_purity.clone();
    let config_dir = paths.config_dir.clone();
    let saved = tokio::task::spawn_blocking(move || save(&config_dir, &results))
        .await
        .unwrap_or_else(|error| Err(io::Error::other(error)));
    if let Err(error) = saved {
        context.notify(
            NoticeKind::Error,
            i18n::format("bclash.ippuretest.cache_write", &[&error.kind()]),
        );
    }
    context.notify(NoticeKind::Success, message);
    Ok(())
}

fn startup_error(reason: String, log: &Path) -> String {
    let message = i18n::format("bclash.ippuretest.start", &[&reason]);
    match log_tail(log) {
        Some(tail) => format!("{message}\n{tail}"),
        None => message,
    }
}

fn log_tail(path: &Path) -> Option<String> {
    let text = String::from_utf8_lossy(&fs::read(path).ok()?).into_owned();
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let start = lines.len().saturating_sub(LOG_TAIL_LINES);
    let tail: String = lines[start..]
        .join("\n")
        .chars()
        .take(LOG_TAIL_CHARS)
        .collect();
    (!tail.is_empty()).then_some(tail)
}

fn save(
    config_dir: &Path,
    results: &BTreeMap<IpPuritySite, BTreeMap<String, IpPurity>>,
) -> io::Result<()> {
    let mut staged = tempfile::NamedTempFile::new_in(config_dir)?;
    serde_json::to_writer(&mut staged, results)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist(config_dir.join(CACHE))?;
    Ok(())
}

struct ProbeConfig {
    work: tempfile::TempDir,
    path: PathBuf,
    address: SocketAddr,
    password: String,
}

fn prepare(
    root: &Path,
    config_source: &[u8],
    catalog: &Catalog,
    providers: &ProxyProviders,
    targets: &[(String, Option<String>)],
) -> io::Result<ProbeConfig> {
    let staging = tempfile::Builder::new()
        .prefix("ippure-")
        .tempdir_in(root)?;
    let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = socket.local_addr()?;
    let mut random = [0; 24];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let password: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut source: Value =
        serde_yaml_ng::from_slice(config_source).map_err(|_| io::ErrorKind::InvalidData)?;
    source
        .apply_merge()
        .map_err(|_| io::ErrorKind::InvalidData)?;
    // 临时内核只继承出站配置，不启动用户的监听端口或 TUN。
    let mut config = Mapping::new();
    for key in [
        "proxies",
        "proxy-groups",
        "proxy-providers",
        "rule-providers",
        "hosts",
        "dns",
        "ipv6",
        "interface-name",
        "routing-mark",
        "tcp-concurrent",
        "geodata-mode",
        "geodata-loader",
        "geox-url",
        "global-client-fingerprint",
        "sub-rules",
    ] {
        if let Some(value) = source.get_mut(key) {
            config.insert(key.into(), std::mem::take(value));
        }
    }
    if let Some(dns) = config.get_mut("dns").and_then(Value::as_mapping_mut) {
        dns.remove("listen");
        dns.remove("respect-rules");
    }
    for (key, directory) in [("proxy-providers", "proxies"), ("rule-providers", "rules")] {
        if let Some(entries) = config.get_mut(key).and_then(Value::as_mapping_mut) {
            stage_providers(entries, root, staging.path(), directory)?;
        }
    }
    for file in [
        "GeoIP.dat",
        "GeoSite.dat",
        "geoip.metadb",
        "Country.mmdb",
        "geoip.db",
        "ASN.mmdb",
        "BundleMRS.7z",
    ] {
        let source = root.join(file);
        if source.is_file() {
            let target = staging.path().join(file);
            // geo 数据库只读，硬链接避免每次测试复制几十 MB。
            if fs::hard_link(&source, &target).is_err() {
                fs::copy(&source, target)?;
            }
        }
    }

    let to_yaml = |value| serde_yaml_ng::to_value(value).expect("Probe config is serializable");
    let groups = config
        .entry("proxy-groups".into())
        .or_insert_with(|| Value::Sequence(Vec::new()));
    let groups = groups.as_sequence_mut().ok_or(io::ErrorKind::InvalidData)?;
    let alias = |index| format!("__bclash_purity_{}_{index}", address.port());
    let mut pinned = Vec::new();
    for group in groups.iter_mut().filter_map(Value::as_mapping_mut) {
        let current = group
            .get("name")
            .and_then(Value::as_str)
            .and_then(|name| catalog.proxies.get(name))
            .map(|proxy| proxy.now.as_str())
            .filter(|name| !name.is_empty());
        if let Some(name) = current {
            let selected = if catalog.proxies.contains_key(name) {
                name.to_owned()
            } else if let Some(provider) = providers.provider(name) {
                let id = alias(targets.len() + pinned.len());
                pinned.push(to_yaml(probe_group(&id, name, Some(provider))));
                id
            } else {
                continue;
            };
            *group = to_yaml(probe_group(
                group
                    .get("name")
                    .and_then(Value::as_str)
                    .expect("Named group"),
                &selected,
                None,
            ))
            .as_mapping()
            .expect("Group mapping")
            .clone();
        } else if matches!(
            group.get("type").and_then(Value::as_str),
            Some("url-test" | "fallback" | "load-balance")
        ) {
            group.insert("type".into(), "select".into());
            group.remove("interval");
        }
    }
    groups.extend(pinned);
    let mut users = Vec::new();
    let mut rules = Vec::new();
    for (index, (name, provider)) in targets.iter().enumerate() {
        let user = format!("node-{index}");
        let group = alias(index);
        groups.push(to_yaml(probe_group(&group, name, provider.as_deref())));
        rules.push(format!("IN-USER,{user},{group}"));
        users.push(json!({"username": user, "password": password}));
    }
    rules.push("MATCH,REJECT".to_owned());
    config.insert("rules".into(), to_yaml(json!(rules)));
    config.insert(
        "listeners".into(),
        to_yaml(json!([{
            "name": "bclash-ippure",
            "type": "http",
            "listen": "127.0.0.1",
            "port": address.port(),
            "users": users,
        }])),
    );
    config.insert(
        "profile".into(),
        to_yaml(json!({"store-selected": false, "store-fake-ip": false})),
    );
    config.insert("mode".into(), "rule".into());
    // 保留错误日志，启动失败时可以从临时日志中提取原因。
    config.insert("log-level".into(), "error".into());
    let path = staging.path().join("config.yaml");
    serde_yaml_ng::to_writer(File::create(&path)?, &config)
        .map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(ProbeConfig {
        work: staging,
        path,
        address,
        password,
    })
}

fn probe_group(group: &str, name: &str, provider: Option<&str>) -> serde_json::Value {
    if let Some(provider) = provider {
        let mut filter = String::from(r"\A");
        for ch in name.chars() {
            if ch == '`' {
                filter.push_str(r"\x60");
            } else {
                if r"\.^$|?*+()[]{}".contains(ch) {
                    filter.push('\\');
                }
                filter.push(ch);
            }
        }
        filter.push_str(r"\z");
        json!({"name": group, "type": "select", "use": [provider], "filter": filter, "empty-fallback": "REJECT"})
    } else {
        json!({"name": group, "type": "select", "proxies": [name], "empty-fallback": "REJECT"})
    }
}

fn stage_providers(
    entries: &mut Mapping,
    source: &Path,
    work: &Path,
    directory: &str,
) -> io::Result<()> {
    for (index, provider) in entries
        .values_mut()
        .filter_map(Value::as_mapping_mut)
        .enumerate()
    {
        provider.remove("health-check");
        provider.remove("interval");
        let kind = provider.get("type").and_then(Value::as_str);
        if !matches!(kind, Some("file" | "http")) {
            continue;
        }
        let configured_path = provider
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty());
        let path = configured_path
            .map(|path| source.join(path))
            .or_else(|| {
                let url = provider.get("url")?.as_str()?;
                Some(
                    source
                        .join(directory)
                        .join(format!("{:x}", md5::compute(url))),
                )
            })
            .ok_or(io::ErrorKind::InvalidData)?;
        let relative = format!("{directory}-{index}");
        match fs::copy(path, work.join(&relative)) {
            Ok(_) => {
                provider.insert("type".into(), "file".into());
                provider.insert("path".into(), relative.into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                provider.insert("type".into(), "inline".into());
                provider
                    .entry("payload".into())
                    .or_insert_with(|| Value::Sequence(Vec::new()));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

async fn query(
    site: IpPuritySite,
    proxy: &str,
    user: &str,
    password: &str,
) -> Result<IpPurity, String> {
    let error = |error: reqwest::Error| {
        i18n::format(
            "bclash.ippuretest.request",
            &[
                &site.label(),
                &error.status().map_or_else(
                    || i18n::get("bclash.ippuretest.network").to_owned(),
                    |status| format!("HTTP {}", status.as_u16()),
                ),
            ],
        )
    };
    let proxy = HttpProxy::all(proxy)
        .map_err(error)?
        .basic_auth(user, password);
    let client = Client::builder()
        .no_proxy()
        .proxy(proxy)
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 4
                && attempt.url().scheme() == "https"
                && attempt.previous().first().is_some_and(|initial| {
                    initial.host_str() == attempt.url().host_str()
                        && initial.port_or_known_default() == attempt.url().port_or_known_default()
                })
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .user_agent(concat!(
            "Mozilla/5.0 (compatible; B-Clash/",
            env!("CARGO_PKG_VERSION"),
            ")"
        ))
        .build()
        .map_err(error)?;
    let url = match site {
        IpPuritySite::Ippure => IPPURE_URL,
        IpPuritySite::Ping0 => PING0_URL,
    };
    let mut response = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            match site {
                IpPuritySite::Ippure => "application/json",
                IpPuritySite::Ping0 => "text/html",
            },
        )
        .send()
        .await
        .map_err(error)?
        .error_for_status()
        .map_err(error)?;
    let decode = || i18n::format("bclash.ippuretest.decode", &[&site.label()]);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(error)? {
        if body.len() + chunk.len() > MAX_RESPONSE {
            return Err(decode());
        }
        body.extend_from_slice(&chunk);
    }
    let result = match site {
        IpPuritySite::Ippure => {
            #[derive(Deserialize)]
            struct Info {
                ip: std::net::IpAddr,
                #[serde(rename = "fraudScore")]
                risk: Option<u8>,
            }
            serde_json::from_slice::<Info>(&body)
                .ok()
                .map(|info| IpPurity {
                    ip: info.ip,
                    risk: info.risk,
                    tested_at: 0,
                })
        }
        IpPuritySite::Ping0 => {
            let page = std::str::from_utf8(&body).map_err(|_| decode())?;
            match parse_ping0(page) {
                None if is_ping0_challenge(page) => {
                    return Err(i18n::get("bclash.ippuretest.ping0_verification").to_owned());
                }
                result => result,
            }
        }
    };
    let mut result = result
        .filter(|result| result.risk.is_none_or(|risk| risk <= 100))
        .ok_or_else(decode)?;
    result.tested_at = unix_now();
    Ok(result)
}

fn is_ping0_challenge(page: &str) -> bool {
    ["window.x", "jskey", "cf-turnstile", "AliyunCaptchaConfig"]
        .iter()
        .any(|marker| page.contains(marker))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn parse_ping0(page: &str) -> Option<IpPurity> {
    let ip = page
        .split_once("window.ip = '")?
        .1
        .split_once('\'')?
        .0
        .parse()
        .ok()?;
    let current = page
        .split_once("class=\"line line-risk\"")
        .and_then(|(_, section)| section.split_once("class=\"riskitem riskcurrent\""));
    let risk = match current {
        Some((_, item)) => Some(
            item.split_once("class=\"value\">")?
                .1
                .split_once('%')?
                .0
                .trim()
                .parse()
                .ok()?,
        ),
        None => None,
    };
    Some(IpPurity {
        ip,
        risk,
        tested_at: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping0_reads_current_risk_and_leaves_unscored_ips_unscored() {
        let page = r#"<div class="line line-risk">
            <div class="riskitem"><span class="value">0%</span></div>
            <div class="riskitem riskcurrent"><span class="value">37%</span></div>
            </div><script>window.ip = '192.0.2.1'</script>"#;
        let scored = parse_ping0(page).unwrap();
        assert_eq!(scored.risk, Some(37));
        assert_eq!(scored.score_label(), "63%");
        let unscored = parse_ping0("window.ip = '2001:db8::1'").unwrap();
        assert_eq!(unscored.risk, None);
        assert_eq!(
            unscored.score_label(),
            i18n::get("bclash.ippuretest.no_score")
        );
        assert!(parse_ping0(r#"<div class="challenge"></div>"#).is_none());
    }

    #[test]
    fn startup_log_tail_keeps_only_the_most_recent_lines() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "1\n2\n3\n4\n5\n6\nfatal: boom\n").unwrap();
        let tail = log_tail(file.path()).unwrap();
        assert!(tail.starts_with("3\n"));
        assert!(tail.ends_with("fatal: boom"));
    }

    #[test]
    fn ping0_recognizes_the_turnstile_challenge_page() {
        let page = r#"<div id="captcha-element" class="cf-turnstile" data-sitekey="key"></div>
            <script>window.AliyunCaptchaConfig = { region: "cn" };</script>"#;
        assert!(parse_ping0(page).is_none());
        assert!(is_ping0_challenge(page));
        assert!(!is_ping0_challenge(
            "<script>window.ip = '192.0.2.1'</script>"
        ));
    }
}
