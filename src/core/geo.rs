use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::{Client, Url, redirect::Policy};
use tempfile::NamedTempFile;

use crate::{client::Source, config::Config, i18n, model::CoreStatus, settings::GithubProxy};

use super::net;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

struct Database {
    label: &'static str,
    url: String,
    path: PathBuf,
}

pub async fn complete(
    work: &Path,
    config: &Config,
    source: &Source,
    proxy: GithubProxy,
) -> Result<Vec<&'static str>, String> {
    let Some(files) = plan(work, config, proxy) else {
        return Ok(Vec::new());
    };
    let client = Client::builder()
        .user_agent(concat!("b-clash/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(180))
        .redirect(Policy::limited(8))
        .build()
        .map_err(|_| i18n::get("bclash.error.extras_connect").to_owned())?;

    let count = files.len();
    let mut downloaded = Vec::with_capacity(count);
    for (position, file) in files.into_iter().enumerate() {
        let index = position + 1;
        let label = file.label;
        let status = |received: u64, total: u64| {
            source.update(|data| {
                data.core = CoreStatus::Extras {
                    label: label.to_owned(),
                    index,
                    count,
                    received,
                    total,
                };
            });
        };
        status(0, 0);
        file.fetch(&client, status).await?;
        downloaded.push(label);
    }
    Ok(downloaded)
}

fn plan(work: &Path, config: &Config, proxy: GithubProxy) -> Option<Vec<Database>> {
    let names = fs::read_dir(work)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            entry.file_name().into_string().ok()
        })
        .collect::<Vec<_>>();

    let urls = &config.geox_url;
    let mut files = Vec::with_capacity(3);
    if config.geodata_mode {
        if !present(&names, &["geoip.dat"]) {
            files.push(Database {
                label: "GEOIP",
                url: net::proxied(&urls.geo_ip, proxy),
                path: target(work, &names, "GeoIP.dat", &["geoip.dat"]),
            });
        }
    } else if !present(&names, &["country.mmdb", "geoip.db", "geoip.metadb"]) {
        files.push(Database {
            label: "GEOIP",
            url: net::proxied(&urls.mmdb, proxy),
            path: target(
                work,
                &names,
                "geoip.metadb",
                &["country.mmdb", "geoip.db", "geoip.metadb"],
            ),
        });
    }
    if !present(&names, &["asn.mmdb"]) {
        files.push(Database {
            label: "ASN",
            url: net::proxied(&urls.asn, proxy),
            path: target(work, &names, "ASN.mmdb", &["asn.mmdb"]),
        });
    }
    if !present(&names, &["geosite.dat"]) {
        // GeoSite 最后下载：中途失败时下次启动仍能继续补齐。
        files.push(Database {
            label: "GEOSITE",
            url: net::proxied(&urls.geo_site, proxy),
            path: work.join("GeoSite.dat"),
        });
    }
    (!files.is_empty()).then_some(files)
}

fn present(names: &[String], candidates: &[&str]) -> bool {
    candidates.iter().any(|candidate| {
        names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(candidate))
    })
}

fn target(work: &Path, names: &[String], preferred: &str, candidates: &[&str]) -> PathBuf {
    candidates
        .iter()
        .find_map(|candidate| {
            names
                .iter()
                .find(|name| name.eq_ignore_ascii_case(candidate))
                .map(|name| work.join(name))
        })
        .unwrap_or_else(|| work.join(preferred))
}

impl Database {
    async fn fetch(&self, client: &Client, progress: impl Fn(u64, u64)) -> Result<(), String> {
        let url = Url::parse(&self.url)
            .map_err(|_| i18n::format("bclash.geo.invalid_url", &[&self.label]))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(i18n::format("bclash.geo.scheme", &[&self.label]));
        }
        let mut response = client.get(url).send().await.map_err(|error| {
            if error.is_timeout() {
                i18n::format("bclash.geo.timeout", &[&self.label])
            } else {
                i18n::format("bclash.geo.connect", &[&self.label])
            }
        })?;
        if !response.status().is_success() {
            return Err(i18n::format(
                "bclash.geo.http",
                &[&self.label, &response.status().as_u16()],
            ));
        }
        const STEP: u64 = 512 * 1024;
        let total = response.content_length().unwrap_or(0);
        if total > MAX_BYTES {
            return Err(i18n::format("bclash.geo.size", &[&self.label]));
        }
        let directory = self
            .path
            .parent()
            .filter(|path| path.is_dir())
            .ok_or_else(|| i18n::get("bclash.geo.no_directory").to_owned())?;
        let disk_error =
            |error: std::io::Error| i18n::format("bclash.error.extras_write", &[&error.kind()]);
        let mut staged = NamedTempFile::new_in(directory).map_err(disk_error)?;

        let mut reported = u64::MAX;
        let mut report = |received: u64, total: u64| {
            let step = if total == 0 {
                received / STEP
            } else {
                (received * 100).checked_div(total).unwrap_or_default()
            };
            if step != reported {
                reported = step;
                progress(received, total);
            }
        };
        report(0, total);

        let mut received = 0_u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| i18n::format("bclash.geo.interrupted", &[&self.label]))?
        {
            received += chunk.len() as u64;
            if received > MAX_BYTES {
                return Err(i18n::format("bclash.geo.size", &[&self.label]));
            }
            staged.write_all(&chunk).map_err(disk_error)?;
            report(received, total);
        }
        if received == 0 {
            return Err(i18n::format("bclash.geo.empty", &[&self.label]));
        }
        staged.as_file().sync_all().map_err(disk_error)?;
        staged.persist(&self.path).map_err(|error| {
            i18n::format("bclash.geo.save", &[&self.label, &error.error.kind()])
        })?;
        Ok(())
    }
}
