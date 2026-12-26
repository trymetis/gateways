use clap::{Args, ValueEnum};
use metis_gateway_contract::address::Domain;

use crate::args::GlobalArgs;
use crate::cloudflare::Site;
use crate::error::CliError;
use crate::output::{print_done, print_json, print_line};
use crate::{keys, setting};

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
    #[doc = "The key to replace"]
    key: Key,
}

impl RotateArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let site = Site::open(&self.domain).await?;
        let worker = site.deployed().await?;
        match self.key {
            Key::AdminKey => {
                let key = keys::admin_key()?;
                site.replace_secret(&worker, setting::ADMIN_KEY, &keys::hashed(&key))
                    .await?;
                if global.json {
                    print_json("adminKey", &key);
                } else {
                    print_line(&key);
                    print_line("The admin key is shown only once.");
                }
            }
            Key::SigningKey => {
                site.replace_secret(&worker, setting::SIGNING_KEYS, &keys::random()?)
                    .await?;
                print_done(global.json, "The signing key is replaced.");
            }
        }
        Ok(())
    }
}
