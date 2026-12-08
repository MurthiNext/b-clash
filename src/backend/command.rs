use serde::{Deserialize, Serialize};

use crate::{domain::RoutingMode, settings::GithubProxy};

#[derive(Clone, Serialize, Deserialize)]
pub enum Command {
    Start,
    Stop,
    Download,
    Select(Selection),
    SwitchMode(RoutingMode),
    Test(TestScope),
    ClearLogs,
    SetGithubProxy(GithubProxy),
}

#[derive(Clone, Serialize, Deserialize)]
pub enum TestScope {
    Selected { group: String, member: String },
    All,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Selection {
    Choose { group: String, member: String },
    Automatic { group: String },
}

impl Selection {
    pub fn group(&self) -> &str {
        match self {
            Self::Choose { group, .. } | Self::Automatic { group } => group,
        }
    }
}
