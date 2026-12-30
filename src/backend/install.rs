use std::{
    env::consts::{ARCH, OS},
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
    process::Stdio,
    time::Duration,
};

use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::process::Command as ProcessCommand;

use crate::{
    domain::{KernelDownload, KernelRelease},
    settings::GithubProxy,
    t,
};

use super::{Context, ReleasesRequest, net};

const RELEASES_API: &str = "https://api.github.com/repos/MetaCubeX/mihomo/releases";
const TAGS_API: &str = "https://api.github.com/repos/MetaCubeX/mihomo/tags";
const RELEASES: &str = "https://github.com/MetaCubeX/mihomo/releases/download";
const RELEASES_PER_PAGE: usize = 30;
const TAGS_PER_PAGE: usize = 100;
const MAX_TAG_PAGES_PER_FETCH: usize = 2;
const MAX_ARCHIVE_BYTES: u64 = 80 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 150 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    target_commitish: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct TagRef {
    name: String,
    commit: TagCommit,
}

#[derive(Deserialize)]
struct TagCommit {
    sha: String,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

fn platform_spec() -> Option<(&'static str, &'static str)> {
    match (OS, ARCH) {
        ("windows", "x86_64") => Some(("windows-amd64-compatible", "zip")),
        ("windows", "aarch64") => Some(("windows-arm64", "zip")),
        ("linux", "x86_64") => Some(("linux-amd64-compatible", "gz")),
        ("linux", "aarch64") => Some(("linux-arm64", "gz")),
        ("macos", "x86_64") => Some(("darwin-amd64", "gz")),
        ("macos", "aarch64") => Some(("darwin-arm64", "gz")),
        _ => None,
    }
}

pub fn spawn_fetch_releases(context: &Context, request: ReleasesRequest) {
    let page = {
        let state = context.state();
        match request {
            ReleasesRequest::Initial => {
                if state.releases.loaded || state.releases.loading {
                    return;
                }
                1
            }
            ReleasesRequest::Refresh => 1,
            ReleasesRequest::More => {
                if !state.releases.loaded || state.releases.loading || !state.releases.has_more {
                    return;
                }
                state.releases.next_page.max(1)
            }
        }
    };
    let generation = context.next_releases_generation();
    context.update(|state| {
        state.releases.loading = true;
        state.releases.error = None;
    });
    let context = context.clone();
    let refresh = matches!(request, ReleasesRequest::Refresh);
    tokio::spawn(async move {
        let result = fetch_releases_page(&context, page, refresh, context.github_proxy()).await;
        if context.releases_generation() != generation {
            return;
        }
        context.update(|state| {
            state.releases.loading = false;
            match result {
                Ok((items, has_more)) => {
                    if page == 1 {
                        state.releases.items = items;
                    } else {
                        for item in items {
                            let duplicate = state.releases.items.iter().any(|existing| {
                                existing.tag == item.tag && existing.asset_name == item.asset_name
                            });
                            if !duplicate {
                                state.releases.items.push(item);
                            }
                        }
                    }
                    state.releases.loaded = true;
                    state.releases.has_more = has_more;
                    state.releases.next_page = page + 1;
                    state.releases.error = None;
                }
                Err(error) => {
                    state.releases.error = Some(error);
                }
            }
        });
    });
}

async fn fetch_releases_page(
    context: &Context,
    page: u32,
    refresh: bool,
    proxy: GithubProxy,
) -> Result<(Vec<KernelRelease>, bool), String> {
    let (platform, format) =
        platform_spec().ok_or_else(|| t!("bclash.error.release_unavailable").to_owned())?;
    let client = build_client(proxy, Duration::from_secs(20))?;
    let url = format!("{RELEASES_API}?per_page={RELEASES_PER_PAGE}&page={page}");
    let releases: Vec<Release> = response(&client, &url)
        .await?
        .json()
        .await
        .map_err(|_| t!("bclash.error.release_unavailable").to_owned())?;
    let has_more = releases.len() >= RELEASES_PER_PAGE;
    let mut items: Vec<KernelRelease> = releases
        .iter()
        .filter_map(|release| parse_release(release, platform, format))
        .collect();
    populate_commit_hashes(context, &client, &mut items, refresh).await;
    Ok((items, has_more))
}

async fn populate_commit_hashes(
    context: &Context,
    client: &Client,
    items: &mut [KernelRelease],
    refresh: bool,
) {
    let mut cache = context.tag_commits().lock().await;
    if refresh {
        cache.commits.clear();
        cache.next_page = 1;
        cache.has_more = true;
    }
    let mut fetched = 0;
    while cache.has_more
        && fetched < MAX_TAG_PAGES_PER_FETCH
        && items
            .iter()
            .any(|item| item.commit.is_none() && !cache.commits.contains_key(&item.tag))
    {
        let url = format!(
            "{TAGS_API}?per_page={TAGS_PER_PAGE}&page={}",
            cache.next_page
        );
        let Ok(resp) = response(client, &url).await else {
            break;
        };
        let Ok(tags) = resp.json::<Vec<TagRef>>().await else {
            break;
        };
        cache.has_more = tags.len() >= TAGS_PER_PAGE;
        cache.next_page += 1;
        fetched += 1;
        for tag in tags {
            if let Some(short) = short_sha(&tag.commit.sha) {
                cache.commits.insert(tag.name, short);
            }
        }
    }
    for item in items {
        if let Some(commit) = cache.commits.get(&item.tag) {
            item.commit = Some(commit.clone());
        }
    }
}

pub struct StagedKernel {
    version: String,
    file: NamedTempFile,
}

impl StagedKernel {
    pub async fn install(self, binary: &Path) -> Result<String, String> {
        if let Ok(info) = binary.metadata()
            && !info.is_file()
        {
            return Err(t!("bclash.error.kernel_path_occupied").to_owned());
        }
        let mut staged = self.file;
        for attempt in 0..10 {
            match staged.persist(binary) {
                Ok(_) => return Ok(self.version),
                Err(error)
                    if cfg!(windows)
                        && error.error.kind() == io::ErrorKind::PermissionDenied
                        && attempt < 9 =>
                {
                    staged = error.file;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(error) => {
                    return Err(t!("bclash.error.write", "bin", error.error.kind()));
                }
            }
        }
        unreachable!()
    }
}

pub async fn stage_release(
    binary: &Path,
    release: &KernelRelease,
    context: &Context,
) -> Result<StagedKernel, String> {
    if !is_safe_segment(&release.tag) || !is_safe_segment(&release.asset_name) {
        return Err(t!("bclash.error.release_unavailable").to_owned());
    }
    if let Ok(info) = binary.metadata()
        && !info.is_file()
    {
        return Err(t!("bclash.error.kernel_path_occupied").to_owned());
    }
    let total = release.asset_size;
    if !(1..=MAX_ARCHIVE_BYTES).contains(&total) {
        return Err(t!("bclash.error.download_invalid", "mihomo"));
    }

    let parent = binary
        .parent()
        .expect("Kernel has a parent directory")
        .to_path_buf();
    let disk_error = |err: io::Error| t!("bclash.error.write", "bin", err.kind());
    std::fs::create_dir_all(&parent).map_err(disk_error)?;

    let proxy = context.github_proxy();
    context.update(|data| {
        data.kernel_download = Some(KernelDownload {
            version: release.version.clone(),
            received: 0,
            total,
        });
    });

    let client = build_client(proxy, Duration::from_secs(180))?;
    let url = net::proxied(
        &format!("{RELEASES}/{}/{}", release.tag, release.asset_name),
        proxy,
    );
    let mut download = response(&client, &url).await?;
    let mut archive = tempfile::tempfile_in(&parent).map_err(disk_error)?;
    let mut hash = release.asset_digest.is_some().then(Sha256::new);
    let mut received = 0;
    let mut displayed = 0;
    while let Some(chunk) = download
        .chunk()
        .await
        .map_err(|_| t!("bclash.error.download_interrupted", "mihomo"))?
    {
        received += chunk.len() as u64;
        if received > total {
            return Err(t!("bclash.error.download_invalid", "mihomo"));
        }
        archive.write_all(&chunk).map_err(disk_error)?;
        if let Some(hash) = &mut hash {
            hash.update(&chunk);
        }
        let percent = received * 100 / total;
        if percent != displayed {
            displayed = percent;
            context.update(|data| {
                if let Some(progress) = &mut data.kernel_download {
                    progress.received = received;
                    progress.total = total;
                }
            });
        }
    }
    if received != total {
        return Err(t!("bclash.error.download_verify").to_owned());
    }
    context.update(|data| {
        if let Some(progress) = &mut data.kernel_download {
            progress.received = total;
            progress.total = total;
        }
    });
    if let (Some(expected), Some(hash)) = (release.asset_digest.as_deref(), hash)
        && !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected)
    {
        return Err(t!("bclash.error.download_verify").to_owned());
    }

    let candidate = tokio::task::spawn_blocking(move || -> Result<NamedTempFile, String> {
        archive.rewind().map_err(disk_error)?;
        let mut candidate = NamedTempFile::new_in(&parent).map_err(disk_error)?;
        unpack(archive, candidate.as_file_mut())
            .map_err(|_| t!("bclash.error.download_verify").to_owned())?;
        #[cfg(unix)]
        {
            use std::{fs::Permissions, os::unix::fs::PermissionsExt};
            candidate
                .as_file()
                .set_permissions(Permissions::from_mode(0o700))
                .map_err(disk_error)?;
        }
        candidate.as_file().sync_all().map_err(disk_error)?;
        Ok(candidate)
    })
    .await
    .map_err(|_| t!("bclash.error.download_verify").to_owned())??;

    Ok(StagedKernel {
        version: release.version.clone(),
        file: candidate,
    })
}

pub async fn probe_installed_version(binary: &Path) -> Option<String> {
    if !binary
        .metadata()
        .is_ok_and(|info| info.is_file() && info.len() > 0)
    {
        return None;
    }
    let mut command = ProcessCommand::new(binary);
    command
        .arg("-v")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = tokio::time::timeout(Duration::from_secs(2), command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_cli_version(&text)
}

fn parse_release(release: &Release, platform: &str, format: &str) -> Option<KernelRelease> {
    if release.draft || !is_safe_segment(&release.tag_name) {
        return None;
    }
    let prefix = format!("mihomo-{platform}-");
    let suffix = format!(".{format}");
    let exact = format!("{prefix}{}{suffix}", release.tag_name);
    let (asset, version) = if let Some(asset) = release.assets.iter().find(|a| a.name == exact) {
        (asset, release.tag_name.clone())
    } else {
        release.assets.iter().find_map(|asset| {
            let middle = asset.name.strip_prefix(&prefix)?.strip_suffix(&suffix)?;
            is_version_segment(middle).then(|| (asset, middle.to_owned()))
        })?
    };
    if !is_safe_segment(&asset.name) || !(1..=MAX_ARCHIVE_BYTES).contains(&asset.size) {
        return None;
    }
    let asset_digest = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|ch| ch.is_ascii_hexdigit()))
        .map(str::to_owned);
    let raw_date = if release.prerelease {
        asset
            .updated_at
            .as_deref()
            .or(release.published_at.as_deref())
            .or(release.created_at.as_deref())
    } else {
        release
            .published_at
            .as_deref()
            .or(asset.updated_at.as_deref())
            .or(release.created_at.as_deref())
    };
    let published_at = raw_date.and_then(format_date).unwrap_or_default();
    let commit = release
        .target_commitish
        .as_deref()
        .and_then(full_commit_short_sha)
        .or_else(|| version.strip_prefix("alpha-").and_then(short_sha));
    Some(KernelRelease {
        tag: release.tag_name.clone(),
        version,
        commit,
        prerelease: release.prerelease,
        published_at,
        asset_name: asset.name.clone(),
        asset_size: asset.size,
        asset_digest,
    })
}

fn short_sha(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (trimmed.len() >= 7 && trimmed.bytes().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| trimmed[..7].to_ascii_lowercase())
}

fn full_commit_short_sha(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (trimmed.len() == 40 && trimmed.bytes().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| trimmed[..7].to_ascii_lowercase())
}

fn format_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() >= 10 && trimmed.is_char_boundary(10)).then(|| trimmed[..10].to_owned())
}

fn is_safe_segment(text: &str) -> bool {
    !text.is_empty()
        && !matches!(text, "." | "..")
        && !text.contains(['/', '\\', '?', '#', '%'])
        && !text.chars().any(char::is_whitespace)
}

fn is_version_segment(text: &str) -> bool {
    if text.is_empty() || text.contains("-go") {
        return false;
    }
    let valid_prefix = text.starts_with("alpha-")
        || (text.starts_with('v') && text.as_bytes().get(1).is_some_and(u8::is_ascii_digit));
    valid_prefix
        && text
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'-' | b'_'))
}

fn parse_cli_version(stdout: &str) -> Option<String> {
    let first_line = stdout.lines().next()?;
    first_line
        .split_whitespace()
        .find(|token| is_version_segment(token))
        .map(str::to_owned)
}

fn build_client(proxy: GithubProxy, timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("b-clash/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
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
        .map_err(|_| t!("bclash.error.network_connect", "GitHub"))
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
            t!("bclash.error.network_timeout", "GitHub")
        } else {
            t!("bclash.error.network_connect", "GitHub")
        }
    })?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(t!(
            "bclash.error.network_http",
            "GitHub",
            response.status().as_u16()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_formal_and_prerelease_assets() {
        let formal = Release {
            tag_name: "v1.19.16".to_owned(),
            target_commitish: Some("Meta".to_owned()),
            draft: false,
            prerelease: false,
            published_at: Some("2025-11-12T10:30:00Z".to_owned()),
            created_at: None,
            assets: vec![
                Asset {
                    name: "mihomo-windows-amd64-compatible-go120-v1.19.16.zip".to_owned(),
                    size: 12_000_000,
                    digest: None,
                    updated_at: None,
                },
                Asset {
                    name: "mihomo-windows-amd64-compatible-v1.19.16.zip".to_owned(),
                    size: 12_345_678,
                    digest: Some(format!("sha256:{}", "a".repeat(64))),
                    updated_at: None,
                },
            ],
        };
        let parsed = parse_release(&formal, "windows-amd64-compatible", "zip").unwrap();
        assert_eq!(parsed.tag, "v1.19.16");
        assert_eq!(parsed.version, "v1.19.16");
        assert_eq!(parsed.commit, None);
        assert!(!parsed.prerelease);
        assert_eq!(parsed.published_at, "2025-11-12");
        assert_eq!(
            parsed.asset_digest.as_deref(),
            Some("a".repeat(64).as_str())
        );

        let alpha = Release {
            tag_name: "Prerelease-Alpha".to_owned(),
            target_commitish: Some("Alpha".to_owned()),
            draft: false,
            prerelease: true,
            published_at: Some("2023-01-01T00:00:00Z".to_owned()),
            created_at: None,
            assets: vec![
                Asset {
                    name: "mihomo-windows-amd64-compatible-go120-alpha-1234abc.zip".to_owned(),
                    size: 11_000_000,
                    digest: None,
                    updated_at: Some("2026-12-28T08:00:00Z".to_owned()),
                },
                Asset {
                    name: "mihomo-windows-amd64-compatible-alpha-1234abc.zip".to_owned(),
                    size: 11_500_000,
                    digest: None,
                    updated_at: Some("2026-12-28T08:00:00Z".to_owned()),
                },
            ],
        };
        let parsed = parse_release(&alpha, "windows-amd64-compatible", "zip").unwrap();
        assert_eq!(parsed.tag, "Prerelease-Alpha");
        assert_eq!(parsed.version, "alpha-1234abc");
        assert_eq!(parsed.commit.as_deref(), Some("1234abc"));
        assert!(parsed.prerelease);
        assert_eq!(parsed.published_at, "2026-12-28");
        assert_eq!(parsed.asset_digest, None);
    }

    #[test]
    fn parses_cli_version_lines() {
        assert_eq!(
            parse_cli_version("Mihomo Meta v1.19.16 windows amd64 with go1.24.0\n"),
            Some("v1.19.16".to_owned())
        );
        assert_eq!(
            parse_cli_version("Mihomo Meta alpha-9f8e7d6 windows amd64 with go1.24.0\n"),
            Some("alpha-9f8e7d6".to_owned())
        );
    }

    #[tokio::test]
    async fn staged_kernel_replaces_existing_binary() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("mihomo.exe");
        std::fs::write(&target, b"old-binary").unwrap();

        let mut file = NamedTempFile::new_in(dir.path()).unwrap();
        file.write_all(b"new-binary").unwrap();
        let staged = StagedKernel {
            version: "v1.19.17".to_owned(),
            file,
        };

        let installed = staged.install(&target).await.unwrap();
        assert_eq!(installed, "v1.19.17");
        assert_eq!(std::fs::read(&target).unwrap(), b"new-binary");
    }

    #[test]
    fn staged_kernel_cleans_up_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("mihomo.exe");
        std::fs::write(&target, b"old-binary").unwrap();

        let mut file = NamedTempFile::new_in(dir.path()).unwrap();
        file.write_all(b"new-binary").unwrap();
        let temp_path = file.path().to_path_buf();
        let staged = StagedKernel {
            version: "v1.19.17".to_owned(),
            file,
        };
        drop(staged);

        assert!(!temp_path.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"old-binary");
    }
}
