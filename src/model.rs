use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{core::geo::GeoResources, i18n, traffic::TrafficTotals};

pub const TRAFFIC_SAMPLES: usize = 60;
pub const LOG_LIMIT: usize = 500;
pub const TOAST_LIMIT: usize = 3;
pub const GLOBAL_GROUP: &str = "GLOBAL";

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

impl ToastKind {
    pub fn hold(self) -> Duration {
        match self {
            Self::Info => Duration::from_millis(2500),
            Self::Success => Duration::from_millis(3000),
            Self::Error => Duration::from_millis(5000),
        }
    }
}

#[derive(Clone)]
#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub text: String,
    #[cfg_attr(windows, serde(with = "toast_time"))]
    pub created: Instant,
    pub duration: Duration,
    pub shown_y: Option<f32>,
}

#[cfg(windows)]
mod toast_time {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(instant: &Instant, serializer: S) -> Result<S::Ok, S::Error> {
        instant.elapsed().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Instant, D::Error> {
        let elapsed = Duration::deserialize(deserializer)?;
        let now = Instant::now();
        Ok(now.checked_sub(elapsed).unwrap_or(now))
    }
}

#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub struct Feed<T> {
    pub value: Option<T>,
    pub error: Option<String>,
}

impl<T> Default for Feed<T> {
    fn default() -> Self {
        Self {
            value: None,
            error: None,
        }
    }
}

impl<T> Feed<T> {
    pub fn update(&mut self, result: Result<T, String>) {
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[derive(Default)]
#[cfg_attr(windows, derive(Deserialize), serde(default))]
pub struct Dashboard {
    pub core: CoreStatus,
    pub revision: u64,
    pub owns_instance: bool,
    pub endpoint: Option<String>,
    pub version: Feed<Version>,
    pub routing_mode: Feed<RoutingMode>,
    pub changing_mode: bool,
    pub mode_error: Option<String>,
    pub proxy_groups: Vec<ConfiguredGroup>,
    pub proxy_update_intervals: BTreeMap<String, i64>,
    pub rule_update_intervals: BTreeMap<String, i64>,
    pub proxies: Feed<Catalog>,
    #[cfg_attr(windows, serde(deserialize_with = "read_provider_feed"))]
    pub proxy_providers: Feed<ProxyProviders>,
    pub rule_providers: Feed<RuleProviders>,
    pub geo: Feed<GeoResources>,
    pub rules: Feed<Rules>,
    pub connections: Feed<Connections>,
    pub traffic: Feed<VecDeque<Traffic>>,
    pub traffic_history: Feed<TrafficTotals>,
    pub logs: Feed<VecDeque<Log>>,
    pub log_level: Option<LogLevel>,
    // None 表示全部级别。
    pub log_filter: Option<LogLevel>,
    pub switching: bool,
    pub switch_result: Option<Result<(), String>>,
    pub testing: Option<TestProgress>,
    pub tested: HashMap<String, u16>,
    pub test_error: Option<String>,
    pub toasts: VecDeque<Toast>,
}

#[derive(Clone, Copy, Default)]
#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub struct TestProgress {
    pub total: usize,
    pub done: usize,
    pub available: usize,
}

impl TestProgress {
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.done as f32 / self.total as f32
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoutingMode {
    #[serde(alias = "Rule")]
    Rule,
    #[serde(alias = "Global")]
    Global,
    #[serde(alias = "Direct")]
    Direct,
}

impl RoutingMode {
    pub const ALL: [Self; 3] = [Self::Rule, Self::Global, Self::Direct];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rule => i18n::get("bclash.routing.rule"),
            Self::Global => i18n::get("bclash.routing.global"),
            Self::Direct => i18n::get("bclash.routing.direct"),
        }
    }
}

#[derive(Clone, Default)]
#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub enum CoreStatus {
    #[default]
    Preparing,
    Downloading {
        received: u64,
        total: u64,
    },
    Extras {
        label: String,
        index: usize,
        count: usize,
        received: u64,
        total: u64,
    },
    Starting,
    Running,
    Stopping,
    Stopped,
    Failed(String),
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Version {
    pub version: String,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Catalog {
    pub proxies: BTreeMap<String, Proxy>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct ConfiguredGroup {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(from = "ProxyProvidersResponse")]
pub struct ProxyProviders {
    by_name: BTreeMap<String, ProviderEntry>,
    pub resources: BTreeMap<String, ProxyProviderResource>,
}

#[cfg_attr(windows, derive(Serialize, Deserialize))]
struct ProviderEntry {
    provider: String,
    test_url: Option<String>,
    proxy: Option<Proxy>,
}

#[cfg(windows)]
fn read_provider_feed<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Feed<ProxyProviders>, D::Error> {
    #[derive(Deserialize)]
    struct ProviderSnapshot {
        by_name: BTreeMap<String, ProviderEntry>,
        resources: BTreeMap<String, ProxyProviderResource>,
    }
    let feed = Feed::<ProviderSnapshot>::deserialize(deserializer)?;
    Ok(Feed {
        value: feed.value.map(|data| ProxyProviders {
            by_name: data.by_name,
            resources: data.resources,
        }),
        error: feed.error,
    })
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
}

#[derive(Deserialize)]
struct ProxyProvidersResponse {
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

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub struct ProviderResource {
    pub vehicle_type: String,
    pub updated_at: Option<String>,
}

#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub struct ProxyProviderResource {
    pub source: ProviderResource,
    pub proxy_count: usize,
    pub subscription: Option<SubscriptionInfo>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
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

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct RuleProviders {
    pub providers: BTreeMap<String, RuleProvider>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub struct RuleProvider {
    #[serde(flatten)]
    pub source: ProviderResource,
    pub rule_count: usize,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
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

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Health {
    alive: bool,
    history: Vec<Delay>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Delay {
    delay: u16,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Rules {
    pub rules: Vec<Rule>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
    pub extra: Option<RuleExtra>,
}

#[derive(Default, Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(default, rename_all = "camelCase")]
pub struct RuleExtra {
    pub disabled: bool,
    pub hit_count: u64,
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
    pub up_total: Option<u64>,
    pub down_total: Option<u64>,
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
pub struct Log {
    #[serde(default)]
    pub time: String,
    #[serde(alias = "type")]
    pub level: String,
    #[serde(alias = "payload")]
    pub message: String,
}

impl Log {
    pub fn level(&self) -> Option<LogLevel> {
        LogLevel::from_mihomo(&self.level)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(windows, derive(Serialize, Deserialize))]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn from_mihomo(text: &str) -> Option<Self> {
        match text {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" | "warning" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Debug => i18n::get("bclash.logs.level_debug"),
            Self::Info => i18n::get("bclash.logs.level_info"),
            Self::Warn => i18n::get("bclash.logs.level_warn"),
            Self::Error => i18n::get("bclash.logs.level_error"),
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    pub upload_total: u64,
    pub download_total: u64,
    #[serde(default, deserialize_with = "sorted_connections")]
    pub connections: Vec<Connection>,
}

#[derive(Clone, Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    pub metadata: Metadata,
    pub upload: u64,
    pub download: u64,
    pub start: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub chains: Vec<String>,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub rule_payload: String,
}

impl Connection {
    pub fn route(&self) -> String {
        self.chains
            .iter()
            .rev()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" → ")
    }

    pub fn matched_rule(&self) -> String {
        if self.rule_payload.is_empty() {
            return self.rule.clone();
        }
        format!("{} · {}", self.rule, self.rule_payload)
    }
}

#[derive(Clone, Default, Deserialize)]
#[cfg_attr(windows, derive(Serialize))]
#[serde(default, rename_all = "camelCase")]
pub struct Metadata {
    pub network: String,
    #[serde(rename = "type")]
    pub inbound: String,
    pub source_ip: String,
    pub source_port: String,
    pub destination_ip: String,
    pub destination_port: String,
    pub host: String,
    pub sniff_host: String,
    pub process: String,
    pub process_path: String,
}

impl Metadata {
    pub fn destination(&self) -> String {
        address(self.target_host(), &self.destination_port)
    }

    pub fn target_host(&self) -> &str {
        [&self.host, &self.sniff_host, &self.destination_ip]
            .into_iter()
            .find(|host| !host.is_empty())
            .map_or("", String::as_str)
    }

    pub fn process_name(&self) -> &str {
        if self.process.is_empty() {
            self.process_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
        } else {
            &self.process
        }
    }

    pub fn source(&self) -> String {
        address(&self.source_ip, &self.source_port)
    }
}

fn address(host: &str, port: &str) -> String {
    if host.is_empty() || port.is_empty() || port == "0" {
        return host.to_owned();
    }
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn null_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

fn sorted_connections<'de, D>(deserializer: D) -> Result<Vec<Connection>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut connections: Vec<Connection> = null_as_empty(deserializer)?;
    connections.sort_unstable_by(|a, b| b.start.cmp(&a.start).then_with(|| a.id.cmp(&b.id)));
    Ok(connections)
}
