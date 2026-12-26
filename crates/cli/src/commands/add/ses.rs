use clap::Args;
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::web::GatewayUrl;
use semver::Version;

use super::{first_client, origin};
use crate::answer::{Added, DnsRecord, GatewayAnswer};
use crate::api::{ClientSecret, started};
use crate::args::GlobalArgs;
use crate::cloudflare;
use crate::error::CliError;
use crate::keys::{self, NewKeys};
use crate::output::{print_added, print_progress};
use crate::release::Release;
use crate::ses::{self, Deployed, PROVIDER, Site};

#[derive(Debug, Args)]
pub struct SesArgs {
    #[doc = "The mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The AWS region, which is one where SES receives mail"]
    #[arg(long)]
    region: String,
    #[doc = "Address of the app that connects, such as `https://metis.example.com`"]
    #[arg(long)]
    app: Option<GatewayUrl>,
    #[doc = "The gateway's release, the newest without it"]
    #[arg(long)]
    release: Option<Version>,
}

impl SesArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let site = Site::open(&self.domain, Some(self.region.clone())).await?;
        let current = site.function().await?;
        let settings = ses::settings(current.as_ref())?;
        let file = ses::release_file(ses::database_url(&settings)?)?;
        let release = Release::find(PROVIDER, self.release.as_ref()).await?;
        let zip = release.download(&file).await?;
        print_progress(&format!("Release {} is downloaded", release.version));

        let admin_key = current.is_none().then(keys::admin_key).transpose()?;
        let new_keys = admin_key.as_deref().map(NewKeys::under).transpose()?;
        let deployed = site
            .deploy(zip, settings, current.as_ref(), new_keys.as_ref())
            .await?;
        let finished = self.finish(&site, &deployed, admin_key.as_deref()).await;
        let (dns, client) = match finished {
            Err(error) if admin_key.is_some() => {
                return Err(CliError::Unfinished(Box::new(error)));
            }
            finished => finished?,
        };
        let gateway = GatewayAnswer {
            provider: PROVIDER,
            domain: self.domain.to_string(),
            url: deployed.url,
            release: release.version.to_string(),
        };
        print_added(
            global.json,
            &Added {
                gateway,
                admin_key,
                client,
                dns,
                run: None,
            },
        );
        Ok(())
    }

    async fn finish(
        &self,
        site: &Site,
        deployed: &Deployed,
        admin_key: Option<&str>,
    ) -> Result<(Vec<DnsRecord>, Option<ClientSecret>), CliError> {
        if let Some(app) = &self.app {
            site.allow_app(origin(app)).await?;
        }
        started(&deployed.url).await?;
        print_progress("The gateway answers");
        let records = site.receive(&deployed.function).await?;
        let dns = cloudflare::publish(&self.domain, records).await?;
        site.warn_of_sandbox().await?;
        let client = match admin_key {
            Some(admin_key) => {
                Some(first_client(&deployed.url, admin_key, self.app.as_ref()).await?)
            }
            None => None,
        };
        Ok((dns, client))
    }
}
