use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::{
    Catalog, ConfiguredGroup, Connections, CoreStatus, Feed, GeoResources, Log, LogLevel,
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
}
