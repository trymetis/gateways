use jiff::Timestamp;
use jiff::civil::Date;
use winnow::ascii::multispace0;
use winnow::combinator::{alt, delimited, eof, opt, peek, preceded, repeat, separated, terminated};
use winnow::prelude::*;
use winnow::token::{none_of, one_of, take_while};

use crate::calendar::TimeZoneName;
use crate::checked::checked_string;

pub const MAX_DEPTH: usize = 8;
pub const MAX_TERMS: usize = 64;
pub const MAX_VALUE_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    #[error("a search value cannot be blank")]
    ValueBlank,
    #[error("a search value is at most {MAX_VALUE_CHARS} characters")]
    ValueTooLong,
    #[error("a search value cannot contain control characters")]
    ValueControl,
    #[error("an AND or OR group needs at least one term")]
    EmptyGroup,
    #[error("a search nests at most {MAX_DEPTH} groups deep")]
    TooDeep,
    #[error("a search holds at most {MAX_TERMS} terms")]
    TooManyTerms,
    #[error("the search cannot be read")]
    Syntax,
    #[error("{0} is not a search tag")]
    UnknownTag(String),
    #[error("the value given to {0} is not one it takes")]
    Value(String),
    #[error("the date is outside the range of dates the gateway handles")]
    DateRange,
}

fn check_search_text(value: String) -> Result<String, SearchError> {
    let mut chars = 0_usize;
    let mut blank = true;
    for c in value.chars() {
        if c.is_control() {
            return Err(SearchError::ValueControl);
        }
        blank &= c.is_whitespace();
        chars += 1;
    }
    if blank {
        return Err(SearchError::ValueBlank);
    }
    if chars > MAX_VALUE_CHARS {
        return Err(SearchError::ValueTooLong);
    }
    Ok(value)
}

checked_string!(SearchText, SearchError, check_search_text);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query<T> {
    And(Vec<Self>),
    Or(Vec<Self>),
    Not(Box<Self>),
    Term(T),
}

#[derive(Debug)]
pub enum TagValue<T: 'static> {
    Text(fn(SearchText) -> T),
    Date(fn(Date) -> T),
    Words(&'static [(&'static str, T)]),
    Checked(fn(&str) -> Option<T>),
}

#[derive(Debug)]
pub struct Tag<T: 'static> {
    pub name: &'static str,
    pub value: TagValue<T>,
}

pub trait SearchRules: Clone + Sized + 'static {
    const TAGS: &'static [Tag<Self>];
    const DEFAULTS: &'static [fn(SearchText) -> Self];
}

macro_rules! search_rules {
    (@value $term:ident text $variant:ident) => {
        $crate::search::TagValue::Text($term::$variant)
    };
    (@value $term:ident date $variant:ident) => {
        $crate::search::TagValue::Date($term::$variant)
    };
    (@value $term:ident checked $variant:ident) => {
        $crate::search::TagValue::Checked(|value| value.parse().ok().map($term::$variant))
    };
    (@value $term:ident words {
        $($word:literal => $variant:ident $(($($argument:tt)*))?),+ $(,)?
    }) => {
        $crate::search::TagValue::Words(&[$(($word, $term::$variant $(($($argument)*))?)),+])
    };
    (
        $term:ident;
        defaults: $($default:ident),+;
        $($name:literal => $kind:ident $body:tt),+ $(,)?
    ) => {
        impl $crate::search::SearchRules for $term {
            const TAGS: &'static [$crate::search::Tag<Self>] = &[$(
                $crate::search::Tag {
                    name: $name,
                    value: $crate::search::search_rules!(@value $term $kind $body),
                }
            ),+];
            const DEFAULTS: &'static [fn($crate::search::SearchText) -> Self] =
                &[$($term::$default),+];
        }
    };
}

pub(crate) use search_rules;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery<T> {
    query: Query<T>,
    zone: TimeZoneName,
}

impl<T> SearchQuery<T> {
    pub fn new(query: Query<T>, zone: TimeZoneName) -> Result<Self, SearchError> {
        let mut terms = 0;
        let mut pending = vec![(&query, 0)];
        while let Some((node, depth)) = pending.pop() {
            match node {
                Query::And(children) | Query::Or(children) => {
                    if children.is_empty() {
                        return Err(SearchError::EmptyGroup);
                    }
                    if depth + 1 > MAX_DEPTH {
                        return Err(SearchError::TooDeep);
                    }
                    pending.extend(children.iter().map(|child| (child, depth + 1)));
                }
                Query::Not(child) => {
                    if depth + 1 > MAX_DEPTH {
                        return Err(SearchError::TooDeep);
                    }
                    pending.push((child, depth + 1));
                }
                Query::Term(_) => {
                    terms += 1;
                    if terms > MAX_TERMS {
                        return Err(SearchError::TooManyTerms);
                    }
                }
            }
        }
        Ok(Self { query, zone })
    }

    #[must_use]
    pub const fn query(&self) -> &Query<T> {
        &self.query
    }

    #[must_use]
    pub fn into_query(self) -> Query<T> {
        self.query
    }

    #[must_use]
    pub const fn zone(&self) -> &TimeZoneName {
        &self.zone
    }

    pub fn start_of(&self, date: Date) -> Result<Timestamp, SearchError> {
        let zone = self.zone.zone().map_err(|_| SearchError::DateRange)?;
        date.to_zoned_datetime(zone)
            .map(|start| start.timestamp())
            .map_err(|_| SearchError::DateRange)
    }

    pub fn end_of(&self, date: Date) -> Result<Timestamp, SearchError> {
        self.start_of(date.tomorrow().map_err(|_| SearchError::DateRange)?)
    }
}

struct Written {
    tag: Option<String>,
    value: String,
}

const KEYWORDS: [&str; 3] = ["AND", "OR", "NOT"];

const fn is_word_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '(' | ')' | '"')
}

fn keyword<'i>(word: &'static str) -> impl FnMut(&mut &'i str) -> ModalResult<&'i str> {
    move |input: &mut &'i str| {
        terminated(
            word,
            peek(alt((
                one_of(|c: char| c.is_whitespace() || c == '(').void(),
                eof.void(),
            ))),
        )
        .parse_next(input)
    }
}

fn quoted(input: &mut &str) -> ModalResult<String> {
    delimited(
        '"',
        repeat(
            0..,
            alt((preceded('\\', one_of(['"', '\\'])), none_of(['"', '\\']))),
        ),
        '"',
    )
    .parse_next(input)
}

fn word<'i>(input: &mut &'i str) -> ModalResult<&'i str> {
    take_while(1.., is_word_char)
        .verify(|word: &str| !KEYWORDS.contains(&word))
        .parse_next(input)
}

fn written(input: &mut &str) -> ModalResult<Query<Written>> {
    alt((
        quoted.map(|value| Written { tag: None, value }),
        (
            take_while(1.., |c: char| is_word_char(c) && c != ':'),
            ':',
            alt((quoted, take_while(1.., is_word_char).map(str::to_owned))),
        )
            .map(|(tag, _, value): (&str, char, String)| Written {
                tag: Some(tag.to_owned()),
                value,
            }),
        word.map(|value| Written {
            tag: None,
            value: value.to_owned(),
        }),
    ))
    .map(Query::Term)
    .parse_next(input)
}

fn unary(input: &mut &str) -> ModalResult<Query<Written>> {
    alt((
        preceded((keyword("NOT"), multispace0), unary).map(|inner| Query::Not(Box::new(inner))),
        delimited(('(', multispace0), any_of, (multispace0, ')')),
        written,
    ))
    .parse_next(input)
}

fn joined<T>(mut parts: Vec<Query<T>>, join: fn(Vec<Query<T>>) -> Query<T>) -> Query<T> {
    if parts.len() == 1
        && let Some(only) = parts.pop()
    {
        return only;
    }
    join(parts)
}

fn all_of(input: &mut &str) -> ModalResult<Query<Written>> {
    let first = unary.parse_next(input)?;
    let rest: Vec<Query<Written>> = repeat(
        0..,
        preceded((multispace0, opt((keyword("AND"), multispace0))), unary),
    )
    .parse_next(input)?;
    let mut parts = vec![first];
    parts.extend(rest);
    Ok(joined(parts, Query::And))
}

fn any_of(input: &mut &str) -> ModalResult<Query<Written>> {
    separated(1.., all_of, (multispace0, keyword("OR"), multispace0))
        .map(|parts| joined(parts, Query::Or))
        .parse_next(input)
}

fn resolve<T: SearchRules>(query: Query<Written>) -> Result<Query<T>, SearchError> {
    let resolve_all = |parts: Vec<Query<Written>>| {
        parts
            .into_iter()
            .map(resolve::<T>)
            .collect::<Result<Vec<_>, _>>()
    };
    match query {
        Query::And(parts) => resolve_all(parts).map(Query::And),
        Query::Or(parts) => resolve_all(parts).map(Query::Or),
        Query::Not(inner) => resolve(*inner).map(|inner| Query::Not(Box::new(inner))),
        Query::Term(Written { tag: None, value }) => {
            let text = SearchText::try_from(value)?;
            let defaults = T::DEFAULTS
                .iter()
                .map(|make| Query::Term(make(text.clone())))
                .collect();
            Ok(joined(defaults, Query::Or))
        }
        Query::Term(Written {
            tag: Some(tag),
            value,
        }) => {
            let rule = T::TAGS
                .iter()
                .find(|rule| rule.name.eq_ignore_ascii_case(&tag))
                .ok_or_else(|| SearchError::UnknownTag(tag.clone()))?;
            let refused = || SearchError::Value(tag.clone());
            let term = match &rule.value {
                TagValue::Text(make) => make(SearchText::try_from(value)?),
                TagValue::Date(make) => make(value.parse().map_err(|_| refused())?),
                TagValue::Words(words) => words
                    .iter()
                    .find(|(word, _)| word.eq_ignore_ascii_case(&value))
                    .map(|(_, term)| term.clone())
                    .ok_or_else(refused)?,
                TagValue::Checked(make) => make(&value).ok_or_else(refused)?,
            };
            Ok(Query::Term(term))
        }
    }
}

pub fn parse_search<T: SearchRules>(
    query: &str,
    zone: TimeZoneName,
) -> Result<SearchQuery<T>, SearchError> {
    let written = delimited(multispace0, any_of, multispace0)
        .parse(query)
        .map_err(|_| SearchError::Syntax)?;
    SearchQuery::new(resolve(written)?, zone)
}

#[cfg(test)]
mod tests;
