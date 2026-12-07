use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use eframe::egui;
use futures_util::{StreamExt, stream};
use reqwest::{Method, StatusCode, header::AUTHORIZATION};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::{sync::mpsc, time};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        Error as WsError, Message, client::IntoClientRequest, protocol::WebSocketConfig,
    },
};

use crate::{
    config::Controller,
    core::geo::{self, GeoConfig},
    i18n,
    model::{
        Catalog, Connections, CoreStatus, Dashboard, Feed, GLOBAL_GROUP, LOG_LIMIT, Log, Proxy,
        ProxyProviders, RoutingMode, TOAST_LIMIT, TRAFFIC_SAMPLES, TestProgress, Toast, ToastKind,
        Traffic,
    },
    traffic::TrafficRecorder,
};

#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub enum Selection {
    Choose { group: String, member: String },
    Automatic { group: String },
}

pub struct TestRequest;

const TEST_TIMEOUT: Duration = Duration::from_secs(5);
const TEST_CONCURRENCY: usize = 12;
const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";

#[derive(Clone)]
pub struct Source {
    pub dashboard: Arc<Mutex<Dashboard>>,
    pub repaint: Arc<Mutex<Weak<egui::Context>>>,
    #[cfg(windows)]
    pub updates: Arc<AtomicU64>,
}

impl Source {
    pub fn update(&self, update: impl FnOnce(&mut Dashboard)) {
        update(&mut self.dashboard.lock().expect("Dashboard lock poisoned"));
        #[cfg(windows)]
        self.updates.fetch_add(1, Ordering::Relaxed);
        self.repaint();
    }

    pub fn repaint(&self) {
        let window = self
            .repaint
            .lock()
            .expect("Repaint lock poisoned")
            .upgrade();
        if let Some(window) = window {
            window.request_repaint();
        }
    }

    pub fn notify(&self, kind: ToastKind, text: impl Into<String>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let toast = Toast {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            kind,
            text: text.into(),
            created: std::time::Instant::now(),
            duration: kind.hold(),
            shown_y: None,
        };
        self.update(|data| {
            if data.toasts.len() >= TOAST_LIMIT {
                data.toasts.pop_front();
            }
            data.toasts.push_back(toast);
        });
    }
}

pub struct Api {
    controller: Controller,
    http: reqwest::Client,
}

impl Api {
    pub fn new(controller: Controller) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| i18n::get("bclash.error.controller_connect").to_owned())?;
        Ok(Self { controller, http })
    }

    pub async fn observe(
        &self,
        source: &Source,
        work: &Path,
        commands: &mut mpsc::Receiver<Selection>,
        modes: &mut mpsc::Receiver<RoutingMode>,
        tests: &mut mpsc::Receiver<TestRequest>,
        recorder: &mut TrafficRecorder,
    ) {
        let started = time::Instant::now();
        source.update(|data| {
            data.endpoint = Some(self.controller.endpoint.to_string());
            data.log_level = self.controller.log_level;
            data.log_filter = self.controller.log_level;
        });
        loop {
            match self.get("version").await {
                Ok(version) => {
                    source.update(|data| {
                        data.core = CoreStatus::Running;
                        data.version.update(Ok(version));
                    });
                    break;
                }
                Err(error) if started.elapsed() >= Duration::from_secs(4) => {
                    source.update(|data| data.version.update(Err(error)));
                    time::sleep(Duration::from_secs(2)).await;
                }
                Err(_) => time::sleep(Duration::from_millis(250)).await,
            }
        }
        tokio::join!(
            self.poll(source, "version", 5, |data| &mut data.version),
            self.poll(source, "rules", 15, |data| &mut data.rules),
            self.connections(source, recorder),
            self.poll(source, "providers/proxies", 4, |data| &mut data
                .proxy_providers),
            self.poll(source, "providers/rules", 4, |data| &mut data
                .rule_providers),
            self.proxies(source, commands),
            self.latency_tests(source, tests),
            self.watch_configs(source, work, modes),
            self.stream(source, "traffic", TRAFFIC),
            self.logs(source),
        );
    }

    async fn watch_configs(
        &self,
        source: &Source,
        work: &Path,
        modes: &mut mpsc::Receiver<RoutingMode>,
    ) {
        #[derive(Deserialize)]
        struct Configs {
            mode: RoutingMode,
            #[serde(flatten)]
            geo: GeoConfig,
        }

        let address = self
            .controller
            .endpoint
            .join("configs")
            .expect("API path is valid");
        let mut refresh = time::interval(Duration::from_secs(4));
        refresh.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = refresh.tick() => {
                    match self.get::<Configs>("configs").await {
                        Ok(config) => {
                            let geo = geo::resources(work, config.geo);
                            source.update(|data| {
                                data.routing_mode.update(Ok(config.mode));
                                data.geo.update(Ok(geo));
                            });
                        }
                        Err(error) => source.update(|data| {
                            data.routing_mode.update(Err(error.clone()));
                            data.geo.update(Err(error));
                        }),
                    }
                }
                mode = modes.recv() => {
                    let Some(mode) = mode else { return };
                    let result = self.send(
                        self.request(Method::PATCH, address.clone())
                            .json(&serde_json::json!({ "mode": mode })),
                    ).await;
                    source.update(|data| {
                        data.changing_mode = false;
                        data.mode_error = result.err();
                        if data.mode_error.is_none() {
                            data.routing_mode.update(Ok(mode));
                        }
                    });
                    refresh.reset();
                }
            }
        }
    }

    async fn connections(&self, source: &Source, recorder: &mut TrafficRecorder) {
        loop {
            let result = self.get::<Connections>("connections").await;
            source.update(|data| {
                if let Ok(snapshot) = &result {
                    recorder.record(
                        snapshot,
                        data.traffic_history
                            .value
                            .get_or_insert_with(Default::default),
                    );
                }
                data.connections.update(result);
            });
            recorder.save_if_due(source);
            time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn poll<T: DeserializeOwned>(
        &self,
        source: &Source,
        path: &str,
        seconds: u64,
        feed: fn(&mut Dashboard) -> &mut Feed<T>,
    ) {
        loop {
            let result = self.get(path).await;
            source.update(|data| feed(data).update(result));
            time::sleep(Duration::from_secs(seconds)).await;
        }
    }

    async fn proxies(&self, source: &Source, commands: &mut mpsc::Receiver<Selection>) {
        let mut refresh = time::interval(Duration::from_secs(4));
        refresh.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        loop {
            let switched = tokio::select! {
                _ = refresh.tick() => false,
                command = commands.recv() => {
                    let Some(command) = command else { return };
                    let result = self.apply_selection(command).await;
                    source.update(|data| data.switch_result = Some(result));
                    refresh.reset();
                    true
                }
            };
            let result = self.get("proxies").await;
            source.update(|data| {
                data.proxies.update(result);
                if switched {
                    data.switching = false;
                }
            });
        }
    }

    async fn apply_selection(&self, selection: Selection) -> Result<(), String> {
        let group = match &selection {
            Selection::Choose { group, .. } | Selection::Automatic { group } => group,
        };
        if matches!(group.as_str(), "" | "." | "..") {
            return Err(i18n::get("bclash.error.group_name").to_owned());
        }
        let mut url = self.controller.endpoint.clone();
        url.path_segments_mut()
            .expect("Controller URL is hierarchical")
            .extend(["proxies", group]);
        let request = match selection {
            Selection::Choose { member, .. } => self
                .request(Method::PUT, url)
                .timeout(Duration::from_secs(8))
                .json(&serde_json::json!({ "name": member })),
            Selection::Automatic { .. } => self.request(Method::DELETE, url),
        };
        self.send(request).await.map(|_| ())
    }

    async fn latency_tests(&self, source: &Source, requests: &mut mpsc::Receiver<TestRequest>) {
        while requests.recv().await.is_some() {
            self.test_all(source).await;
        }
    }

    async fn test_all(&self, source: &Source) {
        let catalog = match self.get::<Catalog>("proxies").await {
            Ok(catalog) => catalog,
            Err(error) => {
                source.update(|data| data.testing = None);
                source.notify(
                    ToastKind::Error,
                    i18n::format("bclash.test.failed", &[&error]),
                );
                return;
            }
        };
        let providers = match self.get::<ProxyProviders>("providers/proxies").await {
            Ok(providers) => providers,
            Err(error) => {
                source.update(|data| data.testing = None);
                source.notify(
                    ToastKind::Error,
                    i18n::format("bclash.test.failed", &[&error]),
                );
                return;
            }
        };
        let targets = test_targets(&catalog, &providers);
        if targets.is_empty() {
            source.update(|data| data.testing = None);
            source.notify(ToastKind::Info, i18n::get("bclash.test.no_targets"));
            return;
        }
        let total = targets.len();
        let current: HashSet<String> = targets.keys().cloned().collect();
        source.update(|data| {
            data.test_error = None;
            data.testing = Some(TestProgress {
                total,
                ..TestProgress::default()
            });
        });

        let mut available = 0;
        let mut results = stream::iter(targets.into_iter().map(|(name, target)| async move {
            let delay = self.delay(&name, &target).await.unwrap_or(0);
            (name, delay)
        }))
        .buffer_unordered(TEST_CONCURRENCY);
        while let Some((name, delay)) = results.next().await {
            let ok = delay > 0;
            available += usize::from(ok);
            source.update(|data| {
                data.tested.insert(name, delay);
                if let Some(testing) = &mut data.testing {
                    testing.done += 1;
                    testing.available += usize::from(ok);
                }
            });
        }

        let proxies = self.get::<Catalog>("proxies").await;
        let providers = self.get::<ProxyProviders>("providers/proxies").await;
        source.update(|data| {
            data.testing = None;
            data.tested.retain(|name, _| current.contains(name));
            data.proxies.update(proxies);
            data.proxy_providers.update(providers);
        });
        source.notify(
            ToastKind::Info,
            i18n::format("bclash.test.completed", &[&available, &total]),
        );
    }

    async fn delay(&self, name: &str, target: &TestTarget) -> Result<u16, String> {
        #[derive(Deserialize)]
        struct Delay {
            delay: u16,
        }

        let mut endpoint = self.controller.endpoint.clone();
        {
            let mut segments = endpoint
                .path_segments_mut()
                .expect("Controller URL is hierarchical");
            if let Some(provider) = &target.provider {
                segments.extend(["providers", "proxies", provider, name, "healthcheck"]);
            } else {
                segments.extend(["proxies", name, "delay"]);
            }
        }
        endpoint
            .query_pairs_mut()
            .append_pair("timeout", &TEST_TIMEOUT.as_millis().to_string())
            .append_pair("url", &target.url);
        let response = self
            .send(
                self.request(Method::GET, endpoint)
                    .timeout(TEST_TIMEOUT + Duration::from_secs(2)),
            )
            .await?;
        response
            .json::<Delay>()
            .await
            .map(|body| body.delay)
            .map_err(|err| {
                if err.is_decode() {
                    i18n::get("bclash.test.decode").to_owned()
                } else {
                    http_error(err)
                }
            })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let url = self
            .controller
            .endpoint
            .join(path)
            .expect("API path is valid");
        let response = self.send(self.request(Method::GET, url)).await?;
        response.json().await.map_err(|err| {
            if err.is_decode() {
                i18n::get("bclash.error.controller_decode").to_owned()
            } else {
                http_error(err)
            }
        })
    }

    fn request(&self, method: Method, url: reqwest::Url) -> reqwest::RequestBuilder {
        let request = self.http.request(method, url);
        match &self.controller.authorization {
            Some(auth) => request.header(AUTHORIZATION, auth.clone()),
            None => request,
        }
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
        let response = request.send().await.map_err(http_error)?;
        if !response.status().is_success() {
            return Err(status_error(response.status()));
        }
        Ok(response)
    }

    async fn logs(&self, source: &Source) {
        if self.controller.log_level.is_some() {
            // 保留所有级别，由日志页决定显示范围。
            self.stream(source, "logs?level=debug&format=structured", LOGS)
                .await;
        }
    }

    async fn stream<T: DeserializeOwned>(&self, source: &Source, path: &str, stream: Stream<T>) {
        loop {
            let error = self.read_stream(source, path, &stream).await;
            source.update(|data| (stream.failed)(data, error));
            time::sleep(Duration::from_secs(3)).await;
        }
    }

    async fn read_stream<T: DeserializeOwned>(
        &self,
        source: &Source,
        path: &str,
        stream: &Stream<T>,
    ) -> String {
        let mut url = self
            .controller
            .endpoint
            .join(path)
            .expect("API path is valid");
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).expect("WebSocket scheme is valid");
        let mut request = url
            .as_str()
            .into_client_request()
            .expect("WebSocket URL is valid");
        if let Some(auth) = &self.controller.authorization {
            request.headers_mut().insert(AUTHORIZATION, auth.clone());
        }
        let config = WebSocketConfig::default()
            .max_frame_size(Some(128 * 1024))
            .max_message_size(Some(128 * 1024));
        let mut socket = match time::timeout(
            Duration::from_secs(5),
            connect_async_with_config(request, Some(config), false),
        )
        .await
        {
            Ok(Ok((socket, _))) => socket,
            Ok(Err(WsError::Http(response))) => return status_error(response.status()),
            Ok(Err(WsError::Tls(_))) => return i18n::get("bclash.error.ws_tls").to_owned(),
            Ok(Err(_)) => return i18n::get("bclash.error.ws_connect").to_owned(),
            Err(_) => return i18n::get("bclash.error.ws_timeout").to_owned(),
        };
        source.update(stream.opened);
        loop {
            let message = if let Some(idle_timeout) = stream.idle_timeout {
                match time::timeout(idle_timeout, socket.next()).await {
                    Ok(message) => message,
                    Err(_) => return i18n::get("bclash.error.ws_idle").to_owned(),
                }
            } else {
                socket.next().await
            };
            let bytes = match message {
                Some(Ok(Message::Text(text))) => text.into(),
                Some(Ok(Message::Binary(bytes))) => bytes,
                Some(Ok(Message::Close(_)) | Err(_)) | None => {
                    return i18n::get("bclash.error.ws_closed").to_owned();
                }
                _ => continue,
            };
            match serde_json::from_slice::<T>(&bytes) {
                Ok(value) => source.update(|data| (stream.received)(data, value)),
                Err(_) => return i18n::get("bclash.error.ws_decode").to_owned(),
            }
        }
    }
}

struct TestTarget {
    url: String,
    provider: Option<String>,
}

fn test_targets(catalog: &Catalog, providers: &ProxyProviders) -> BTreeMap<String, TestTarget> {
    let mut targets = BTreeMap::new();
    let mut visited = HashSet::new();
    let mut groups: Vec<_> = catalog
        .proxies
        .iter()
        .filter(|(_, proxy)| proxy.all.is_some())
        .collect();
    groups.sort_by_key(|(name, _)| name.as_str() == GLOBAL_GROUP);
    for (name, group) in groups {
        if visited.insert(name.clone()) {
            collect_group(
                group,
                group.test_url.trim(),
                catalog,
                providers,
                &mut visited,
                &mut targets,
            );
        }
    }
    targets
}

fn collect_group(
    group: &Proxy,
    inherited_url: &str,
    catalog: &Catalog,
    providers: &ProxyProviders,
    visited: &mut HashSet<String>,
    targets: &mut BTreeMap<String, TestTarget>,
) {
    let group_url = if group.test_url.trim().is_empty() {
        inherited_url
    } else {
        group.test_url.trim()
    };
    for name in group.all.as_deref().unwrap_or_default() {
        let local = catalog.proxies.get(name);
        let proxy = local.or_else(|| providers.get(name));
        if let Some(nested) = proxy.filter(|proxy| proxy.all.is_some()) {
            if visited.insert(name.clone()) {
                collect_group(nested, group_url, catalog, providers, visited, targets);
            }
            continue;
        }
        if proxy.is_some_and(|proxy| is_builtin(proxy) || is_group_kind(proxy)) {
            continue;
        }
        let provider = if local.is_some() {
            None
        } else {
            providers.provider(name).map(str::to_owned)
        };
        let url = proxy
            .map(|proxy| proxy.test_url.trim())
            .filter(|url| !url.is_empty())
            .or_else(|| {
                provider
                    .as_deref()
                    .and_then(|_| providers.test_url(name))
                    .map(str::trim)
                    .filter(|url| !url.is_empty())
            })
            .or_else(|| (!group_url.is_empty()).then_some(group_url))
            .unwrap_or(DEFAULT_TEST_URL);
        targets.entry(name.clone()).or_insert_with(|| TestTarget {
            url: url.to_owned(),
            provider,
        });
    }
}

fn is_builtin(proxy: &Proxy) -> bool {
    matches!(
        proxy.kind.as_str(),
        "Direct" | "Reject" | "RejectDrop" | "Pass" | "PassRule" | "Dns" | "Compatible"
    )
}

fn is_group_kind(proxy: &Proxy) -> bool {
    matches!(
        proxy.kind.as_str(),
        "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay"
    )
}

fn http_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        i18n::get("bclash.error.controller_timeout").to_owned()
    } else if error.is_connect() {
        i18n::get("bclash.error.controller_unreachable").to_owned()
    } else {
        i18n::get("bclash.error.controller_request").to_owned()
    }
}

fn status_error(status: StatusCode) -> String {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            i18n::get("bclash.error.controller_denied").to_owned()
        }
        _ => i18n::format("bclash.error.controller_http", &[&status.as_u16()]),
    }
}

struct Stream<T> {
    idle_timeout: Option<Duration>,
    opened: fn(&mut Dashboard),
    received: fn(&mut Dashboard, T),
    failed: fn(&mut Dashboard, String),
}

const TRAFFIC: Stream<Traffic> = Stream {
    idle_timeout: Some(Duration::from_secs(7)),
    opened: |data| data.traffic.update(Ok(Default::default())),
    received: |data, sample| {
        let history = data.traffic.value.get_or_insert_with(Default::default);
        if history.len() >= TRAFFIC_SAMPLES {
            history.pop_front();
        }
        history.push_back(sample);
    },
    failed: |data, error| {
        data.traffic.value = None;
        data.traffic.error = Some(error);
    },
};

const LOGS: Stream<Log> = Stream {
    idle_timeout: None,
    opened: |data| {
        data.logs.error = None;
        data.logs.value.get_or_insert_with(Default::default);
    },
    received: |data, log| {
        let filter = data.log_filter;
        let visible = |entry: &Log| {
            filter.is_none_or(|minimum| entry.level().is_some_and(|level| level >= minimum))
        };
        let incoming = visible(&log);
        let history = data.logs.value.get_or_insert_with(Default::default);
        if history.len() >= LOG_LIMIT {
            if let Some(index) = history.iter().rposition(|entry| !visible(entry)) {
                let _ = history.remove(index);
            } else if incoming {
                history.pop_back();
            } else {
                // 缓冲区已被可见日志占满，丢弃不可见的新日志。
                return;
            }
        }
        history.push_front(log);
    },
    failed: |data, error| data.logs.error = Some(error),
};
