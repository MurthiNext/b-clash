use serde::{Deserialize, Serialize};

pub const GLOBAL_GROUP: &str = "GLOBAL";

#[derive(Clone, Default, Serialize, Deserialize)]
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

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemProxyState {
    pub desired: bool,
    pub active: bool,
    pub changing: bool,
    pub address: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
}

#[derive(Deserialize, Serialize)]
pub struct Version {
    pub version: String,
}

#[derive(Deserialize, Serialize)]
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

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Notice {
    pub id: u64,
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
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
