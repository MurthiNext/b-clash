use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::i18n;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Plain,
    Dark,
    Light,
    IridiumDark,
    IridiumLight,
}

impl Theme {
    pub const ALL: [Self; 5] = [
        Self::Plain,
        Self::Dark,
        Self::Light,
        Self::IridiumDark,
        Self::IridiumLight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => i18n::get("bclash.theme.plain"),
            Self::Dark => i18n::get("bclash.theme.dark"),
            Self::Light => i18n::get("bclash.theme.light"),
            Self::IridiumDark => i18n::get("bclash.theme.iridium_dark"),
            Self::IridiumLight => i18n::get("bclash.theme.iridium_light"),
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::Light | Self::IridiumLight)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Accent(pub [u8; 3]);

impl Default for Accent {
    fn default() -> Self {
        Self([79, 125, 255])
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        let [r, g, b] = accent.0;
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

impl TryFrom<String> for Accent {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let value = value
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or("Theme accent must use #RRGGBB")?;
        let value = u32::from_str_radix(value, 16).map_err(|_| "Invalid theme accent")?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub accent: Accent,
    pub zoom: u16,
    pub system_frame: bool,
    pub remember_window: bool,
    pub window_size: Option<[u32; 2]>,
    pub window_maximized: bool,
    pub start_hidden: bool,
    pub close_behavior: CloseBehavior,
    pub auto_elevate: bool,
    pub github_proxy: GithubProxy,
    pub ip_purity_site: IpPuritySite,
    pub show_ip_purity: bool,
    #[serde(alias = "speedtestOnStart")]
    pub healthcheck_on_start: bool,
    pub system_proxy: bool,
    pub show_prerelease: bool,
    pub table_widths: BTreeMap<String, Vec<u32>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IpPuritySite {
    #[default]
    Ippure,
    Ping0,
}

impl IpPuritySite {
    pub const ALL: [Self; 2] = [Self::Ippure, Self::Ping0];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ippure => "ippure",
            Self::Ping0 => "ping0",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GithubProxy {
    #[default]
    None,
    ProxyCc,
    GhProxyCom,
}

impl GithubProxy {
    pub const ALL: [Self; 3] = [Self::None, Self::ProxyCc, Self::GhProxyCom];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => i18n::get("bclash.github_proxy.none"),
            Self::ProxyCc => i18n::get("bclash.github_proxy.proxy_cc"),
            Self::GhProxyCom => i18n::get("bclash.github_proxy.gh_proxy"),
        }
    }

    pub fn prefix(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::ProxyCc => Some("https://githubproxy.cc/"),
            Self::GhProxyCom => Some("https://gh-proxy.com/"),
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::ProxyCc => 1,
            Self::GhProxyCom => 2,
        }
    }

    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::ProxyCc,
            2 => Self::GhProxyCom,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloseBehavior {
    #[default]
    Exit,
    Tray,
}

impl CloseBehavior {
    pub const ALL: [Self; 2] = [Self::Exit, Self::Tray];

    pub fn label(self) -> &'static str {
        match self {
            Self::Exit => i18n::get("bclash.close_behavior.exit"),
            Self::Tray => i18n::get("bclash.close_behavior.tray"),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            accent: Accent::default(),
            zoom: 100,
            system_frame: false,
            remember_window: true,
            window_size: None,
            window_maximized: false,
            start_hidden: false,
            close_behavior: CloseBehavior::Exit,
            auto_elevate: false,
            github_proxy: GithubProxy::None,
            ip_purity_site: IpPuritySite::default(),
            show_ip_purity: true,
            healthcheck_on_start: true,
            system_proxy: false,
            show_prerelease: false,
            table_widths: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub const ZOOMS: [u16; 6] = [75, 100, 125, 150, 175, 200];

    pub fn uses_tray(&self) -> bool {
        self.start_hidden || self.close_behavior == CloseBehavior::Tray
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.zoom) / 100.0
    }

    pub fn initial_size(&self) -> [f32; 2] {
        if self.remember_window
            && let Some(size) = self.window_size
        {
            return size.map(|value| value as f32);
        }
        [1000.0, 680.0].map(|value| value * self.scale())
    }

    fn normalize(&mut self) {
        self.zoom = self
            .zoom
            .clamp(Self::ZOOMS[0], Self::ZOOMS[Self::ZOOMS.len() - 1]);
        self.window_size = self
            .window_size
            .filter(|size| size.iter().all(|value| (240..=32_768).contains(value)));
        if !self.remember_window {
            self.window_size = None;
            self.window_maximized = false;
        }
        for widths in self.table_widths.values_mut() {
            widths.retain(|width| (16..=4096).contains(width));
        }
        self.table_widths.remove("connections");
        self.table_widths.remove("rules");
    }
}

pub struct Preferences {
    pub values: Settings,
    path: PathBuf,
    saved: Settings,
    save_at: Option<Instant>,
    error: Option<String>,
    readable: bool,
}

impl Preferences {
    pub fn load(path: PathBuf) -> Self {
        let loaded = match File::open(&path) {
            Ok(file) => serde_json::from_reader::<_, Settings>(file)
                .map_err(|_| i18n::get("bclash.error.settings_parse").to_owned()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(err) => Err(i18n::format("bclash.error.settings_read", &[&err.kind()])),
        };
        let readable = loaded.is_ok();
        let (mut values, error) = match loaded {
            Ok(values) => (values, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        values.normalize();
        let saved = values.clone();
        Self {
            values,
            path,
            saved,
            save_at: None,
            error,
            readable,
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn schedule_save(&mut self, previous: Settings, owns_instance: bool) -> Option<Duration> {
        if !self.readable || !owns_instance || self.saved == self.values {
            self.save_at = None;
            return None;
        }
        let now = Instant::now();
        if previous != self.values || (self.save_at.is_none() && self.error.is_none()) {
            self.save_at = Some(now + Duration::from_millis(300));
        }
        if let Some(remaining) = self.save_at?.checked_duration_since(now)
            && !remaining.is_zero()
        {
            return Some(remaining);
        }
        self.flush(owns_instance);
        None
    }

    pub fn flush(&mut self, owns_instance: bool) {
        self.save_at = None;
        if !self.readable || !owns_instance || self.saved == self.values {
            return;
        }
        match self.write() {
            Ok(()) => {
                self.saved = self.values.clone();
                self.error = None;
            }
            Err(error) => {
                self.error = Some(i18n::format(
                    "bclash.error.settings_write",
                    &[&error.kind()],
                ));
            }
        }
    }

    fn write(&self) -> io::Result<()> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid settings path"))?;
        let mut staged = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(staged.as_file_mut(), &self.values)?;
        writeln!(staged)?;
        staged.as_file().sync_all()?;
        staged.persist(&self.path).map_err(|err| err.error)?;
        Ok(())
    }
}
