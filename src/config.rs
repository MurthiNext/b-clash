use std::{
    fs, io,
    net::{Ipv4Addr, TcpListener, ToSocketAddrs},
    path::Path,
};

use reqwest::{Url, header::HeaderValue};
use serde::Deserialize;
use serde_yaml_ng::Value;

use crate::model::ConfiguredGroup;

pub struct Controller {
    pub endpoint: Url,
    pub authorization: Option<HeaderValue>,
    pub log_level: Option<&'static str>,
    pub local: Option<LocalController>,
    listeners: Vec<String>,
}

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
                    .map_err(|_| io::Error::other("Cannot generate controller secret"))?;
                secret.iter().map(|byte| format!("{byte:02x}")).collect()
            }
        };
        Ok(Self { address, secret })
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    external_controller: Option<String>,
    external_controller_tls: Option<String>,
    secret: Option<String>,
    log_level: Option<String>,
    pub proxy_groups: Option<Vec<ConfiguredGroup>>,
    #[cfg(windows)]
    profile: Option<Value>,
}

impl Config {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => "找不到指定的配置文件".into(),
            io::ErrorKind::PermissionDenied => "没有权限读取配置文件".into(),
            _ => format!("读取配置文件失败（{}）", err.kind()),
        })?;

        let parse_error = |err: serde_yaml_ng::Error| match err.location() {
            Some(at) => format!(
                "无法读取 YAML 配置（第 {} 行，第 {} 列）",
                at.line(),
                at.column()
            ),
            None => "无法读取 YAML 中的控制器字段".to_owned(),
        };
        let mut document: Value = serde_yaml_ng::from_slice(&bytes).map_err(parse_error)?;
        let has_merge = |value: &Value| {
            value
                .as_mapping()
                .is_some_and(|mapping| mapping.contains_key("<<"))
        };
        if has_merge(&document)
            || (cfg!(windows) && document.get("profile").is_some_and(has_merge))
            || document
                .get("proxy-groups")
                .and_then(Value::as_sequence)
                .is_some_and(|groups| groups.iter().any(has_merge))
        {
            document.apply_merge().map_err(parse_error)?;
            serde_yaml_ng::from_value::<Option<Self>>(document)
                .map(Option::unwrap_or_default)
                .map_err(parse_error)
        } else {
            serde_yaml_ng::from_slice::<Option<Self>>(&bytes)
                .map(Option::unwrap_or_default)
                .map_err(parse_error)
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
                    .map_err(|err| format!("无法准备本地控制器（{}）", err.kind()))?;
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
                    .map_err(|_| "config.yaml 中的 secret 含有无效的请求头字符".to_owned())?;
                value.set_sensitive(true);
                Ok::<_, String>(value)
            })
            .transpose()?;
        let log_level = match self.log_level.as_deref() {
            Some("silent") => None,
            Some("debug") => Some("debug"),
            Some("warning") => Some("warning"),
            Some("error") => Some("error"),
            _ => Some("info"),
        };
        Ok(Controller {
            endpoint,
            authorization,
            log_level,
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
                .map_err(|_| format!("无法解析控制器地址 {listener}"))?;
            for address in addresses {
                let probe = TcpListener::bind(address).map_err(|err| match err.kind() {
                    io::ErrorKind::AddrInUse => {
                        format!("控制器地址 {address} 已被占用，请在配置中更换端口")
                    }
                    io::ErrorKind::AddrNotAvailable => format!("控制器地址 {address} 不属于本机"),
                    _ => format!("无法监听控制器地址 {address}（{}）", err.kind()),
                })?;
                probes.push(probe);
            }
        }
        Ok(())
    }
}

fn controller_address(scheme: &str, address: &str) -> Result<(Url, String), String> {
    let invalid = || "控制器地址应使用主机:端口格式，例如 127.0.0.1:9090".to_owned();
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
