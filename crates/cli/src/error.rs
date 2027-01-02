use std::path::PathBuf;

use metis_gateway_config::SettingError;
use metis_gateway_contract::address::{Domain, EmailAddress};
use metis_gateway_contract::backend::Chain;
use serde_json::{Value, json};

use crate::api::ApiError;
use crate::avatar::AvatarFileError;
use crate::cloudflare::{BundleError, CloudflareError, SiteError, UploadsError};
use crate::database::UnknownDatabase;
use crate::output::print_json;
use crate::release::ReleaseError;
use crate::resend::ResendError;
use crate::ses::{AwsError, Searched, SesError};
use crate::setting::ChangeError;

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error("no gateway is named; give its address with --url or METIS_GATEWAY_URL")]
    NoAddress,
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error("the file {} cannot be read", .0.display())]
    File(PathBuf, #[source] std::io::Error),
    #[error("the file {} cannot be used as a picture", .0.display())]
    Avatar(PathBuf, #[source] AvatarFileError),
    #[error("nothing was changed, because this needs a yes; add --yes to give it: {0}")]
    Unconfirmed(String),
    #[error(transparent)]
    Cloudflare(#[from] CloudflareError),
    #[error(transparent)]
    Uploads(#[from] UploadsError),
    #[error(transparent)]
    Site(#[from] SiteError),
    #[error(transparent)]
    Aws(#[from] AwsError),
    #[error(transparent)]
    Ses(#[from] SesError),
    #[error(transparent)]
    Resend(#[from] ResendError),
    #[error(transparent)]
    Database(#[from] UnknownDatabase),
    #[error("no gateway of the domain {0} is on the accounts whose keys are set{1}")]
    NotDeployed(Domain, Searched),
    #[error(transparent)]
    Release(#[from] ReleaseError),
    #[error(transparent)]
    Bundle(#[from] BundleError),
    #[error(transparent)]
    Change(#[from] ChangeError),
    #[error("the address {0} is not on the gateway's domain")]
    ForeignAddress(EmailAddress),
    #[error("no key can be made")]
    Random(#[from] getrandom::Error),
    #[error(
        "the gateway is deployed but not set up; run `add` again to finish, then `rotate admin-key` and `client create`"
    )]
    Unfinished(#[source] Box<Self>),
}

impl CliError {
    pub fn usage(error: &clap::Error) -> Self {
        let text = error.to_string();
        Self::Usage(text.trim_start_matches("error: ").to_owned())
    }

    pub const fn code(&self) -> &'static str {
        match self {
            Self::Usage(_) | Self::ForeignAddress(_) => "usage",
            Self::Setting(_) | Self::NoAddress | Self::Change(_) | Self::Database(_) => "setting",
            Self::Api(error) => error.code(),
            Self::File(..) => "file",
            Self::Avatar(..) => "image",
            Self::Unconfirmed(_) => "unconfirmed",
            Self::Cloudflare(_) | Self::Uploads(_) => "cloudflare",
            Self::Site(error) => error.code(),
            Self::Aws(_) => "aws",
            Self::Ses(error) => error.code(),
            Self::Resend(error) => error.code(),
            Self::NotDeployed(..) => "not_deployed",
            Self::Release(_) | Self::Bundle(_) => "release",
            Self::Random(_) => "random",
            Self::Unfinished(_) => "unfinished",
        }
    }

    fn text(&self) -> String {
        let text = Chain(self).to_string();
        let text = text.trim();
        let mut chars = text.chars();
        let first = chars.next().map_or_default(|first| {
            if chars.as_str().starts_with(char::is_lowercase) {
                first.to_uppercase().to_string()
            } else {
                first.to_string()
            }
        });
        let end = if text.ends_with(['.', '?']) { "" } else { "." };
        format!("{first}{}{end}", chars.as_str())
    }

    fn json(&self) -> Value {
        json!({ "code": self.code(), "message": self.text() })
    }

    pub fn print(&self, json: bool) {
        if json {
            print_json("error", &self.json());
        } else {
            eprintln!("{}", self.text());
        }
    }
}

#[cfg(test)]
mod tests;
