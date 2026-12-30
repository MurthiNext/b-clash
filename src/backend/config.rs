use std::{
    collections::BTreeMap,
    fs, io,
    net::{Ipv4Addr, TcpListener, ToSocketAddrs},
    path::Path,
};

use reqwest::{Url, header::HeaderValue};
use serde::Deserialize;
use serde_yaml_ng::Value;

use crate::{
    domain::{ConfiguredGroup, LogLevel, normalize_expected_status},
    i18n,
};

#[derive(Clone)]
pub struct Controller {
    pub endpoint: Url,
    pub authorization: Option<HeaderValue>,
    pub log_level: Option<LogLevel>,
    pub local: Option<LocalController>,
    listeners: Vec<String>,
}

#[derive(Clone)]
pub struct LocalController {
    pub address: String,
    pub secret: String,
}

impl LocalController {
    pub fn new(secret: Option<String>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?.to_string();
        let secret = match secret {
            Some(secret) => secret,
            None => {
                let mut secret = [0_u8; 32];
                getrandom::fill(&mut secret)
                    .map_err(|_| io::Error::other(i18n::get("bclash.error.secret_generate")))?;
                secret.iter().map(|byte| format!("{byte:02x}")).collect()
            }
        };
        Ok(Self { address, secret })
    }
}

#[derive(Clone, Default)]
pub struct HealthCheckOption {
    pub timeout: Option<u64>,
    pub expected_status: Option<String>,
}

#[derive(Clone, Default)]
pub struct HealthCheckConfig {
    groups: BTreeMap<String, HealthCheckOption>,
    providers: BTreeMap<String, HealthCheckOption>,
}

impl HealthCheckConfig {
    pub fn group(&self, name: &str) -> Option<&HealthCheckOption> {
        self.groups.get(name)
    }

    pub fn provider(&self, name: &str) -> Option<&HealthCheckOption> {
        self.providers.get(name)
    }
}

#[derive(Clone, Default)]
pub struct ProviderConfig {
    pub interval: i64,
    pub healthcheck: HealthCheckOption,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemProxyTarget {
    pub server: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    external_controller: Option<String>,
    external_controller_tls: Option<String>,
    secret: Option<String>,
    log_level: Option<String>,
    #[serde(deserialize_with = "loose_opt_u16")]
    mixed_port: Option<u16>,
    #[serde(deserialize_with = "loose_opt_u16")]
    port: Option<u16>,
    #[serde(deserialize_with = "loose_opt_u16")]
    socks_port: Option<u16>,
    #[serde(deserialize_with = "loose_bool")]
    allow_lan: bool,
    bind_address: Option<String>,
    tun: Option<Value>,
    #[serde(deserialize_with = "loose_bool")]
    pub geodata_mode: bool,
    pub geox_url: GeoUrls,
    pub proxy_groups: Option<Vec<ConfiguredGroup>>,
    #[serde(deserialize_with = "provider_configs")]
    pub proxy_providers: BTreeMap<String, ProviderConfig>,
    #[serde(deserialize_with = "provider_intervals")]
    pub rule_providers: BTreeMap<String, i64>,
    #[cfg(windows)]
    profile: Option<Value>,
}

const META_RULES: &str = "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest";

#[derive(Clone)]
pub struct GeoUrls {
    pub geo_ip: String,
    pub mmdb: String,
    pub asn: String,
    pub geo_site: String,
}

impl Default for GeoUrls {
    fn default() -> Self {
        Self {
            geo_ip: format!("{META_RULES}/geoip.dat"),
            mmdb: format!("{META_RULES}/geoip.metadb"),
            asn: format!("{META_RULES}/GeoLite2-ASN.mmdb"),
            geo_site: format!("{META_RULES}/geosite.dat"),
        }
    }
}

impl<'de> Deserialize<'de> for GeoUrls {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        let default = Self::default();
        let url = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_owned)
        };
        Ok(Self {
            geo_ip: url("geoip").unwrap_or(default.geo_ip),
            mmdb: url("mmdb").unwrap_or(default.mmdb),
            asn: url("asn").unwrap_or(default.asn),
            geo_site: url("geosite").unwrap_or(default.geo_site),
        })
    }
}

fn loose_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_bool()
        .or_else(|| {
            let text = value.as_str()?.trim().to_ascii_lowercase();
            match text.as_str() {
                "true" | "yes" | "on" | "y" | "1" => Some(true),
                "false" | "no" | "off" | "n" | "0" => Some(false),
                _ => None,
            }
        })
        .unwrap_or(false))
}

fn loose_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

fn loose_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

fn loose_opt_u16<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(loose_u64(&value)
        .and_then(|port| u16::try_from(port).ok())
        .filter(|&port| port > 0))
}

fn loose_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn provider_intervals<'de, D>(deserializer: D) -> Result<BTreeMap<String, i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(name, provider)| {
            let name = name.as_str()?;
            let interval = provider.get("interval").and_then(loose_i64);
            Some((name.to_owned(), interval.unwrap_or_default()))
        })
        .collect())
}

fn provider_configs<'de, D>(deserializer: D) -> Result<BTreeMap<String, ProviderConfig>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(name, provider)| {
            let name = name.as_str()?;
            let interval = provider
                .get("interval")
                .and_then(loose_i64)
                .unwrap_or_default();
            let healthcheck = provider
                .get("health-check")
                .map(|health| HealthCheckOption {
                    timeout: health
                        .get("timeout")
                        .and_then(loose_u64)
                        .filter(|millis| *millis > 0),
                    expected_status: health
                        .get("expected-status")
                        .and_then(loose_text)
                        .and_then(|status| normalize_expected_status(&status).map(str::to_owned)),
                })
                .unwrap_or_default();
            Some((
                name.to_owned(),
                ProviderConfig {
                    interval,
                    healthcheck,
                },
            ))
        })
        .collect())
}

impl Config {
    pub fn healthcheck_config(&self) -> HealthCheckConfig {
        let groups = self
            .proxy_groups
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|group| {
                let option = HealthCheckOption {
                    timeout: group.timeout.filter(|millis| *millis > 0),
                    expected_status: group.expected_status.clone(),
                };
                (option.timeout.is_some() || option.expected_status.is_some())
                    .then(|| (group.name.clone(), option))
            })
            .collect();
        let providers = self
            .proxy_providers
            .iter()
            .filter_map(|(name, provider)| {
                let option = &provider.healthcheck;
                (option.timeout.is_some() || option.expected_status.is_some())
                    .then(|| (name.clone(), option.clone()))
            })
            .collect();
        HealthCheckConfig { groups, providers }
    }

    pub fn proxy_update_intervals(&self) -> BTreeMap<String, i64> {
        self.proxy_providers
            .iter()
            .map(|(name, config)| (name.clone(), config.interval))
            .collect()
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        Self::read_with_source(path).map(|(config, _)| config)
    }

    pub fn read_with_source(path: &Path) -> Result<(Self, Vec<u8>), String> {
        let bytes = fs::read(path).map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => i18n::get("bclash.error.config_not_found").to_owned(),
            io::ErrorKind::PermissionDenied => {
                i18n::get("bclash.error.config_permission").to_owned()
            }
            _ => i18n::format("bclash.error.config_read", &[&err.kind()]),
        })?;
        let config = Self::parse(&bytes)?;
        Ok((config, bytes))
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let parse_error = |err: serde_yaml_ng::Error| match err.location() {
            Some(at) => i18n::format("bclash.error.yaml", &[&at.line(), &at.column()]),
            None => i18n::get("bclash.error.yaml_controller").to_owned(),
        };
        let mut document: Value = serde_yaml_ng::from_slice(bytes).map_err(parse_error)?;
        let has_merge = |value: &Value| {
            value
                .as_mapping()
                .is_some_and(|mapping| mapping.contains_key("<<"))
        };
        if has_merge(&document)
            || document.get("tun").is_some_and(has_merge)
            || (cfg!(windows) && document.get("profile").is_some_and(has_merge))
            || document
                .get("proxy-groups")
                .and_then(Value::as_sequence)
                .is_some_and(|groups| groups.iter().any(has_merge))
            || ["proxy-providers", "rule-providers"].iter().any(|key| {
                document.get(*key).is_some_and(|providers| {
                    has_merge(providers)
                        || providers
                            .as_mapping()
                            .is_some_and(|mapping| mapping.values().any(has_merge))
                })
            })
        {
            document.apply_merge().map_err(parse_error)?;
            serde_yaml_ng::from_value::<Option<Self>>(document)
                .map(Option::unwrap_or_default)
                .map_err(parse_error)
        } else {
            serde_yaml_ng::from_slice::<Option<Self>>(bytes)
                .map(Option::unwrap_or_default)
                .map_err(parse_error)
        }
    }

    pub fn system_proxy_target(&self) -> Option<SystemProxyTarget> {
        let host = self.proxy_host();
        if let Some(port) = self.mixed_port.or(self.port) {
            return Some(SystemProxyTarget {
                server: format!("{host}:{port}"),
            });
        }
        self.socks_port.map(|port| SystemProxyTarget {
            server: format!("socks={host}:{port}"),
        })
    }

    pub fn has_tun_settings(&self) -> bool {
        self.tun
            .as_ref()
            .and_then(Value::as_mapping)
            .is_some_and(|mapping| mapping.keys().any(|key| key.as_str() != Some("enable")))
    }

    fn proxy_host(&self) -> String {
        if !self.allow_lan {
            return "127.0.0.1".to_owned();
        }
        let address = self.bind_address.as_deref().map(str::trim).unwrap_or("");
        match address {
            "" | "*" | "0.0.0.0" => "127.0.0.1".to_owned(),
            "::" | "[::]" => "[::1]".to_owned(),
            host if host.contains(':') && !host.starts_with('[') => format!("[{host}]"),
            host => host.to_owned(),
        }
    }

    #[cfg(windows)]
    pub fn stores_fake_ip(&self) -> bool {
        let Some(value) = self.profile.as_ref().and_then(|p| p.get("store-fake-ip")) else {
            return false;
        };
        value.as_bool() == Some(true)
            || matches!(
                value.as_str(),
                Some("yes" | "Yes" | "YES" | "on" | "On" | "ON" | "y" | "Y")
            )
    }

    pub fn controller(self) -> Result<Controller, String> {
        let mut endpoint = None;
        let mut listeners = Vec::new();
        for (scheme, address) in [
            ("http", self.external_controller),
            ("https", self.external_controller_tls),
        ] {
            if let Some(address) = address.filter(|s| !s.is_empty()) {
                let (url, listener) = controller_address(scheme, &address)?;
                endpoint = Some(url);
                listeners.push(listener);
            }
        }
        let mut secret = self.secret.filter(|secret| !secret.is_empty());
        let (endpoint, local) = match endpoint {
            Some(endpoint) => (endpoint, None),
            None => {
                let local = LocalController::new(secret.take())
                    .map_err(|err| i18n::format("bclash.error.local_controller", &[&err.kind()]))?;
                let (url, listener) = controller_address("http", &local.address)?;
                listeners.push(listener);
                (url, Some(local))
            }
        };

        let authorization = local
            .as_ref()
            .map(|local| local.secret.as_str())
            .or(secret.as_deref())
            .map(|secret| {
                let mut value = HeaderValue::from_str(&format!("Bearer {secret}"))
                    .map_err(|_| i18n::get("bclash.error.secret_chars").to_owned())?;
                value.set_sensitive(true);
                Ok::<_, String>(value)
            })
            .transpose()?;
        let level = self.log_level.unwrap_or_default().to_ascii_lowercase();
        Ok(Controller {
            endpoint,
            authorization,
            log_level: (level != "silent")
                .then(|| LogLevel::from_mihomo(&level).unwrap_or_default()),
            local,
            listeners,
        })
    }
}

impl Controller {
    pub fn check_listeners(&self) -> Result<(), String> {
        let mut probes = Vec::new();
        for listener in &self.listeners {
            let addresses = listener
                .to_socket_addrs()
                .map_err(|_| i18n::format("bclash.error.controller_resolve", &[listener]))?;
            for address in addresses {
                let probe = TcpListener::bind(address).map_err(|err| match err.kind() {
                    io::ErrorKind::AddrInUse => {
                        i18n::format("bclash.error.controller_in_use", &[&address])
                    }
                    io::ErrorKind::AddrNotAvailable => {
                        i18n::format("bclash.error.controller_unavailable", &[&address])
                    }
                    _ => i18n::format("bclash.error.controller_listen", &[&address, &err.kind()]),
                })?;
                probes.push(probe);
            }
        }
        Ok(())
    }
}

fn controller_address(scheme: &str, address: &str) -> Result<(Url, String), String> {
    let invalid = || i18n::get("bclash.error.controller_format").to_owned();
    let (host, port) = address.rsplit_once(':').ok_or_else(invalid)?;
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(invalid)?;
    let (host, listener) = match host {
        "" | "0.0.0.0" => ("127.0.0.1", "0.0.0.0"),
        "[::]" => ("[::1]", "[::]"),
        host => (host, host),
    };
    if host.contains(['/', '\\', '@', '?', '#', '%']) || host.chars().any(char::is_whitespace) {
        return Err(invalid());
    }
    let url = Url::parse(&format!("{scheme}://{host}:{port}/")).map_err(|_| invalid())?;
    Ok((url, format!("{listener}:{port}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_proxy_target_priority() {
        let config = Config::parse(b"mixed-port: 7890\nport: 7891\nsocks-port: 7892\n").unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "127.0.0.1:7890".to_owned()
            })
        );

        let config = Config::parse(b"mixed-port: 0\nport: 7891\nsocks-port: 7892\n").unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "127.0.0.1:7891".to_owned()
            })
        );

        let config = Config::parse(b"socks-port: \"7892\"\n").unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "socks=127.0.0.1:7892".to_owned()
            })
        );

        let config = Config::parse(b"mode: rule\n").unwrap();
        assert_eq!(config.system_proxy_target(), None);
    }

    #[test]
    fn system_proxy_host_respects_allow_lan_and_bind_address() {
        let config =
            Config::parse(b"mixed-port: 7890\nallow-lan: false\nbind-address: 192.168.1.9\n")
                .unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "127.0.0.1:7890".to_owned()
            })
        );

        let config =
            Config::parse(b"mixed-port: 7890\nallow-lan: true\nbind-address: 192.168.1.9\n")
                .unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "192.168.1.9:7890".to_owned()
            })
        );

        let config =
            Config::parse(b"mixed-port: 7890\nallow-lan: true\nbind-address: \"*\"\n").unwrap();
        assert_eq!(
            config.system_proxy_target(),
            Some(SystemProxyTarget {
                server: "127.0.0.1:7890".to_owned()
            })
        );
    }

    #[test]
    fn tun_settings_detection() {
        let empty = Config::parse(b"mode: rule\n").unwrap();
        assert!(!empty.has_tun_settings());

        let enable_only = Config::parse(b"tun:\n  enable: false\n").unwrap();
        assert!(!enable_only.has_tun_settings());

        let custom = Config::parse(b"tun:\n  enable: false\n  stack: system\n").unwrap();
        assert!(custom.has_tun_settings());
    }
}
