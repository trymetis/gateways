use metis_gateway_config::settings;

#[settings(prefix = "SES_")]
#[derive(Debug, Clone)]
pub struct SesSettings {
    pub configuration_set: Option<String>,
    pub inbound_bucket: Option<String>,
    #[setting(default = String::from("inbound/"))]
    pub inbound_prefix: String,
}
