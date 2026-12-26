use std::sync::LazyLock;

use askama::Template;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY, X_FRAME_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::oauth::Scope;
use sha2::{Digest, Sha256};

pub mod styles {
    include!(concat!(env!("OUT_DIR"), "/styles.rs"));
}

pub const JS: &str = include_str!(concat!(env!("OUT_DIR"), "/page.js"));

static POLICY: LazyLock<Option<HeaderValue>> = LazyLock::new(|| {
    HeaderValue::from_str(&format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{}'; font-src 'self'; frame-ancestors 'none'",
        STANDARD.encode(Sha256::digest(JS))
    ))
    .ok()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    pub at: String,
    pub after: String,
}

impl Wait {
    #[must_use]
    pub fn between(now: Timestamp, until: Timestamp) -> Self {
        let seconds = until.duration_since(now).as_secs();
        let minutes = seconds.saturating_add(59).div_euclid(60).max(1);
        let after = if minutes < 60 {
            format!("in {}", count(minutes, "minute", "minutes"))
        } else {
            let hours = count(minutes / 60, "hour", "hours");
            match minutes % 60 {
                0 => format!("in {hours}"),
                rest => format!("in {hours} {}", count(rest, "minute", "minutes")),
            }
        };
        Self {
            at: until.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
            after,
        }
    }
}

fn count(n: i64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Mail,
    Drive,
    Calendar,
    Contacts,
    Notifications,
    Alert,
    Expired,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permission {
    pub icon: Icon,
    pub title: &'static str,
    pub detail: &'static str,
}

impl Permission {
    #[must_use]
    pub const fn of(scope: Scope) -> Self {
        let (icon, title, detail) = match scope {
            Scope::Mail => (
                Icon::Mail,
                "Your mail",
                "Read, send, move and delete your messages",
            ),
            Scope::Drive => (
                Icon::Drive,
                "Your drive",
                "Read, upload, change and delete your files",
            ),
            Scope::Calendar => (
                Icon::Calendar,
                "Your calendar",
                "Read, create, change and delete your events, and answer invitations",
            ),
            Scope::Contacts => (
                Icon::Contacts,
                "Your contacts",
                "Read, create, change and delete your contacts",
            ),
            Scope::Subscriptions => (
                Icon::Notifications,
                "Notifications about your changes",
                "Be told when something it can reach changes",
            ),
        };
        Self {
            icon,
            title,
            detail,
        }
    }
}

#[derive(Debug, Template)]
#[template(path = "pages/sign_in.html")]
pub struct SignInPage<'a> {
    pub domain: &'a str,
    pub client_name: &'a str,
    pub error: Option<&'a str>,
    pub wait: Option<Wait>,
    pub name: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub state: &'a str,
    pub scope: &'a str,
}

#[derive(Debug, Template)]
#[template(path = "pages/account.html")]
pub struct AccountPage<'a> {
    pub client_name: &'a str,
    pub email: &'a str,
    pub consent: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub state: &'a str,
    pub scope: &'a str,
}

#[derive(Debug, Template)]
#[template(path = "pages/consent.html")]
pub struct ConsentPage<'a> {
    pub client_name: &'a str,
    pub email: &'a str,
    pub access: Vec<Permission>,
    pub back_to: &'a str,
    pub consent: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub state: &'a str,
    pub scope: &'a str,
}

#[derive(Debug, Template)]
#[template(path = "pages/password.html")]
pub struct PasswordPage<'a> {
    pub domain: &'a str,
    pub error: Option<&'a str>,
    pub wait: Option<Wait>,
    pub name: &'a str,
    pub token: &'a str,
    pub from_link: bool,
    pub min_chars: usize,
    pub sign_out_apps: bool,
}

#[derive(Debug, Template)]
#[template(path = "pages/codes.html")]
pub struct CodesPage<'a> {
    pub account: &'a str,
    pub codes: Vec<String>,
    pub apps_kept: bool,
}

#[derive(Debug, Template)]
#[template(path = "pages/message.html")]
pub struct MessagePage<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub text: &'a str,
}

fn failed() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "The page could not be shown.",
    )
        .into_response()
}

pub fn page(status: StatusCode, template: &impl Template) -> Response {
    let body = match template.render() {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "a page failed to render");
            return failed();
        }
    };
    let Some(policy) = POLICY.clone() else {
        tracing::error!("the page policy could not be written");
        return failed();
    };
    let mut response = (status, body).into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_SECURITY_POLICY, policy);
    for (name, value) in [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (X_FRAME_OPTIONS, "DENY"),
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

pub fn message(status: StatusCode, icon: Icon, title: &str, text: &str) -> Response {
    page(status, &MessagePage { icon, title, text })
}

#[cfg(test)]
mod tests;
