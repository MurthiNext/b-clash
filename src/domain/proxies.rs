use std::{collections::BTreeMap, net::IpAddr};

use serde::{Deserialize, Serialize};

use crate::i18n;

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct IpPurity {
    pub ip: IpAddr,
    pub risk: Option<u8>,
    #[serde(default)]
    pub tested_at: u64,
}

impl IpPurity {
    pub fn score_label(&self) -> String {
        self.risk
            .and_then(|risk| 100_u8.checked_sub(risk))
            .map_or_else(
                || i18n::get("bclash.ippuretest.no_score").to_owned(),
                |purity| format!("{purity}%"),
            )
    }
}

#[derive(Deserialize, Serialize)]
pub struct Catalog {
    pub proxies: BTreeMap<String, Proxy>,
}

impl Catalog {
    pub(super) fn keep_health_from(&mut self, previous: &mut Self) {
        for (name, proxy) in &mut self.proxies {
            if let Some(previous) = previous.proxies.get_mut(name) {
                proxy.swap_health(previous);
            }
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct ConfiguredGroup {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct ProxyProviders {
    pub(crate) by_name: BTreeMap<String, ProviderEntry>,
    pub resources: BTreeMap<String, ProxyProviderResource>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct ProviderEntry {
    provider: String,
    test_url: Option<String>,
    proxy: Option<Proxy>,
}

impl ProxyProviders {
    pub fn get(&self, name: &str) -> Option<&Proxy> {
        self.by_name.get(name)?.proxy.as_ref()
    }

    pub fn provider(&self, name: &str) -> Option<&str> {
        Some(self.by_name.get(name)?.provider.as_str())
    }

    pub fn test_url(&self, name: &str) -> Option<&str> {
        self.by_name.get(name)?.test_url.as_deref()
    }

    pub(super) fn keep_health_from(&mut self, previous: &mut Self) {
        for (name, entry) in &mut self.by_name {
            if let Some(prior) = previous.by_name.get_mut(name)
                && prior.provider == entry.provider
                && let (Some(proxy), Some(previous)) = (&mut entry.proxy, &mut prior.proxy)
            {
                proxy.swap_health(previous);
            }
        }
    }
}

#[derive(Deserialize)]
pub struct ProxyProvidersResponse {
    providers: BTreeMap<String, ProxyProvider>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProxyProvider {
    #[serde(flatten)]
    source: ProviderResource,
    test_url: Option<String>,
    proxies: Option<Vec<Proxy>>,
    subscription_info: Option<SubscriptionInfo>,
}

impl From<ProxyProvidersResponse> for ProxyProviders {
    fn from(response: ProxyProvidersResponse) -> Self {
        let mut by_name = BTreeMap::new();
        let mut resources = BTreeMap::new();
        for (provider, config) in response.providers {
            if config.source.vehicle_type == "Compatible" {
                continue;
            }
            let proxies = config.proxies.unwrap_or_default();
            let test_url = config.test_url.filter(|url| !url.trim().is_empty());
            let proxy_count = proxies.len();
            for mut proxy in proxies {
                if !proxy.name.is_empty() {
                    by_name
                        .entry(std::mem::take(&mut proxy.name))
                        // 代理组只返回成员名称，无法区分来自不同订阅的同名节点。
                        .and_modify(|entry: &mut ProviderEntry| entry.proxy = None)
                        .or_insert_with(|| ProviderEntry {
                            provider: provider.clone(),
                            test_url: test_url.clone(),
                            proxy: Some(proxy),
                        });
                }
            }
            resources.insert(
                provider,
                ProxyProviderResource {
                    source: config.source,
                    proxy_count,
                    subscription: config.subscription_info,
                },
            );
        }
        Self { by_name, resources }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderResource {
    pub vehicle_type: String,
    pub updated_at: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct ProxyProviderResource {
    pub source: ProviderResource,
    pub proxy_count: usize,
    pub subscription: Option<SubscriptionInfo>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SubscriptionInfo {
    #[serde(alias = "upload")]
    upload: Option<i64>,
    #[serde(alias = "download")]
    download: Option<i64>,
    #[serde(alias = "total")]
    total: Option<i64>,
}

impl SubscriptionInfo {
    pub fn quota(&self) -> Option<(u64, u64)> {
        let total = self.total.filter(|total| *total > 0)? as u64;
        let used = u64::try_from(self.upload?).ok()? + u64::try_from(self.download?).ok()?;
        Some((total.saturating_sub(used), total))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Proxy {
    name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub icon: Option<String>,
    pub udp: Option<bool>,
    pub all: Option<Vec<String>>,
    pub now: String,
    pub fixed: String,
    pub hidden: bool,
    pub alive: bool,
    pub history: Vec<Delay>,
    pub test_url: String,
    pub extra: BTreeMap<String, Health>,
}

impl Default for Proxy {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: String::new(),
            icon: None,
            udp: None,
            all: None,
            now: String::new(),
            fixed: String::new(),
            hidden: false,
            alive: true,
            history: Vec::new(),
            test_url: String::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl Proxy {
    fn swap_health(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.alive, &mut previous.alive);
        std::mem::swap(&mut self.history, &mut previous.history);
        std::mem::swap(&mut self.extra, &mut previous.extra);
    }

    pub fn selectable(&self) -> bool {
        matches!(self.kind.as_str(), "Selector" | "URLTest" | "Fallback")
    }

    pub fn automatic(&self) -> bool {
        matches!(self.kind.as_str(), "URLTest" | "Fallback")
    }

    pub fn health(&self, test_url: &str) -> (bool, Option<u16>) {
        let (alive, history) = self
            .extra
            .get(test_url)
            .map_or((self.alive, &self.history), |extra| {
                (extra.alive, &extra.history)
            });
        (
            alive,
            history
                .last()
                .map(|sample| sample.delay)
                .filter(|delay| *delay > 0),
        )
    }
}

#[derive(Deserialize, Serialize)]
pub struct Health {
    alive: bool,
    history: Vec<Delay>,
}

#[derive(Deserialize, Serialize)]
pub struct Delay {
    delay: u16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purity_cache_without_tested_at_still_loads() {
        let result: IpPurity = serde_json::from_str(r#"{"ip":"192.0.2.1","risk":25}"#).unwrap();
        assert_eq!(result.tested_at, 0);
        assert_eq!(result.score_label(), "75%");
    }
}
