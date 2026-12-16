use jiff::civil::date;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glaze {
    Ochre,
    Celadon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Probe {
    Word(SearchText),
    Note(SearchText),
    Glaze(Glaze),
    Day(Date),
    Kiln(u8),
}

search_rules! {
    Probe;
    defaults: Word, Note;
    "word" => text Word,
    "note" => text Note,
    "glaze" => words {
        "ochre" => Glaze(Glaze::Ochre),
        "celadon" => Glaze(Glaze::Celadon),
    },
    "day" => date Day,
    "kiln" => checked Kiln,
}

fn text(value: &str) -> SearchText {
    value.parse().unwrap()
}

fn note(value: &str) -> Query<Probe> {
    Query::Term(Probe::Note(text(value)))
}

fn bare(value: &str) -> Query<Probe> {
    Query::Or(vec![
        Query::Term(Probe::Word(text(value))),
        Query::Term(Probe::Note(text(value))),
    ])
}

fn zone() -> TimeZoneName {
    "Asia/Kolkata".parse().unwrap()
}

fn parsed(query: &str) -> Result<Query<Probe>, SearchError> {
    parse_search::<Probe>(query, zone()).map(SearchQuery::into_query)
}

fn term(value: u8) -> Query<u8> {
    Query::Term(value)
}

fn terms(count: usize) -> Query<u8> {
    Query::Or((0..count).map(|_| term(7)).collect())
}

fn nested(groups: usize) -> Query<u8> {
    (0..groups).fold(term(7), |inner, _| Query::Not(Box::new(inner)))
}

#[test]
fn a_bare_word_searches_every_default_tag() {
    assert_eq!(parsed("kiln"), Ok(bare("kiln")));
}

#[test]
fn a_tagged_word_is_read_through_its_rule() {
    assert_eq!(parsed("note:glaze"), Ok(note("glaze")));
}

#[test]
fn a_quoted_value_keeps_spaces_and_escapes() {
    assert_eq!(
        parsed(r#"note:"two \"fired\" \\ pots""#),
        Ok(note(r#"two "fired" \ pots"#))
    );
}

#[test]
fn a_bare_quoted_string_is_one_value_on_the_default_tags() {
    assert_eq!(parsed(r#""kiln plan""#), Ok(bare("kiln plan")));
}

#[test]
fn terms_next_to_each_other_are_joined_with_and() {
    assert_eq!(
        parsed("note:glaze kiln"),
        Ok(Query::And(vec![note("glaze"), bare("kiln")]))
    );
}

#[test]
fn and_binds_tighter_than_or() {
    assert_eq!(
        parsed("note:a OR note:b AND note:c"),
        Ok(Query::Or(vec![
            note("a"),
            Query::And(vec![note("b"), note("c")]),
        ]))
    );
}

#[test]
fn parentheses_group_terms() {
    assert_eq!(
        parsed("(note:a OR note:b) note:c"),
        Ok(Query::And(vec![
            Query::Or(vec![note("a"), note("b")]),
            note("c"),
        ]))
    );
}

#[test]
fn not_applies_to_the_term_after_it() {
    assert_eq!(
        parsed("NOT note:a note:b"),
        Ok(Query::And(
            vec![Query::Not(Box::new(note("a"))), note("b"),]
        ))
    );
}

#[test]
fn lowercase_keywords_are_words() {
    assert_eq!(
        parsed("note:a or note:b"),
        Ok(Query::And(vec![note("a"), bare("or"), note("b")]))
    );
}

#[test]
fn a_word_that_starts_with_a_keyword_is_a_word() {
    assert_eq!(parsed("NOTES"), Ok(bare("NOTES")));
}

#[test]
fn a_fixed_word_is_read_into_its_term() {
    assert_eq!(
        parsed("glaze:celadon"),
        Ok(Query::Term(Probe::Glaze(Glaze::Celadon)))
    );
}

#[test]
fn a_word_outside_the_fixed_set_is_refused() {
    assert_eq!(
        parsed("glaze:crimson"),
        Err(SearchError::Value("glaze".to_owned()))
    );
}

#[test]
fn a_date_value_is_read_as_a_date() {
    assert_eq!(
        parsed("day:2026-03-01"),
        Ok(Query::Term(Probe::Day(date(2026, 3, 1))))
    );
}

#[test]
fn a_date_value_that_is_not_a_date_is_refused() {
    assert_eq!(
        parsed("day:soon"),
        Err(SearchError::Value("day".to_owned()))
    );
}

#[test]
fn a_checked_value_that_fails_its_check_is_refused() {
    assert_eq!(
        parsed("kiln:north"),
        Err(SearchError::Value("kiln".to_owned()))
    );
}

#[test]
fn an_unknown_tag_is_refused() {
    assert_eq!(
        parsed("colour:red"),
        Err(SearchError::UnknownTag("colour".to_owned()))
    );
}

#[test]
fn an_unclosed_parenthesis_is_refused() {
    assert_eq!(parsed("(note:a OR note:b"), Err(SearchError::Syntax));
}

#[test]
fn an_unclosed_quote_is_refused() {
    assert_eq!(parsed(r#"note:"kiln"#), Err(SearchError::Syntax));
}

#[test]
fn an_operator_with_nothing_after_it_is_refused() {
    assert_eq!(parsed("note:a OR"), Err(SearchError::Syntax));
}

#[test]
fn an_empty_query_is_refused() {
    assert_eq!(parsed("   "), Err(SearchError::Syntax));
}

#[test]
fn a_date_starts_at_midnight_in_the_query_zone() {
    let query = parse_search::<Probe>("kiln", zone()).unwrap();
    assert_eq!(
        query.start_of(date(2026, 3, 1)),
        Ok("2026-02-28T18:30:00Z".parse().unwrap())
    );
}

#[test]
fn a_date_ends_where_the_next_day_starts_in_the_query_zone() {
    let query = parse_search::<Probe>("kiln", zone()).unwrap();
    assert_eq!(
        query.end_of(date(2026, 3, 1)),
        Ok("2026-03-01T18:30:00Z".parse().unwrap())
    );
}

#[test]
fn a_query_at_the_depth_limit_is_accepted() {
    assert!(SearchQuery::new(nested(MAX_DEPTH), zone()).is_ok());
}

#[test]
fn a_query_past_the_depth_limit_is_refused() {
    assert_eq!(
        SearchQuery::new(nested(MAX_DEPTH + 1), zone()),
        Err(SearchError::TooDeep)
    );
}

#[test]
fn a_query_at_the_term_limit_is_accepted() {
    assert!(SearchQuery::new(terms(MAX_TERMS), zone()).is_ok());
}

#[test]
fn a_query_past_the_term_limit_is_refused() {
    assert_eq!(
        SearchQuery::new(terms(MAX_TERMS + 1), zone()),
        Err(SearchError::TooManyTerms)
    );
}

#[test]
fn an_empty_group_is_refused() {
    assert_eq!(
        SearchQuery::new(Query::<u8>::And(vec![]), zone()),
        Err(SearchError::EmptyGroup)
    );
}

#[test]
fn a_blank_value_is_refused() {
    assert_eq!("   ".parse::<SearchText>(), Err(SearchError::ValueBlank));
}

#[test]
fn a_value_over_the_limit_in_characters_is_refused() {
    assert_eq!(
        "é".repeat(MAX_VALUE_CHARS + 1).parse::<SearchText>(),
        Err(SearchError::ValueTooLong)
    );
}

#[test]
fn a_value_with_a_tab_is_refused() {
    assert_eq!(
        "kiln\tplan".parse::<SearchText>(),
        Err(SearchError::ValueControl)
    );
}
