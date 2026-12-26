use std::path::PathBuf;

use askama::Template;
use jiff::Timestamp;
use metis_gateway_api::{
    AccountPage, CodesPage, ConsentPage, FONTS, Icon, MessagePage, PasswordPage, Permission,
    SignInPage, Wait,
};
use metis_gateway_contract::account::{MIN_PASSWORD_CHARS, RecoveryCode};
use metis_gateway_contract::oauth::Scope;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pages")
}

const DOMAIN: &str = "quillfeather.org";
const REDIRECT: &str = "https://lantern.quillfeather.org/callback";
const LINK: &str = "link_kiln-ledger-81";

const fn sign_in() -> SignInPage<'static> {
    SignInPage {
        domain: DOMAIN,
        client_name: "Lantern Metis",
        error: None,
        wait: None,
        name: "",
        client_id: "client-lantern",
        redirect_uri: REDIRECT,
        state: "kiln-81",
        scope: "mail calendar",
    }
}

fn consent(scopes: &[Scope]) -> ConsentPage<'static> {
    ConsentPage {
        client_name: "Lantern Metis",
        email: "ana.rivas@quillfeather.org",
        access: scopes.iter().copied().map(Permission::of).collect(),
        back_to: "lantern.quillfeather.org",
        consent: "kiln-consent-81.mac",
        client_id: "client-lantern",
        redirect_uri: REDIRECT,
        state: "kiln-81",
        scope: "mail calendar",
    }
}

const fn password() -> PasswordPage<'static> {
    PasswordPage {
        domain: DOMAIN,
        error: None,
        wait: None,
        name: "",
        token: "",
        from_link: false,
        min_chars: MIN_PASSWORD_CHARS,
        sign_out_apps: false,
    }
}

fn wait(minutes: i64) -> Result<Wait, jiff::Error> {
    let now: Timestamp = "2026-12-19T14:00:00Z".parse()?;
    Ok(Wait::between(
        now,
        now.checked_add(jiff::SignedDuration::from_mins(minutes))?,
    ))
}

fn samples() -> Result<Vec<(&'static str, String)>, Box<dyn std::error::Error>> {
    Ok(rendered()?
        .into_iter()
        .map(|(name, html)| (name, html.replace("\"/fonts/", "\"fonts/")))
        .collect())
}

fn rendered() -> Result<Vec<(&'static str, String)>, Box<dyn std::error::Error>> {
    let codes = (1..=10)
        .map(|n| RecoveryCode::from_random([n, 3, 1, 4, 1, 5, 9, n]).to_string())
        .collect::<Vec<_>>();
    let message = |icon, title, text| MessagePage { icon, title, text };
    Ok(vec![
        ("sign_in.html", sign_in().render()?),
        (
            "sign_in_wrong_password.html",
            SignInPage {
                error: Some("The account name or password is wrong."),
                name: "ana.rivas",
                ..sign_in()
            }
            .render()?,
        ),
        (
            "sign_in_throttled.html",
            SignInPage {
                wait: Some(wait(4)?),
                name: "ana.rivas",
                ..sign_in()
            }
            .render()?,
        ),
        (
            "sign_in_escaped.html",
            SignInPage {
                client_name: "<script>alert(\"Lantern\")</script>",
                ..sign_in()
            }
            .render()?,
        ),
        ("consent.html", consent(&[Scope::Mail]).render()?),
        (
            "consent_several.html",
            consent(&[Scope::Mail, Scope::Drive, Scope::Calendar, Scope::Contacts]).render()?,
        ),
        (
            "account.html",
            AccountPage {
                client_name: "Lantern Metis",
                email: "ana.rivas@quillfeather.org",
                consent: "kiln-consent-81.mac",
                client_id: "client-lantern",
                redirect_uri: REDIRECT,
                state: "kiln-81",
                scope: "mail calendar",
            }
            .render()?,
        ),
        ("password.html", password().render()?),
        (
            "password_from_link.html",
            PasswordPage {
                token: LINK,
                from_link: true,
                ..password()
            }
            .render()?,
        ),
        (
            "password_wrong.html",
            PasswordPage {
                error: Some("The account name, link or recovery code is wrong, used or expired."),
                name: "ana.rivas",
                token: LINK,
                from_link: true,
                ..password()
            }
            .render()?,
        ),
        (
            "password_throttled.html",
            PasswordPage {
                wait: Some(wait(90)?),
                name: "ana.rivas",
                token: LINK,
                from_link: true,
                ..password()
            }
            .render()?,
        ),
        (
            "codes.html",
            CodesPage {
                account: "ana.rivas@quillfeather.org",
                codes: codes.clone(),
                apps_kept: false,
            }
            .render()?,
        ),
        (
            "codes_apps_kept.html",
            CodesPage {
                account: "ana.rivas@quillfeather.org",
                codes,
                apps_kept: true,
            }
            .render()?,
        ),
        (
            "message_unregistered.html",
            message(
                Icon::Alert,
                "Sign-in refused",
                "The app is not registered with this gateway.",
            )
            .render()?,
        ),
        (
            "message_expired.html",
            message(
                Icon::Expired,
                "Sign-in expired",
                "This sign-in has expired. Start again from the app.",
            )
            .render()?,
        ),
        (
            "message_unavailable.html",
            message(
                Icon::Unavailable,
                "Something went wrong",
                "The gateway's storage or mail provider cannot be reached.",
            )
            .render()?,
        ),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = folder();
    std::fs::create_dir_all(&folder)?;
    for entry in std::fs::read_dir(&folder)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "html")
        {
            std::fs::remove_file(path)?;
        }
    }
    for (name, html) in samples()? {
        std::fs::write(folder.join(name), html)?;
    }
    let fonts = folder.join("fonts");
    std::fs::create_dir_all(&fonts)?;
    for font in [&FONTS.inter, &FONTS.mono] {
        std::fs::write(fonts.join(&font.file), font.bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
