use std::collections::HashMap;

use metis_gateway_contract::drive::CompletedPart;

use super::{StoredUpload, complete};

fn upload(part_count: u32, parts_id: Option<&str>) -> StoredUpload {
    StoredUpload {
        id: "upload-7".to_owned().try_into().unwrap(),
        parent: Some("folder-3".to_owned().try_into().unwrap()),
        name: "kiln-plan.pdf".to_owned().try_into().unwrap(),
        size: 4096,
        media_type: "application/pdf".to_owned().try_into().unwrap(),
        blob_key: "accounts/odile/files/plan".to_owned(),
        part_size: 2048,
        part_count,
        parts_id: parts_id.map(str::to_owned),
        created_at: "2026-03-04T05:06:07Z".parse().unwrap(),
    }
}

fn part(number: u32, etag: &str) -> CompletedPart {
    CompletedPart {
        number,
        etag: etag.to_owned(),
    }
}

#[test]
fn a_single_upload_completes_without_parts() {
    assert!(complete(&upload(1, None), &[], &HashMap::new()));
}

#[test]
fn a_single_upload_is_refused_when_parts_are_named() {
    assert!(!complete(
        &upload(1, None),
        &[part(1, "tag-a")],
        &HashMap::new()
    ));
}

#[test]
fn an_upload_in_parts_needs_every_part() {
    let upload = upload(2, Some("multipart-9"));
    let both = [part(2, "tag-b"), part(1, "tag-a")];
    assert_eq!(
        [
            complete(&upload, &both, &HashMap::new()),
            complete(&upload, &both[..1], &HashMap::new()),
            complete(&upload, &[], &HashMap::new()),
        ],
        [true, false, false]
    );
}

#[test]
fn a_relayed_part_needs_the_tag_the_gateway_recorded() {
    let recorded = HashMap::from([(1, "tag-a".to_owned())]);
    let upload = upload(1, Some("multipart-9"));
    assert_eq!(
        [
            complete(&upload, &[part(1, "tag-a")], &recorded),
            complete(&upload, &[part(1, "tag-z")], &recorded),
        ],
        [true, false]
    );
}
