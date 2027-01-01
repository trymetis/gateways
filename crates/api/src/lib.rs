mod account;
mod admin;
mod auth;
mod avatar;
mod calendar;
mod changes;
mod contacts;
mod discovery;
mod drive;
mod error;
mod extract;
#[cfg(test)]
mod fakes;
mod fonts;
mod gateway;
mod lines;
mod mail;
mod metrics;
mod notify;
mod oauth;
mod openapi;
mod pages;
mod router;
mod session;
mod settings;
mod subscription;
mod sweep;
mod token;
mod upload;
mod wire;

pub use error::{ApiError, ErrorBody};
pub use fonts::{FONTS, Font, Fonts};
pub use gateway::Gateway;
pub use mail::{Incoming, IngestError, IngestReport, Verdict, ingest, unstored};
pub use openapi::{ApiDoc, SPEC_VERSION};
pub use pages::{
    AccountPage, CodesPage, ConsentPage, Icon, MessagePage, PasswordPage, Permission, SignInPage,
    Wait,
};
pub use router::build_router;
pub use settings::{EmptyTrashDays, Settings, SettingsError, SigningKeys, TokenKey};
pub use sweep::{SweepError, sweep};
pub use token::{admin_key_sha256, hash as hash_token};
