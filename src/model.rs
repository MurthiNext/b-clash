use std::collections::{BTreeMap, VecDeque};

use serde::Deserialize;

pub const TRAFFIC_SAMPLES: usize = 60;
pub const LOG_LIMIT: usize = 500;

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
pub struct Dashboard {
    pub core: CoreStatus,
    pub revision: u64,
    pub owns_instance: bool,
    pub endpoint: Option<String>,
    pub version: Feed<Version>,
    pub proxies: Feed<Catalog>,
    pub rules: Feed<Rules>,
    pub connections: Feed<Connections>,
    pub traffic: Feed<VecDeque<Traffic>>,
    pub logs: Feed<VecDeque<Log>>,
    pub logs_disabled: bool,
    pub switching: bool,
    pub switch_result: Option<Result<(), String>>,
}

#[derive(Clone, Default)]
pub enum CoreStatus {
    #[default]
    Preparing,
    Downloading {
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
pub struct Version {
    pub version: String,
}

#[derive(Deserialize)]
pub struct Catalog {
    pub proxies: BTreeMap<String, Proxy>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Proxy {
    #[serde(rename = "type")]
    pub kind: String,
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
            kind: String::new(),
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
pub struct Health {
    alive: bool,
    history: Vec<Delay>,
}

#[derive(Deserialize)]
pub struct Delay {
    delay: u16,
}

#[derive(Deserialize)]
pub struct Rules {
    pub rules: Vec<Rule>,
}

#[derive(Deserialize)]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
    pub extra: Option<RuleExtra>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleExtra {
    pub disabled: bool,
    pub hit_count: u64,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
    pub up_total: Option<u64>,
    pub down_total: Option<u64>,
}

#[derive(Deserialize)]
pub struct Log {
    #[serde(default)]
    pub time: String,
    #[serde(alias = "type")]
    pub level: String,
    #[serde(alias = "payload")]
    pub message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    pub upload_total: u64,
    pub download_total: u64,
    #[serde(default, deserialize_with = "sorted_connections")]
    pub connections: Vec<Connection>,
}

#[derive(Clone, Deserialize)]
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
        let host = [&self.host, &self.sniff_host, &self.destination_ip]
            .into_iter()
            .find(|host| !host.is_empty())
            .map_or("", String::as_str);
        address(host, &self.destination_port)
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
