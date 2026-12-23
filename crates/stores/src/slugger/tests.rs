use super::*;

#[test]
fn a_name_in_any_script_becomes_a_slug_and_a_name_without_words_does_not() {
    let slugs = [
        "Family",
        "FAMILY",
        "Café & Co.",
        "家族",
        "Семья",
        "Q3 2026",
        "!!!",
    ]
    .map(|name| {
        let slug = AsciiSlugger.slug(&name.parse().unwrap());
        slug.map(String::from)
    });
    assert_eq!(
        slugs,
        [
            Ok("family"),
            Ok("family"),
            Ok("cafe-co"),
            Ok("jia-zu"),
            Ok("sem-ia"),
            Ok("q3-2026"),
            Err(SlugError),
        ]
        .map(|slug| slug.map(str::to_owned))
    );
}

#[test]
fn a_slug_over_the_limit_is_cut_and_ends_in_no_hyphen() {
    let name = "家".repeat(100).parse().unwrap();
    let slug = AsciiSlugger.slug(&name).unwrap().to_string();
    assert_eq!(slug, ["jia"; 50].join("-"));
}
