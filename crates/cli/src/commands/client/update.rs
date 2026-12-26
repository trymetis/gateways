use clap::Args;
use metis_gateway_contract::id::ClientId;
use metis_gateway_contract::oauth::{ClientDomain, RedirectUri};
use serde_json::{Map, Value, json};

use crate::args::GlobalArgs;
use crate::error::CliError;
use crate::output::{print_json, print_record};
use crate::target::admin_api;

#[derive(Debug, Args)]
#[group(required = true, multiple = true)]
struct Change {
    #[doc = "Domain the app runs on"]
    #[arg(long, conflicts_with = "remove_domain")]
    domain: Option<ClientDomain>,
    #[doc = "Forget the domain"]
    #[arg(long)]
    remove_domain: bool,
    #[doc = "Address people return to after signing in, on the client's domain"]
    #[arg(long, conflicts_with = "remove_redirect_uri")]
    redirect_uri: Option<RedirectUri>,
    #[doc = "Forget the redirect address, which stops sign-ins"]
    #[arg(long)]
    remove_redirect_uri: bool,
    #[doc = "Whether the app may be notified of changes"]
    #[arg(long, value_name = "true|false")]
    push: Option<bool>,
}

impl Change {
    fn body(&self) -> Value {
        let mut body = Map::new();
        if self.remove_domain || self.domain.is_some() {
            body.insert("domain".to_owned(), json!(self.domain));
        }
        if self.remove_redirect_uri || self.redirect_uri.is_some() {
            body.insert("redirectUri".to_owned(), json!(self.redirect_uri));
        }
        if let Some(push) = self.push {
            body.insert("push".to_owned(), json!(push));
        }
        Value::Object(body)
    }
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    #[doc = "The client's id"]
    id: ClientId,
    #[command(flatten)]
    change: Change,
}

impl UpdateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let client = admin_api(global)?
            .update_client(self.id.as_str(), &self.change.body())
            .await?;
        if global.json {
            print_json("client", &client);
            return Ok(());
        }
        print_record(
            &client,
            ["id", "name", "domain", "redirectUri", "push", "createdAt"],
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
