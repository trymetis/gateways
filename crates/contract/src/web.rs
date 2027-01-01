use std::fmt;
use std::marker::PhantomData;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

pub const MAX_URL_BYTES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WebUrlError {
    #[error("a URL is at most {MAX_URL_BYTES} bytes")]
    TooLong,
    #[error("a URL cannot be read")]
    Invalid,
    #[error(
        "a URL must use https; where http is allowed, it only reaches this machine or a private network"
    )]
    Scheme,
    #[error("a URL must name a host")]
    NoHost,
    #[error("a URL cannot carry a user name or password")]
    Credentials,
    #[error("a URL cannot carry a fragment")]
    Fragment,
    #[error("the address must end at its host, with no path")]
    Path,
}

const LOCALHOST: &str = "localhost";
const PRIVATE_SUFFIXES: [&str; 4] = [".localhost", ".local", ".internal", ".home.arpa"];

pub trait UrlRule {
    const HOST_ALONE: bool = false;

    fn plain_http(host: &Host<&str>) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HttpsOrPrivateHttp;

impl UrlRule for HttpsOrPrivateHttp {
    fn plain_http(host: &Host<&str>) -> bool {
        is_private(host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HttpsOrLoopbackHttp;

impl UrlRule for HttpsOrLoopbackHttp {
    fn plain_http(host: &Host<&str>) -> bool {
        is_loopback(host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GatewayHost;

impl UrlRule for GatewayHost {
    const HOST_ALONE: bool = true;

    fn plain_http(host: &Host<&str>) -> bool {
        is_private(host)
    }
}

pub type GatewayUrl = WebUrl<GatewayHost>;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[serde(bound(serialize = "R: Clone", deserialize = "R: UrlRule"))]
pub struct WebUrl<R>(Url, PhantomData<R>);

impl<R> WebUrl<R> {
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    #[must_use]
    pub fn host(&self) -> String {
        self.0.host_str().unwrap_or_default().to_owned()
    }
}

impl<R: UrlRule> TryFrom<String> for WebUrl<R> {
    type Error = WebUrlError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        check::<R>(&value).map(|url| Self(url, PhantomData))
    }
}

impl<R: UrlRule> FromStr for WebUrl<R> {
    type Err = WebUrlError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        check::<R>(value).map(|url| Self(url, PhantomData))
    }
}

impl<R> From<WebUrl<R>> for String {
    fn from(value: WebUrl<R>) -> Self {
        value.0.into()
    }
}

impl<R> fmt::Display for WebUrl<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

fn is_loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => domain.eq_ignore_ascii_case(LOCALHOST),
        Host::Ipv4(address) => *address == Ipv4Addr::LOCALHOST,
        Host::Ipv6(address) => *address == Ipv6Addr::LOCALHOST,
    }
}

const fn is_shared(address: Ipv4Addr) -> bool {
    matches!(address.octets(), [100, 64..=127, _, _])
}

pub(crate) fn is_private(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let domain = domain.strip_suffix('.').unwrap_or(domain);
            !domain.contains('.')
                || PRIVATE_SUFFIXES
                    .iter()
                    .any(|suffix| domain.ends_with(suffix))
        }
        Host::Ipv4(address) => address.is_loopback() || address.is_private() || is_shared(*address),
        Host::Ipv6(address) => address.is_loopback() || address.is_unique_local(),
    }
}

fn check<R: UrlRule>(value: &str) -> Result<Url, WebUrlError> {
    if value.len() > MAX_URL_BYTES {
        return Err(WebUrlError::TooLong);
    }
    let url = Url::parse(value).map_err(|error| match error {
        url::ParseError::EmptyHost => WebUrlError::NoHost,
        _ => WebUrlError::Invalid,
    })?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(WebUrlError::Credentials);
    }
    if url.fragment().is_some() {
        return Err(WebUrlError::Fragment);
    }
    let host = url.host().ok_or(WebUrlError::NoHost)?;
    match url.scheme() {
        "https" => {}
        "http" if R::plain_http(&host) => {}
        _ => return Err(WebUrlError::Scheme),
    }
    if R::HOST_ALONE && (url.path() != "/" || url.query().is_some()) {
        return Err(WebUrlError::Path);
    }
    Ok(url)
}

#[cfg(test)]
mod tests;
