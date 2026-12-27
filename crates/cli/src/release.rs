use std::time::Duration;

use reqwest::{Client, StatusCode};
use semver::Version;
use serde::Deserialize;

use crate::keys;

const RELEASES: &str = "https://api.github.com/repos/trymetis/gateways/releases";
const AGENT: &str = "metis-gateway";
const DIGEST_KIND: &str = "sha256:";
const ANSWER_WITHIN: Duration = Duration::from_mins(10);

#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    #[error("the releases on GitHub cannot be reached")]
    Unreachable(#[source] reqwest::Error),
    #[error("the {0} gateway has no release")]
    None(String),
    #[error("the {gateway} gateway has no release {version}")]
    Unknown { gateway: String, version: Version },
    #[error("the release {tag} lacks {file}")]
    Incomplete { tag: String, file: String },
    #[error("the downloaded {0} does not match its checksum")]
    Altered(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Listed {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    tag: String,
    assets: Vec<Asset>,
}

fn newest(listed: Vec<Listed>, gateway: &str) -> Option<Release> {
    let prefix = format!("gateway-{gateway}-v");
    listed
        .into_iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = release.tag_name.strip_prefix(&prefix)?.parse().ok()?;
            Some(Release {
                version,
                tag: release.tag_name,
                assets: release.assets,
            })
        })
        .max_by(|left, right| left.version.cmp(&right.version))
}

fn client() -> Result<Client, ReleaseError> {
    Client::builder()
        .user_agent(AGENT)
        .timeout(ANSWER_WITHIN)
        .build()
        .map_err(ReleaseError::Unreachable)
}

impl Release {
    pub async fn find(gateway: &str, version: Option<&Version>) -> Result<Self, ReleaseError> {
        let client = client()?;
        let Some(version) = version else {
            let listed: Vec<Listed> = client
                .get(RELEASES)
                .query(&[("per_page", 100)])
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(ReleaseError::Unreachable)?
                .json()
                .await
                .map_err(ReleaseError::Unreachable)?;
            return newest(listed, gateway).ok_or_else(|| ReleaseError::None(gateway.to_owned()));
        };
        let url = format!("{RELEASES}/tags/gateway-{gateway}-v{version}");
        let answer = client
            .get(url)
            .send()
            .await
            .map_err(ReleaseError::Unreachable)?;
        if answer.status() == StatusCode::NOT_FOUND {
            return Err(ReleaseError::Unknown {
                gateway: gateway.to_owned(),
                version: version.clone(),
            });
        }
        let found: Listed = answer
            .error_for_status()
            .map_err(ReleaseError::Unreachable)?
            .json()
            .await
            .map_err(ReleaseError::Unreachable)?;
        Ok(Self {
            version: version.clone(),
            tag: found.tag_name,
            assets: found.assets,
        })
    }

    pub fn newer_than(self, running: &str) -> Option<Version> {
        let running: Version = running.parse().ok()?;
        (self.version > running).then_some(self.version)
    }

    pub async fn download(&self, file: &str) -> Result<Vec<u8>, ReleaseError> {
        let incomplete = || ReleaseError::Incomplete {
            tag: self.tag.clone(),
            file: file.to_owned(),
        };
        let asset = self
            .assets
            .iter()
            .find(|asset| asset.name == file)
            .ok_or_else(incomplete)?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix(DIGEST_KIND))
            .ok_or_else(incomplete)?;
        let bytes = client()?
            .get(&asset.browser_download_url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(ReleaseError::Unreachable)?
            .bytes()
            .await
            .map_err(ReleaseError::Unreachable)?;
        if keys::hashed(&bytes) != digest {
            return Err(ReleaseError::Altered(file.to_owned()));
        }
        Ok(bytes.into())
    }
}

#[cfg(test)]
mod tests;
