use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::settings::IpPuritySite;
use serde::{Deserialize, Serialize};

use super::{
    Catalog, ConfiguredGroup, Connections, CoreStatus, Feed, GeoResources, IpPurity, Log, LogLevel,
    ProxyProviders, RoutingMode, RuleProviders, Rules, TestProgress, Traffic, TrafficTotals,
    Version,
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
    pub testing: Option<TestProgress>,
    pub tested: HashMap<String, u16>,
    pub ip_purity_testing: Option<TestProgress>,
    pub ip_purity: BTreeMap<IpPuritySite, BTreeMap<String, IpPurity>>,
}

impl BackendState {
    pub fn update_proxies(&mut self, mut result: Result<Catalog, String>) {
        if self.testing.is_some()
            && let (Ok(current), Some(previous)) = (&mut result, &mut self.proxies.value)
        {
            current.keep_health_from(previous);
        }
        self.proxies.update(result);
    }

    pub fn update_proxy_providers(&mut self, mut result: Result<ProxyProviders, String>) {
        if self.testing.is_some()
            && let (Ok(current), Some(previous)) = (&mut result, &mut self.proxy_providers.value)
        {
            current.keep_health_from(previous);
        }
        self.proxy_providers.update(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_keeps_latency_during_speedtest_but_updates_selection() {
        let snapshot = |now, delay| {
            serde_json::from_value(serde_json::json!({
                "proxies": { "group": { "now": now, "history": [{ "delay": delay }] } }
            }))
            .unwrap()
        };
        let mut state = BackendState::default();
        state.update_proxies(Ok(snapshot("old", 120)));
        state.testing = Some(TestProgress::default());
        state.update_proxies(Ok(snapshot("new", 80)));

        let group = &state.proxies.value.as_ref().unwrap().proxies["group"];
        assert_eq!(group.now, "new");
        assert_eq!(group.health(""), (true, Some(120)));

        state.testing = None;
        state.update_proxies(Ok(snapshot("new", 80)));
        assert_eq!(
            state.proxies.value.as_ref().unwrap().proxies["group"].health(""),
            (true, Some(80))
        );
    }
}
