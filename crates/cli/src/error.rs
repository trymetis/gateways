use std::path::PathBuf;

use metis_gateway_config::SettingError;
use metis_gateway_contract::backend::Chain;
use serde_json::{Value, json};

use crate::api::ApiError;
use crate::avatar::AvatarFileError;
use crate::output::print_json;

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
    #[error("{} cannot be read", .0.display())]
    File(PathBuf, #[source] std::io::Error),
    #[error("{} cannot be used as a picture", .0.display())]
    Avatar(PathBuf, #[source] AvatarFileError),
    #[error("nothing was deleted; add --yes to delete without being asked")]
    Unconfirmed,
}

impl CliError {
    pub fn usage(error: &clap::Error) -> Self {
        let text = error.to_string();
        Self::Usage(text.trim_start_matches("error: ").to_owned())
    }

    pub const fn code(&self) -> &'static str {
        match self {
            Self::Usage(_) => "usage",
            Self::Setting(_) | Self::NoAddress => "setting",
            Self::Api(error) => error.code(),
            Self::File(..) => "file",
            Self::Avatar(..) => "image",
            Self::Unconfirmed => "unconfirmed",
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
        let end = if text.ends_with('.') { "" } else { "." };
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
