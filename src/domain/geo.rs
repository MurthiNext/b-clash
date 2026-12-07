use std::time::SystemTime;

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct GeoConfig {
    pub geo_auto_update: Option<bool>,
    pub geo_update_interval: Option<i64>,
    pub geodata_mode: Option<bool>,
}

#[derive(Deserialize, Serialize)]
pub struct GeoResources {
    pub config: GeoConfig,
    pub files: Result<[GeoFile; 3], String>,
}

#[derive(Deserialize, Serialize)]
pub struct GeoFile {
    pub label: String,
    pub name: String,
    pub status: GeoFileStatus,
}

#[derive(Deserialize, Serialize)]
pub enum GeoFileStatus {
    Present(Option<SystemTime>),
    Missing,
    Unavailable,
}
