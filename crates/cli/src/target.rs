use metis_gateway_config::{Secret, settings};
use metis_gateway_contract::web::GatewayUrl;

use crate::api::AdminApi;
use crate::args::GlobalArgs;
use crate::env;
use crate::error::CliError;

#[settings(prefix = "METIS_GATEWAY_")]
#[derive(Debug)]
struct AddressSettings {
    url: Option<GatewayUrl>,
}

#[settings(prefix = "METIS_GATEWAY_")]
#[derive(Debug)]
struct KeySettings {
    admin_key: Secret,
}

pub fn address(global: &GlobalArgs) -> Result<GatewayUrl, CliError> {
    match &global.url {
        Some(url) => Ok(url.clone()),
        None => AddressSettings::from_vars(&env::variables())?
            .url
            .ok_or(CliError::NoAddress),
    }
}

pub fn admin_api(global: &GlobalArgs) -> Result<AdminApi, CliError> {
    admin_api_at(&address(global)?)
}

pub fn admin_api_at(url: &GatewayUrl) -> Result<AdminApi, CliError> {
    let key = KeySettings::from_vars(&env::variables())?;
    Ok(AdminApi::new(url, key.admin_key)?)
}
