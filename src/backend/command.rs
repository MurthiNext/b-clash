use serde::{Deserialize, Serialize};

use crate::{
    domain::{KernelRelease, RoutingMode},
    settings::{GithubProxy, IpPuritySite},
};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum ReleasesRequest {
    Initial,
    Refresh,
    More,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Command {
    Start,
    Stop,
    SwitchKernel(KernelRelease),
    CancelDownload,
    FetchReleases(ReleasesRequest),
    Select(Selection),
    SwitchMode(RoutingMode),
    HealthCheck(TestScope),
    IpPureTest {
        scope: TestScope,
        site: IpPuritySite,
    },
    ClearLogs,
    SetGithubProxy(GithubProxy),
    SetHealthCheckOnStart(bool),
    SetSystemProxy(bool),
    SetTun(bool),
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
