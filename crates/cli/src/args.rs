use clap::Args;
use metis_gateway_contract::web::GatewayUrl;

const LAST: usize = 1000;

#[derive(Debug, Args)]
pub struct GlobalArgs {
    #[doc = "Address of the gateway, such as `https://gateway.example.com`; `METIS_GATEWAY_URL` is used without it"]
    #[arg(long, global = true, display_order = LAST)]
    pub url: Option<GatewayUrl>,
    #[doc = "Print the result as JSON"]
    #[arg(long, global = true, display_order = LAST + 1)]
    pub json: bool,
    #[doc = "Answer yes instead of being asked"]
    #[arg(short, long, global = true, display_order = LAST + 2)]
    pub yes: bool,
}
