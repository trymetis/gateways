use super::{ProvisionError, url_id};

#[test]
fn the_url_id_is_the_first_label_of_a_function_url() {
    assert_eq!(
        url_id("http://k7q2glaze.lambda-url.us-east-1.localhost:4566/").unwrap(),
        "k7q2glaze"
    );
}

#[test]
fn a_function_url_without_the_lambda_url_label_is_refused() {
    assert!(matches!(
        url_id("http://localhost:4566/kiln"),
        Err(ProvisionError::Url(_))
    ));
}
