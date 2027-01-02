use clap::{Args, ValueEnum};
use metis_gateway_contract::address::Domain;

use crate::answer::Changed;
use crate::args::GlobalArgs;
use crate::deployed::Deployed;
use crate::error::CliError;
use crate::keys;
use crate::output::print_changed;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Key {
    #[doc = "The key these commands use"]
    AdminKey,
    #[doc = "The key the gateway signs its notifications with"]
    SigningKey,
}

#[derive(Debug, Args)]
pub struct RotateArgs {
    #[doc = "The gateway's mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The AWS region the gateway is in, to look there only"]
    #[arg(long)]
    region: Option<String>,
    #[doc = "The key to replace"]
    key: Key,
}

impl RotateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let gateway = Deployed::find(&self.domain, self.region).await?;
        let (text, changed) = match self.key {
            Key::AdminKey => {
                let key = keys::admin_key()?;
                let run = gateway.replace_admin_key(&key).await?;
                let text = format!("{key}\nThe admin key is shown only once.");
                let admin_key = Some(key);
                (text, Changed { admin_key, run })
            }
            Key::SigningKey => {
                let run = gateway.replace_signing_key(&keys::random()?).await?;
                let admin_key = None;
                let text = "The signing key is replaced.".to_owned();
                (text, Changed { admin_key, run })
            }
        };
        print_changed(global.json, &text, &changed);
        Ok(())
    }
}
