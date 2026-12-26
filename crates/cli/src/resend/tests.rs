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
    let links: Change = "DRIVE_TRANSFER=links".parse().unwrap();
    assert!(matches!(
        container(&KILN).set(&links),
        Err(CliError::Resend(ResendError::NoLinks))
    ));

    let bucket = [KILN[0], KILN[1], ("S3_BUCKET", "tidepool")];
    let run = container(&bucket).set(&links).unwrap();
    assert_eq!(run.environment["DRIVE_TRANSFER"], "links");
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
