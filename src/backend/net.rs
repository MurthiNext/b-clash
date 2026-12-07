use reqwest::Url;

use crate::settings::GithubProxy;

pub(crate) fn proxied(url: &str, proxy: GithubProxy) -> String {
    let Some(prefix) = proxy.prefix() else {
        return url.to_owned();
    };
    let Ok(parsed) = Url::parse(url) else {
        return url.to_owned();
    };
    if is_source(&parsed) {
        format!("{prefix}{url}")
    } else {
        url.to_owned()
    }
}

fn is_source(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        let host = host.to_ascii_lowercase();
        matches!(
            host.as_str(),
            "github.com" | "raw.github.com" | "raw.githubusercontent.com"
        )
    })
}

pub(crate) fn is_proxy_host(url: &Url, proxy: GithubProxy) -> bool {
    let Some(host) = proxy
        .prefix()
        .and_then(|prefix| Url::parse(prefix).ok())
        .and_then(|url| url.host_str().map(str::to_owned))
    else {
        return false;
    };
    url.host_str() == Some(host.as_str())
}
