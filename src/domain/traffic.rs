use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const TRAFFIC_SAMPLES: usize = 60;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
    pub up_total: Option<u64>,
    pub down_total: Option<u64>,
    #[serde(default)]
    pub time: Option<i64>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TrafficTotals {
    pub processes: BTreeMap<String, Usage>,
    pub hosts: BTreeMap<String, Usage>,
    pub outbounds: BTreeMap<String, Usage>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub upload: u64,
    pub download: u64,
    pub connections: u64,
}

impl Usage {
    pub fn total(self) -> u64 {
        self.upload.saturating_add(self.download)
    }

    pub(crate) fn add_to(self, totals: &mut BTreeMap<String, Self>, name: &str) {
        if let Some(total) = totals.get_mut(name) {
            total.upload = total.upload.saturating_add(self.upload);
            total.download = total.download.saturating_add(self.download);
            total.connections = total.connections.saturating_add(self.connections);
        } else {
            totals.insert(name.to_owned(), self);
        }
    }
}
