use super::*;

type Https = WebUrl<HttpsOnly>;
type LoopbackAllowed = WebUrl<HttpsOrLoopbackHttp>;

#[test]
fn plain_http_is_refused_where_only_https_is_allowed() {
    assert_eq!(
        "http://localhost:3000/cb".parse::<Https>(),
        Err(WebUrlError::Scheme)
    );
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
fn a_gateway_is_reached_over_plain_http_only_on_this_machine() {
    for local in [
        "http://localhost:8080",
        "http://k7q2glaze.lambda-url.us-east-1.localhost:4566/",
    ] {
        assert!(local.parse::<GatewayUrl>().is_ok(), "{local}");
    }
    for elsewhere in [
        "http://gateway.kilnworks.test",
        "http://notlocalhost",
        "http://localhost.kilnworks.test",
    ] {
        assert_eq!(elsewhere.parse::<GatewayUrl>(), Err(WebUrlError::Scheme));
    }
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
