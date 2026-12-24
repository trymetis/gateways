use super::*;

#[derive(Debug, Deserialize)]
struct Patch {
    #[serde(default)]
    name: Edit<String>,
}

#[test]
fn an_absent_field_is_kept_a_null_is_cleared_and_a_value_is_set() {
    let read = |json: &str| serde_json::from_str::<Patch>(json).unwrap().name;
    assert_eq!(
        [
            read("{}"),
            read(r#"{"name":null}"#),
            read(r#"{"name":"Kiln"}"#)
        ],
        [Edit::Keep, Edit::Clear, Edit::Set("Kiln".to_owned())]
    );
}
