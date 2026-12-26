use clap::Args;
use metis_gateway_contract::address::{Domain, EmailAddress};
use metis_gateway_contract::web::GatewayUrl;
use semver::Version;
use serde_json::json;

use crate::answer::{Added, DnsRecord, GatewayAnswer};
use crate::api::{AdminApi, ClientSecret, started};
use crate::args::GlobalArgs;
use crate::cloudflare::{Bundle, NewKeys, PROVIDER, RELEASE_FILE, RoutePlan, Site};
use crate::error::CliError;
use crate::keys;
use crate::output::{print_added, print_progress};
use crate::release::Release;

const CLIENT_NAME: &str = "Metis";

#[derive(Debug, Args)]
pub struct CloudflareArgs {
    #[doc = "The mail domain, which is on your Cloudflare account"]
    #[arg(long)]
    domain: Domain,
    #[doc = "Receive mail for these addresses only, separated by commas; every address on the domain without it"]
    #[arg(long, value_delimiter = ',')]
    addresses: Vec<EmailAddress>,
    #[doc = "Address of the app that connects, such as `https://metis.example.com`"]
    #[arg(long)]
    app: Option<GatewayUrl>,
    #[doc = "The gateway's release, the newest without it"]
    #[arg(long)]
    release: Option<Version>,
}

impl CloudflareArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        if let Some(address) = self
            .addresses
            .iter()
            .find(|address| address.domain() != self.domain.as_str())
        {
            return Err(CliError::ForeignAddress(address.clone()));
        }
        let site = Site::open(&self.domain).await?;
        let current = site.worker().await?;
        let plan = site.route_plan(&self.addresses).await?;
        plan.confirm(global)?;
        let release = Release::find(PROVIDER, self.release.as_ref()).await?;
        let bundle = Bundle::read(&release.download(RELEASE_FILE).await?)?;
        print_progress(&format!("Release {} is downloaded", release.version));

        let admin_key = current.is_none().then(keys::admin_key).transpose()?;
        let new_keys = match &admin_key {
            Some(admin_key) => Some(NewKeys {
                admin_key_hash: keys::hashed(admin_key),
                token_key: keys::random()?,
                signing_key: keys::random()?,
            }),
            None => None,
        };
        let url = site
            .deploy(&bundle, current.as_ref(), new_keys.as_ref())
            .await?;
        let finished = self.finish(&site, plan, &url, admin_key.as_deref()).await;
        let (dns, client) = match finished {
            Err(error) if admin_key.is_some() => {
                return Err(CliError::Unfinished(Box::new(error)));
            }
            finished => finished?,
        };
        let gateway = GatewayAnswer {
            provider: PROVIDER,
            domain: self.domain.to_string(),
            url,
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
        plan: RoutePlan,
        url: &str,
        admin_key: Option<&str>,
    ) -> Result<(Vec<DnsRecord>, Option<ClientSecret>), CliError> {
        if let Some(app) = &self.app {
            site.allow_app(app.as_str().trim_end_matches('/')).await?;
        }
        started(url).await?;
        print_progress("The gateway answers");
        let mut dns = site.receive(plan).await?;
        dns.extend(site.send().await?);
        let Some(admin_key) = admin_key else {
            return Ok((dns, None));
        };
        let Ok(admin_key) = admin_key.parse();
        let address = url.parse().map_err(|_| CliError::NoAddress)?;
        let api = AdminApi::new(&address, admin_key)?;
        let client = api.create_client(&json!({ "name": CLIENT_NAME })).await?;
        if let Some(app) = &self.app {
            let domain = json!({ "domain": app.host() });
            api.update_client(&client.id, &domain).await?;
        }
        Ok((dns, Some(client)))
    }
}
