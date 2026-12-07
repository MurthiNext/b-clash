use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    pub upload_total: u64,
    pub download_total: u64,
    #[serde(default, deserialize_with = "sorted_connections")]
    pub connections: Vec<Connection>,
}

#[derive(Clone, Deserialize, Serialize)]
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

#[derive(Clone, Default, Deserialize, Serialize)]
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
