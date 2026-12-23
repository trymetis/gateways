use super::*;

#[test]
fn a_slug_is_lowercase_words_joined_by_single_hyphens() {
    let long = "k".repeat(201);
    let refused = [
        "",
        "Family",
        "kiln crew",
        "-kiln",
        "kiln-",
        "kiln--crew",
        "café",
        &long,
    ]
    .map(str::parse::<Slug>);
    let kept = ["family", "q3-2026", &long[1..]].map(|slug| slug.parse::<Slug>().is_ok());
    assert_eq!((refused, kept), ([const { Err(SlugError) }; 8], [true; 3]));
}
