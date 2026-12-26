use std::path::PathBuf;

use clap::Args;
use metis_gateway_contract::account::AccountName;

use crate::args::GlobalArgs;
use crate::avatar::{self, Fill};
use crate::error::CliError;
use crate::output::print_done;
use crate::target::admin_api;

#[derive(Debug, Args)]
pub struct AvatarArgs {
    #[doc = "The account's name, the part of its address before the @"]
    name: AccountName,
    #[doc = "A PNG, JPEG, WebP, GIF, BMP, TIFF or ICO image of any size; its centre is kept"]
    #[arg(required_unless_present = "remove", conflicts_with = "remove")]
    file: Option<PathBuf>,
    #[doc = "Colour behind a transparent image, in hexadecimal such as `1a73e8`, or `none` to keep it transparent"]
    #[arg(long, default_value = "ffffff", conflicts_with = "remove")]
    fill: Fill,
    #[doc = "Go back to the picture made from the account's name"]
    #[arg(long)]
    remove: bool,
}

impl AvatarArgs {
    pub async fn run(self, global: &GlobalArgs) -> Result<(), CliError> {
        let api = admin_api(global)?;
        let Some(path) = self.file else {
            api.remove_avatar(self.name.as_str()).await?;
            print_done(global.json, "The account's picture is removed.");
            return Ok(());
        };
        let file = std::fs::read(&path).map_err(|error| CliError::File(path.clone(), error))?;
        let avatar =
            avatar::from_file(&file, self.fill).map_err(|error| CliError::Avatar(path, error))?;
        api.set_avatar(self.name.as_str(), &avatar).await?;
        print_done(global.json, "The account's picture is set.");
        Ok(())
    }
}
