use std::collections::{BTreeMap, VecDeque};

use crate::settings::IpPuritySite;
use serde::{Deserialize, Serialize};

use super::{
    Catalog, ConfiguredGroup, Connections, CoreStatus, Feed, GeoResources, IpPurity,
    KernelDownload, KernelReleasesState, Log, LogLevel, ProxyProviders, RoutingMode, RuleProviders,
    Rules, SystemProxyState, TestProgress, Traffic, TrafficTotals, Version,
};

pub const LOG_LIMIT: usize = 500;

/// 后端发布的只读快照。UI 只能读取，不能就地修改。
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendState {
    /// 每次状态更新递增，用于 IPC 变更检测。
    pub sequence: u64,
    /// 核心会话版本，仅在生命周期切换时递增，用于 UI 会话重置。
    pub session: u64,
    pub core: CoreStatus,
    pub installed_version: Option<String>,
    pub kernel_download: Option<KernelDownload>,
    pub releases: KernelReleasesState,
    pub owns_instance: bool,
    pub endpoint: Option<String>,
    pub version: Feed<Version>,
    pub routing_mode: Feed<RoutingMode>,
    pub changing_mode: bool,
    pub mode_error: Option<String>,
    pub system_proxy: SystemProxyState,
    pub tun_enabled: Feed<bool>,
    pub tun_changing: bool,
    pub tun_error: Option<String>,
    pub proxy_groups: Vec<ConfiguredGroup>,
    pub proxy_update_intervals: BTreeMap<String, i64>,
    pub rule_update_intervals: BTreeMap<String, i64>,
    pub proxies: Feed<Catalog>,
    pub proxy_providers: Feed<ProxyProviders>,
    pub rule_providers: Feed<RuleProviders>,
    pub geo: Feed<GeoResources>,
    pub rules: Feed<Rules>,
    pub connections: Feed<Connections>,
    pub traffic: Feed<VecDeque<Traffic>>,
    pub traffic_history: Feed<TrafficTotals>,
    pub logs: Feed<VecDeque<Log>>,
    pub log_level: Option<LogLevel>,
    pub switching: bool,
    pub switch_error: Option<String>,
    pub healthchecking: Option<TestProgress>,
    pub ip_purity_testing: Option<TestProgress>,
    pub ip_purity: BTreeMap<IpPuritySite, BTreeMap<String, IpPurity>>,
}

impl BackendState {
    pub fn update_proxies(&mut self, mut result: Result<Catalog, String>) {
        if self.healthchecking.is_some()
            && let (Ok(current), Some(previous)) = (&mut result, &mut self.proxies.value)
        {
            current.keep_health_from(previous);
        }
        self.proxies.update(result);
    }

    pub fn update_proxy_providers(&mut self, mut result: Result<ProxyProviders, String>) {
        if self.healthchecking.is_some()
            && let (Ok(current), Some(previous)) = (&mut result, &mut self.proxy_providers.value)
        {
            current.keep_health_from(previous);
        }
        self.proxy_providers.update(result);
    }
}
