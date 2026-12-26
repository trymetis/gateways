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

pub fn admin_api(global: &GlobalArgs) -> Result<AdminApi, CliError> {
    let vars = env::variables();
    let url = match &global.url {
        Some(url) => url.clone(),
        None => AddressSettings::from_vars(&vars)?
            .url
            .ok_or(CliError::NoAddress)?,
    };
    let key = KeySettings::from_vars(&vars)?;
    Ok(AdminApi::new(&url, key.admin_key)?)
}
