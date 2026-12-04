use std::{
    fs, io,
    net::{TcpListener, ToSocketAddrs},
    path::Path,
};

use reqwest::{Url, header::HeaderValue};
use serde::Deserialize;
use serde_yaml_ng::Value;

pub struct Controller {
    pub endpoint: Url,
    pub authorization: Option<HeaderValue>,
    pub log_level: Option<&'static str>,
    listeners: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Fields {
    external_controller: Option<String>,
    external_controller_tls: Option<String>,
    secret: Option<String>,
    log_level: Option<String>,
}

impl Controller {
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
        let fields: Fields = if document
            .as_mapping()
            .is_some_and(|mapping| mapping.contains_key("<<"))
        {
            document.apply_merge().map_err(parse_error)?;
            serde_yaml_ng::from_value(document).map_err(parse_error)?
        } else {
            serde_yaml_ng::from_slice::<Option<Fields>>(&bytes)
                .map_err(parse_error)?
                .unwrap_or_default()
        };

        let mut endpoint = None;
        let mut listeners = Vec::new();
        for (scheme, address) in [
            ("http", fields.external_controller),
            ("https", fields.external_controller_tls),
        ] {
            if let Some(address) = address.filter(|s| !s.is_empty()) {
                let (url, listener) = controller_address(scheme, &address)?;
                endpoint = Some(url);
                listeners.push(listener);
            }
        }
        let endpoint = endpoint.ok_or("请在 config.yaml 中设置 external-controller")?;

        let authorization = fields
            .secret
            .filter(|secret| !secret.is_empty())
            .map(|secret| {
                let mut value = HeaderValue::from_str(&format!("Bearer {secret}"))
                    .map_err(|_| "config.yaml 中的 secret 含有无效的请求头字符".to_owned())?;
                value.set_sensitive(true);
                Ok::<_, String>(value)
            })
            .transpose()?;
        let log_level = match fields.log_level.as_deref() {
            Some("silent") => None,
            Some("debug") => Some("debug"),
            Some("warning") => Some("warning"),
            Some("error") => Some("error"),
            _ => Some("info"),
        };
        Ok(Self {
            endpoint,
            authorization,
            log_level,
            listeners,
        })
    }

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
