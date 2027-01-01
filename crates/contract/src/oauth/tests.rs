use proptest::prelude::*;

use super::*;

#[test]
fn scopes_read_from_space_separated_names_in_any_order() {
    let scopes: ScopeSet = "subscriptions mail  contacts mail".parse().unwrap();
    assert_eq!(scopes.to_string(), "mail contacts subscriptions");
}

#[test]
fn an_empty_scope_list_is_refused() {
    assert_eq!(" ".parse::<ScopeSet>(), Err(OAuthValueError::ScopeEmpty));
}

#[test]
fn an_unknown_scope_is_refused() {
    assert_eq!(
        "mail tasks".parse::<ScopeSet>(),
        Err(OAuthValueError::Scope(UnknownScope("tasks".to_owned())))
    );
}

#[test]
fn a_client_name_with_a_newline_is_refused() {
    assert_eq!(
        "Quill\nfeather".parse::<ClientName>(),
        Err(OAuthValueError::ClientName)
    );
}

#[test]
fn a_host_on_a_private_network_is_a_client_domain() {
    for (given, kept) in [
        ("LocalHost", "localhost"),
        ("[::1]", "[::1]"),
        ("metis", "metis"),
        ("192.168.1.5", "192.168.1.5"),
        ("[FD00::5]", "[fd00::5]"),
    ] {
        let domain: ClientDomain = given.parse().unwrap();
        assert_eq!(domain.as_str(), kept);
    }
}

#[test]
fn a_client_domain_admits_an_address_at_its_private_host() {
    let domain: ClientDomain = "metis".parse().unwrap();
    let inbound: crate::subscription::SubscriptionUrl =
        "http://metis:3000/api/inbound".parse().unwrap();
    assert!(domain.admits(&inbound.host()));
}

#[test]
fn a_client_domain_admits_a_redirect_on_its_host_whatever_the_port() {
    let domain: ClientDomain = "metis.quillfeather.org".parse().unwrap();
    let redirect: RedirectUri = "https://Metis.Quillfeather.org:8443/oauth/callback"
        .parse()
        .unwrap();
    assert!(domain.admits(&redirect.host()));
}

#[test]
fn a_client_domain_does_not_admit_a_subdomain() {
    let domain: ClientDomain = "quillfeather.org".parse().unwrap();
    let redirect: RedirectUri = "https://evil.quillfeather.org/cb".parse().unwrap();
    assert!(!domain.admits(&redirect.host()));
}

proptest! {
    #[test]
    fn scopes_survive_display(mask in 1_u8..32) {
        let all = [Scope::Mail, Scope::Drive, Scope::Calendar, Scope::Contacts, Scope::Subscriptions];
        let chosen = all.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, s)| *s);
        let scopes = ScopeSet::new(chosen).unwrap();
        prop_assert_eq!(scopes.to_string().parse::<ScopeSet>().unwrap(), scopes);
    }
}
