use std::{
    env::consts::{ARCH, OS},
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
    time::Duration,
};

use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::{client::Source, i18n, model::CoreStatus, settings::GithubProxy};

use super::net;

const LATEST: &str = "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest";
const RELEASES: &str = "https://github.com/MetaCubeX/mihomo/releases/download";
const MAX_ARCHIVE_BYTES: u64 = 80 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 150 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

fn asset_name(tag: &str) -> Option<String> {
    let (platform, format) = match (OS, ARCH) {
        ("windows", "x86_64") => ("windows-amd64-compatible", "zip"),
        ("windows", "aarch64") => ("windows-arm64", "zip"),
        ("linux", "x86_64") => ("linux-amd64-compatible", "gz"),
        ("linux", "aarch64") => ("linux-arm64", "gz"),
        ("macos", "x86_64") => ("darwin-amd64", "gz"),
        ("macos", "aarch64") => ("darwin-arm64", "gz"),
        _ => return None,
    };
    Some(format!("mihomo-{platform}-{tag}.{format}"))
}

pub async fn download(binary: &Path, source: &Source, proxy: GithubProxy) -> Result<(), String> {
    if let Ok(info) = binary.metadata()
        && !info.is_file()
    {
        return Err(i18n::get("bclash.error.kernel_path_occupied").to_owned());
    }
    let parent = binary.parent().expect("Kernel has a parent directory");
    let disk_error = |err: io::Error| i18n::format("bclash.error.kernel_dir_write", &[&err.kind()]);
    std::fs::create_dir_all(parent).map_err(disk_error)?;
    source.update(|data| {
        data.core = CoreStatus::Downloading {
            received: 0,
            total: 0,
        }
    });

    let client = Client::builder()
        .user_agent(concat!("b-clash/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(180))
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() < 8
                && (github_download(attempt.url()) || net::is_proxy_host(attempt.url(), proxy))
            {
                attempt.follow()
            } else {
                attempt.error("Unexpected kernel release redirect")
            }
        }))
        .build()
        .map_err(|_| i18n::get("bclash.error.download_connect").to_owned())?;
    let release: Release = response(&client, LATEST)
        .await?
        .json()
        .await
        .map_err(|_| i18n::get("bclash.error.release_info").to_owned())?;
    let tag = &release.tag_name;
    if !tag.starts_with('v') || !tag[1..].bytes().all(|ch| ch.is_ascii_digit() || ch == b'.') {
        return Err(i18n::get("bclash.error.release_version").to_owned());
    }
    let name =
        asset_name(tag).ok_or_else(|| i18n::get("bclash.error.release_platform").to_owned())?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| i18n::get("bclash.error.release_asset").to_owned())?;
    let expected = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|ch| ch.is_ascii_hexdigit()))
        .ok_or_else(|| i18n::get("bclash.error.release_digest").to_owned())?;
    let total = asset.size;
    if !(1..=MAX_ARCHIVE_BYTES).contains(&total) {
        return Err(i18n::get("bclash.error.release_size").to_owned());
    }
    let mut download = response(
        &client,
        &net::proxied(&format!("{RELEASES}/{tag}/{name}"), proxy),
    )
    .await?;
    let mut archive = tempfile::tempfile_in(parent).map_err(disk_error)?;
    let mut hash = Sha256::new();
    let mut received = 0;
    let mut displayed = 0;
    source.update(|data| data.core = CoreStatus::Downloading { received, total });
    while let Some(chunk) = download
        .chunk()
        .await
        .map_err(|_| i18n::get("bclash.error.download_interrupted").to_owned())?
    {
        received += chunk.len() as u64;
        if received > total {
            return Err(i18n::get("bclash.error.download_oversize").to_owned());
        }
        archive.write_all(&chunk).map_err(disk_error)?;
        hash.update(chunk);
        let percent = received * 100 / total;
        if percent != displayed {
            displayed = percent;
            source.update(|data| data.core = CoreStatus::Downloading { received, total });
        }
    }
    if received != total || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected) {
        return Err(i18n::get("bclash.error.download_checksum").to_owned());
    }
    archive.rewind().map_err(disk_error)?;
    let mut candidate = NamedTempFile::new_in(parent).map_err(disk_error)?;
    unpack(archive, candidate.as_file_mut())
        .map_err(|_| i18n::get("bclash.error.unpack").to_owned())?;
    #[cfg(unix)]
    {
        use std::{fs::Permissions, os::unix::fs::PermissionsExt};
        candidate
            .as_file()
            .set_permissions(Permissions::from_mode(0o700))
            .map_err(disk_error)?;
    }
    candidate.as_file().sync_all().map_err(disk_error)?;
    candidate
        .persist(binary)
        .map_err(|err| disk_error(err.error))?;
    Ok(())
}

fn github_download(url: &Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

async fn response(client: &Client, url: &str) -> Result<reqwest::Response, String> {
    let response = client.get(url).send().await.map_err(|error| {
        if error.is_timeout() {
            i18n::get("bclash.error.github_timeout").to_owned()
        } else {
            i18n::get("bclash.error.github_connect").to_owned()
        }
    })?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(i18n::format(
            "bclash.error.github_http",
            &[&response.status().as_u16()],
        ))
    }
}

#[cfg(windows)]
fn unpack(archive: File, binary: &mut File) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(archive)?;
    let mut found = false;
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        let valid_name = entry.enclosed_name().is_some_and(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("mihomo") && name.ends_with(".exe"))
        });
        if !entry.is_file() || !valid_name {
            continue;
        }
        if found {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Multiple kernel binaries",
            ));
        }
        copy_binary(entry, binary)?;
        found = true;
    }
    if !found {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Kernel binary missing",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn unpack(archive: File, binary: &mut File) -> io::Result<()> {
    copy_binary(flate2::read::GzDecoder::new(archive), binary)
}

fn copy_binary(input: impl Read, binary: &mut File) -> io::Result<()> {
    let bytes = io::copy(&mut input.take(MAX_BINARY_BYTES + 1), binary)?;
    if !(1..=MAX_BINARY_BYTES).contains(&bytes) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unexpected kernel binary size",
        ));
    }
    Ok(())
}
