use clap::Args;
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::web::GatewayUrl;
use semver::Version;

use crate::answer::{Added, GatewayAnswer};
use crate::args::GlobalArgs;
use crate::cloudflare;
use crate::error::CliError;
use crate::input::confirm;
use crate::keys::{self, NewKeys};
use crate::output::{print_added, print_progress};
use crate::release::Release;
use crate::resend::{self, Container, PROVIDER, Site, Webhook};
use crate::target::address;

#[derive(Debug, Args)]
pub struct ResendArgs {
    #[doc = "The mail domain"]
    #[arg(long)]
    domain: Domain,
    #[doc = "The gateway's release, the newest without it"]
    #[arg(long)]
    release: Option<Version>,
    #[doc = "Address Resend tells about mail when the gateway's own is private, such as a tunnel's; it is kept until another is given"]
    #[arg(long, conflicts_with = "no_webhook")]
    webhook_url: Option<GatewayUrl>,
    #[doc = "Let the gateway ask Resend for its mail, with no webhook; what becomes of sent mail is then not known"]
    #[arg(long)]
    no_webhook: bool,
}

impl ResendArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let url = address(global)?;
        let current = resend::container(&self.domain);
        let before = current.as_ref().and_then(Container::webhook);
        let endpoint = if self.no_webhook {
            None
        } else {
            resend::heard_at(&url, self.webhook_url.as_ref(), current.as_ref())?
        };
        let site = Site::open()?;
        let standing = match &endpoint {
            Some(endpoint) => site.webhook(endpoint).await?,
            None => None,
        };
        let standing_domain = site.standing_domain(&self.domain).await?;
        if current.is_none() {
            if standing.is_some() {
                confirm(
                    "A gateway is set up at this address already, and its settings are not in the environment. Give it new keys, which signs everyone out?",
                    global,
                )?;
            } else if standing_domain.is_some() {
                confirm(
                    "The domain is on Resend already, so a gateway may be running for it, and no gateway's settings are in the environment. Make new keys, which signs everyone out of that gateway?",
                    global,
                )?;
            }
        }
        let release = Release::find(PROVIDER, self.release.as_ref()).await?;
        let domain = site.domain(&self.domain, standing_domain).await?;
        let dns = cloudflare::publish(&self.domain, resend::records(&domain)).await?;
        site.verify(&domain).await?;

        let admin_key = current.is_none().then(keys::admin_key).transpose()?;
        let new_keys = admin_key.as_deref().map(NewKeys::under).transpose()?;
        let webhook = match &endpoint {
            Some(endpoint) => Some(Webhook {
                address: self.webhook_url.as_ref().map(ToString::to_string),
                secret: site
                    .listen(endpoint, standing, before.as_ref() == Some(endpoint))
                    .await?,
            }),
            None => None,
        };
        let environment = site.environment(
            &self.domain,
            &url,
            current.as_ref(),
            new_keys.as_ref(),
            webhook.as_ref(),
        );
        if let Some(before) = before.filter(|before| endpoint.as_ref() != Some(before)) {
            site.stop(&before).await?;
        }
        let release = release.version.to_string();
        let run = resend::run(environment, &release)?;
        print_progress("The gateway is ready to be started");
        print_added(
            global.json,
            &Added {
                gateway: GatewayAnswer {
                    provider: PROVIDER,
                    domain: self.domain.to_string(),
                    url: url.as_str().trim_end_matches('/').to_owned(),
                    release,
                },
                admin_key,
                client: None,
                dns,
                run: Some(run),
            },
        );
        Ok(())
    }
}
