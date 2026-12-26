mod cloudflare;
mod resend;
mod ses;

use clap::Subcommand;
use metis_gateway_contract::web::GatewayUrl;
use serde_json::json;

use crate::api::{AdminApi, ClientSecret};
use crate::args::GlobalArgs;
use crate::error::CliError;

const CLIENT_NAME: &str = "Metis";

#[derive(Debug, Subcommand)]
pub enum AddCommand {
    #[doc = "Set up a gateway on Cloudflare, or update it"]
    Cloudflare(cloudflare::CloudflareArgs),
    #[doc = "Set up a gateway on AWS with Amazon SES, or update it"]
    Ses(ses::SesArgs),
    #[doc = "Set up a gateway you run yourself, with Resend for its mail, or update it"]
    Resend(resend::ResendArgs),
}

impl AddCommand {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        match self {
            Self::Cloudflare(command) => command.run(global).await,
            Self::Ses(command) => command.run(global).await,
            Self::Resend(command) => command.run(global).await,
        }
    }
}

fn origin(app: &GatewayUrl) -> &str {
    app.as_str().trim_end_matches('/')
}

async fn first_client(
    url: &str,
    admin_key: &str,
    app: Option<&GatewayUrl>,
) -> Result<ClientSecret, CliError> {
    let Ok(admin_key) = admin_key.parse();
    let address = url.parse().map_err(|_| CliError::NoAddress)?;
    let api = AdminApi::new(&address, admin_key)?;
    let client = api.create_client(&json!({ "name": CLIENT_NAME })).await?;
    if let Some(app) = app {
        let domain = json!({ "domain": app.host() });
        api.update_client(&client.id, &domain).await?;
    }
    Ok(client)
}
