use super::*;

fn container(settings: &[(&str, &str)]) -> Container {
    let environment = settings
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Container { environment }
}

const KILN: [(&str, &str); 2] = [
    ("GATEWAY_DOMAIN", "kilnworks.test"),
    ("GATEWAY_URL", "https://post.kilnworks.test"),
];

#[test]
fn drive_links_are_refused_where_the_files_are_in_a_folder() {
    let links: Change = "STORAGE_TRANSFER=links".parse().unwrap();
    assert!(matches!(
        container(&KILN).set(&links),
        Err(CliError::Resend(ResendError::NoLinks))
    ));

    let bucket = [KILN[0], KILN[1], ("S3_BUCKET", "tidepool")];
    let run = container(&bucket).set(&links).unwrap();
    assert_eq!(run.environment["STORAGE_TRANSFER"], "links");
}

#[test]
fn a_setting_given_no_value_leaves_the_others_and_the_image_as_they_are() {
    let running = [KILN[0], KILN[1], ("DRIVE_MAX_BYTES", "5120")];
    let run = container(&running)
        .set(&"DRIVE_MAX_BYTES=".parse().unwrap())
        .unwrap();
    assert_eq!(run.image, None);
    assert_eq!(run.environment.len(), 2);
    assert_eq!(run.environment["GATEWAY_DOMAIN"], "kilnworks.test");
}

#[test]
fn how_often_the_gateway_asks_for_mail_can_be_set() {
    let set = |text: &str| container(&KILN).set(&text.parse().unwrap());
    let run = set("RESEND_POLL_SECONDS=45").unwrap();
    assert_eq!(run.environment["RESEND_POLL_SECONDS"], "45");
    assert!(matches!(
        set("RESEND_POLL_SECONDS=often"),
        Err(CliError::Setting(_))
    ));
}

const TUNNEL: &str = "https://kiln.ngrok.test";

fn private() -> GatewayUrl {
    "http://gateway:8080".parse().unwrap()
}

#[test]
fn resend_is_not_sent_to_a_private_address() {
    let refused = heard_at(&private(), None, None);
    assert!(
        matches!(refused, Err(ResendError::Private(address)) if address == "http://gateway:8080")
    );
}

#[test]
fn a_webhook_is_heard_at_the_address_given_it_or_else_at_the_gateways() {
    let public = "https://post.kilnworks.test".parse().unwrap();
    assert_eq!(
        heard_at(&private(), Some(&TUNNEL.parse().unwrap()), None).unwrap(),
        Some("https://kiln.ngrok.test/resend/webhook".to_owned())
    );
    assert_eq!(
        heard_at(&public, None, None).unwrap(),
        Some("https://post.kilnworks.test/resend/webhook".to_owned())
    );
}

#[test]
fn an_update_keeps_the_webhooks_own_address() {
    let running = container(&[
        ("GATEWAY_URL", "http://gateway:8080"),
        ("RESEND_WEBHOOK_SECRET", "whsec_Z2xhemU="),
        ("RESEND_WEBHOOK_URL", TUNNEL),
    ]);
    let expected = Some("https://kiln.ngrok.test/resend/webhook".to_owned());
    assert_eq!(
        heard_at(&private(), None, Some(&running)).unwrap(),
        expected
    );
    assert_eq!(running.webhook(), expected);
}

#[test]
fn a_gateway_set_up_without_a_webhook_stays_without_one() {
    let running = container(&KILN);
    let public = "https://post.kilnworks.test".parse().unwrap();
    assert_eq!(heard_at(&public, None, Some(&running)).unwrap(), None);
    assert_eq!(running.webhook(), None);
}

#[test]
fn a_gateway_that_loses_its_webhook_loses_the_webhooks_settings() {
    let site = Site {
        resend: Resend::new("re_kiln"),
        api_key: "re_kiln".parse().unwrap(),
        base_url: String::new(),
    };
    let running = container(&[
        ("DRIVE_MAX_BYTES", "5120"),
        ("RESEND_WEBHOOK_SECRET", "whsec_Z2xhemU="),
        ("RESEND_WEBHOOK_URL", TUNNEL),
    ]);
    let domain = "kilnworks.test".parse().unwrap();
    let environment = site.environment(&domain, &private(), Some(&running), None, None);
    assert_eq!(
        environment,
        [
            ("DRIVE_MAX_BYTES", "5120"),
            ("GATEWAY_DOMAIN", "kilnworks.test"),
            ("GATEWAY_URL", "http://gateway:8080"),
            ("RESEND_API_KEY", "re_kiln"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .into()
    );
}
