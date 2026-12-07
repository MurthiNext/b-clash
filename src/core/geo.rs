use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use tempfile::NamedTempFile;

use crate::{client::Source, config::Config, i18n, model::CoreStatus, settings::GithubProxy};

use super::net;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

const GEOSITE: &[&str] = &["GeoSite.dat"];
const GEOIP_DAT: &[&str] = &["GeoIP.dat"];
const GEOIP_MMDB: &[&str] = &["geoip.metadb", "Country.mmdb", "geoip.db"];
const ASN: &[&str] = &["ASN.mmdb"];

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct GeoConfig {
    pub geo_auto_update: Option<bool>,
    pub geo_update_interval: Option<i64>,
    geodata_mode: Option<bool>,
}

pub struct GeoResources {
    pub config: GeoConfig,
    pub files: Result<[GeoFile; 3], String>,
}

pub struct GeoFile {
    pub label: &'static str,
    pub name: String,
    pub status: GeoFileStatus,
}

pub enum GeoFileStatus {
    Present(Option<SystemTime>),
    Missing,
    Unavailable,
}

pub fn resources(work: &Path, config: GeoConfig) -> GeoResources {
    let files = database_paths(work, config.geodata_mode.unwrap_or_default())
        .map(|[site, ip, asn]| {
            [("GEOSITE", site), ("GEOIP", ip), ("ASN", asn)].map(|(label, path)| {
                let status = match fs::metadata(&path) {
                    Ok(info) if info.is_file() && info.len() > 0 => {
                        GeoFileStatus::Present(info.modified().ok())
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => GeoFileStatus::Missing,
                    _ => GeoFileStatus::Unavailable,
                };
                GeoFile {
                    label,
                    name: path
                        .file_name()
                        .expect("GEO database path has a file name")
                        .to_string_lossy()
                        .into_owned(),
                    status,
                }
            })
        })
        .map_err(|error| i18n::format("bclash.resources.geo_read_error", &[&error.kind()]));
    GeoResources { config, files }
}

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
    let [site, ip, asn] = database_paths(work, config.geodata_mode).ok()?;
    let urls = &config.geox_url;
    let ip_url = if config.geodata_mode {
        &urls.geo_ip
    } else {
        &urls.mmdb
    };
    let files: Vec<_> = [
        ("GEOIP", ip_url, ip),
        ("ASN", &urls.asn, asn),
        ("GEOSITE", &urls.geo_site, site),
    ]
    .into_iter()
    .filter(|(_, _, path)| !path.is_file())
    .map(|(label, url, path)| Database {
        label,
        url: net::proxied(url, proxy),
        path,
    })
    .collect();
    (!files.is_empty()).then_some(files)
}

fn database_paths(work: &Path, geodata_mode: bool) -> io::Result<[PathBuf; 3]> {
    let mut names = Vec::new();
    for entry in fs::read_dir(work)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            names.push(name);
        }
    }
    names.sort_unstable();

    let ip = if geodata_mode { GEOIP_DAT } else { GEOIP_MMDB };
    Ok([GEOSITE, ip, ASN].map(|candidates| {
        work.join(
            names
                .iter()
                .find(|name| {
                    candidates
                        .iter()
                        .any(|candidate| name.eq_ignore_ascii_case(candidate))
                })
                .map_or(candidates[0], String::as_str),
        )
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_report_the_active_geoip_file_and_refresh_its_timestamp() {
        let directory = tempfile::tempdir().unwrap();
        let work = directory.path();
        fs::write(work.join("GeoIP.dat"), b"dat").unwrap();
        let country = work.join("country.MMDB");
        fs::write(&country, b"mmdb").unwrap();
        fs::write(work.join("geoip.metadb"), b"alternate").unwrap();

        let inspect = |geodata_mode| {
            resources(
                work,
                GeoConfig {
                    geo_auto_update: Some(true),
                    geo_update_interval: Some(24),
                    geodata_mode: Some(geodata_mode),
                },
            )
            .files
            .unwrap()
        };
        let [site, ip, asn] = inspect(true);
        assert!(matches!(site.status, GeoFileStatus::Missing));
        assert_eq!(ip.name, "GeoIP.dat");
        assert!(matches!(ip.status, GeoFileStatus::Present(Some(_))));
        assert!(matches!(asn.status, GeoFileStatus::Missing));

        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        fs::OpenOptions::new()
            .write(true)
            .open(country)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let [_, ip, _] = inspect(false);
        assert_eq!(ip.name, "country.MMDB");
        assert!(matches!(ip.status, GeoFileStatus::Present(Some(time)) if time == modified));
    }
}
