use super::*;

#[test]
fn an_empty_etag_is_refused() {
    assert_eq!("".parse::<ETag>(), Err(ETagError));
}

#[test]
fn an_etag_with_a_space_is_refused() {
    assert_eq!("\"v 2\"".parse::<ETag>(), Err(ETagError));
}

#[test]
fn a_birthday_is_written_as_it_was_given_with_or_without_its_year() {
    for given in ["1987-03-04", "--05-14", "--02-29"] {
        let card: ContactCard =
            serde_json::from_value(serde_json::json!({ "birthday": given })).unwrap();
        assert_eq!(serde_json::json!(card)["birthday"], given);
    }
}

#[test]
fn a_birthday_that_is_no_day_is_refused() {
    for given in [
        "",
        "--",
        "--02-30",
        "--13-01",
        "--5-14",
        "--0514",
        "05-14",
        "1987",
        "1987-02-29",
        "19870304",
        "1987-03-04T05:06:07",
    ] {
        assert_eq!(given.parse::<Birthday>(), Err(BirthdayError), "{given}");
    }
}
