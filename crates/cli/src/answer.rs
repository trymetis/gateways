use serde::Serialize;
use serde_json::Value;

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub gateway: GatewayAnswer,
    pub admin_key: Option<String>,
    pub client: Option<ClientSecret>,
    pub dns: Vec<DnsRecord>,
    pub run: Option<Value>,
}
