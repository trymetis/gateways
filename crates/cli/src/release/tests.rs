use super::*;

fn listed(tag: &str, draft: bool, prerelease: bool) -> Listed {
    Listed {
        tag_name: tag.to_owned(),
        draft,
        prerelease,
        assets: Vec::new(),
    }
}

#[test]
fn the_newest_release_is_the_highest_version_of_that_gateway() {
    let releases = vec![
        listed("gateway-cloudflare-v0.9.4", false, false),
        listed("gateway-ses-v3.0.0", false, false),
        listed("gateway-cloudflare-v0.10.1", false, false),
        listed("gateway-cloudflare-v0.11.0", true, false),
        listed("gateway-cloudflare-v0.12.0-rc.1", false, true),
        listed("spec-v2.0.0", false, false),
    ];
    let newest = newest(releases, "cloudflare").unwrap();
    assert_eq!(newest.version, Version::new(0, 10, 1));
}

#[test]
fn a_gateway_without_a_release_has_no_newest() {
    let releases = vec![listed("gateway-ses-v3.0.0", false, false)];
    assert_eq!(newest(releases, "cloudflare"), None);
}

#[test]
fn only_a_higher_version_than_the_one_running_is_newer() {
    let newer = |running: &str| {
        let releases = vec![listed("gateway-ses-v0.10.1", false, false)];
        newest(releases, "ses").unwrap().newer_than(running)
    };
    assert_eq!(
        ["0.9.4", "0.10.1", "0.11.0", "a-build"].map(newer),
        [Some(Version::new(0, 10, 1)), None, None, None]
    );
}
