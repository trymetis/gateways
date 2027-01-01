use super::*;

type Https = WebUrl<HttpsOrPrivateHttp>;
type LoopbackAllowed = WebUrl<HttpsOrLoopbackHttp>;

#[test]
fn plain_http_is_accepted_within_a_private_network() {
    for private in [
        "http://gateway:8080",
        "http://gateway.:8080",
        "http://localhost:8080",
        "http://k7q2glaze.lambda-url.us-east-1.localhost:4566",
        "http://nas.local",
        "http://mail.kiln.internal",
        "http://studio.home.arpa",
        "http://127.0.0.2",
        "http://10.4.0.9",
        "http://172.31.255.1",
        "http://192.168.1.5:8080",
        "http://100.64.0.1",
        "http://100.127.255.254",
        "http://[::1]:8080",
        "http://[fd7a:115c:a1e0::5]",
    ] {
        assert!(private.parse::<Https>().is_ok(), "{private}");
    }
}

#[test]
fn plain_http_is_refused_to_an_address_anyone_can_reach() {
    for public in [
        "http://gateway.kilnworks.test",
        "http://localhost.kilnworks.test",
        "http://router.lan",
        "http://172.32.0.1",
        "http://100.63.255.255",
        "http://100.128.0.1",
        "http://169.254.169.254",
        "http://8.8.8.8",
        "http://[2001:db8::5]",
        "http://[fe80::5]",
    ] {
        assert_eq!(
            public.parse::<Https>(),
            Err(WebUrlError::Scheme),
            "{public}"
        );
    }
}

#[test]
fn plain_http_to_localhost_is_accepted_where_loopback_is_allowed() {
    assert!(
        "http://localhost:3000/cb"
            .parse::<LoopbackAllowed>()
            .is_ok()
    );
}

#[test]
fn plain_http_to_an_ipv6_loopback_is_accepted_where_loopback_is_allowed() {
    assert!("http://[::1]:8080/cb".parse::<LoopbackAllowed>().is_ok());
}

#[test]
fn plain_http_to_another_host_is_refused_even_where_loopback_is_allowed() {
    assert_eq!(
        "http://metis.example.org/cb".parse::<LoopbackAllowed>(),
        Err(WebUrlError::Scheme)
    );
}

#[test]
fn a_url_with_a_user_name_is_refused() {
    assert_eq!(
        "https://ana@hooks.example.net/in".parse::<Https>(),
        Err(WebUrlError::Credentials)
    );
}

#[test]
fn a_url_with_a_fragment_is_refused() {
    assert_eq!(
        "https://hooks.example.net/in#x".parse::<Https>(),
        Err(WebUrlError::Fragment)
    );
}

#[test]
fn a_url_without_a_host_is_refused() {
    assert_eq!("https://".parse::<Https>(), Err(WebUrlError::NoHost));
}

#[test]
fn plain_http_to_another_loopback_address_is_refused() {
    assert_eq!(
        "http://127.0.0.2/cb".parse::<LoopbackAllowed>(),
        Err(WebUrlError::Scheme)
    );
}

#[test]
fn a_url_of_another_scheme_is_refused() {
    assert_eq!(
        "ftp://files.example.net/".parse::<Https>(),
        Err(WebUrlError::Scheme)
    );
}

#[test]
fn a_url_longer_than_the_limit_is_refused() {
    let url = format!("https://hooks.example.net/{}", "p".repeat(MAX_URL_BYTES));
    assert_eq!(url.parse::<Https>(), Err(WebUrlError::TooLong));
}

#[test]
fn a_gateway_is_reached_over_plain_http_within_a_private_network_only() {
    assert!("http://gateway:8080".parse::<GatewayUrl>().is_ok());
    assert_eq!(
        "http://gateway.kilnworks.test".parse::<GatewayUrl>(),
        Err(WebUrlError::Scheme)
    );
}

#[test]
fn a_gateways_address_carries_no_path() {
    for below in [
        "https://kilnworks.test/gateway",
        "https://kilnworks.test/?gateway=1",
    ] {
        assert_eq!(below.parse::<GatewayUrl>(), Err(WebUrlError::Path));
    }
}

#[test]
fn a_redirect_address_uses_plain_http_only_to_the_loopback_hosts_themselves() {
    assert_eq!(
        "http://app.localhost/cb".parse::<LoopbackAllowed>(),
        Err(WebUrlError::Scheme)
    );
}
