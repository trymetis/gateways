use std::collections::BTreeMap;

use serde::Serialize;

use crate::api::ClientSecret;

#[derive(Debug, Serialize)]
pub struct GatewayAnswer {
    pub provider: &'static str,
    pub domain: String,
    pub url: String,
    pub release: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DnsRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub value: String,
    pub priority: Option<u16>,
    pub added: bool,
}

impl DnsRecord {
    pub const fn new(kind: String, name: String, value: String, priority: Option<u16>) -> Self {
        Self {
            kind,
            name,
            value,
            priority,
            added: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    pub image: Option<String>,
    pub port: u16,
    pub volume: Option<&'static str>,
    pub environment: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_key: Option<String>,
    pub run: Option<Run>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub gateway: GatewayAnswer,
    pub admin_key: Option<String>,
    pub client: Option<ClientSecret>,
    pub dns: Vec<DnsRecord>,
    pub run: Option<Run>,
}
