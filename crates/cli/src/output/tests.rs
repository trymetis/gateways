use super::*;

fn accounts() -> [Value; 2] {
    [
        json!({ "name": "ana.rivas", "displayName": "Ana Rivas", "deleted": false }),
        json!({ "name": "bo", "displayName": null, "deleted": true }),
    ]
}

#[test]
fn a_table_lines_up_its_columns_under_readable_headings() {
    assert_eq!(
        table(&accounts(), ["name", "displayName", "deleted"]),
        "NAME       DISPLAY NAME  DELETED\n\
         ana.rivas  Ana Rivas     no\n\
         bo         -             yes"
    );
}

#[test]
fn an_empty_table_says_so() {
    assert_eq!(table(&Vec::<Value>::new(), ["name"]), "There are none.");
}

#[test]
fn a_record_shows_each_field_on_its_own_line() {
    let gateway =
        json!({ "domain": "kilnworks.test", "redirectUri": null, "resources": ["mail", "drive"] });
    assert_eq!(
        record(&gateway, ["domain", "redirectUri", "resources"]),
        "Domain        kilnworks.test\n\
         Redirect uri  -\n\
         Resources     mail, drive"
    );
}

#[test]
fn a_result_is_named_beside_the_version() {
    let read: Value =
        serde_json::from_str(&envelope(&json!({ "usage": { "mail": 5120 } }))).unwrap();
    assert_eq!(read, json!({ "version": 1, "usage": { "mail": 5120 } }));
}

fn run(image: Option<&str>, volume: Option<&'static str>) -> Run {
    Run {
        image: image.map(str::to_owned),
        port: 9000,
        volume,
        environment: std::collections::BTreeMap::new(),
    }
}

#[test]
fn a_first_start_is_one_line() {
    assert_eq!(
        start_line(&run(Some("ghcr.io/kiln/gateway:v9"), None)),
        "docker run -d --name metis-gateway --env-file gateway.env -p 9000:9000 ghcr.io/kiln/gateway:v9"
    );
}

#[test]
fn a_changed_gateway_takes_the_place_of_the_running_one_with_its_image_and_data() {
    assert_eq!(
        restart_lines(&run(None, Some("/data"))),
        "image=$(docker inspect --format '{{.Config.Image}}' metis-gateway)\n\
         docker stop metis-gateway && docker rm metis-gateway\n\
         docker run -d --name metis-gateway --env-file gateway.env -p 9000:9000 \
         -v metis-gateway:/data \"$image\""
    );
}

#[test]
fn an_updated_gateway_takes_the_place_of_the_running_one_with_its_new_image() {
    assert_eq!(
        restart_lines(&run(Some("ghcr.io/kiln/gateway:v9"), None)),
        "docker stop metis-gateway && docker rm metis-gateway\n\
         docker run -d --name metis-gateway --env-file gateway.env -p 9000:9000 ghcr.io/kiln/gateway:v9"
    );
}
