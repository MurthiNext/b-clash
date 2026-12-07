use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::ProviderResource;

#[derive(Deserialize, Serialize)]
pub struct Rules {
    pub rules: Vec<Rule>,
}

#[derive(Deserialize, Serialize)]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
    pub extra: Option<RuleExtra>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleExtra {
    pub disabled: bool,
    pub hit_count: u64,
}

#[derive(Deserialize, Serialize)]
pub struct RuleProviders {
    pub providers: BTreeMap<String, RuleProvider>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleProvider {
    #[serde(flatten)]
    pub source: ProviderResource,
    pub rule_count: usize,
}
