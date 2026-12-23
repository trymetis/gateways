use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use strum::{EnumString, IntoStaticStr};

use crate::address::EmailAddress;
use crate::backend::BackendError;
use crate::checked::checked_string;
use crate::edit::Edit;
use crate::id::{AccountId, EventId};
use crate::name::ShortName;
use crate::page::{Cursor, Limit, Page};
use crate::search::{SearchQuery, SearchText, search_rules};
use crate::slug::Slug;

pub const MAX_RECURRENCE_LINE_BYTES: usize = 1024;
pub const PRIMARY_GROUP: &str = "primary";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalendarValueError {
    #[error("a time zone is an IANA name such as Europe/Lisbon")]
    TimeZone,
    #[error(
        "a recurrence line starts with RRULE:, EXDATE or RDATE and is at most {MAX_RECURRENCE_LINE_BYTES} bytes on one line"
    )]
    Recurrence,
    #[error("a date-time is an instant with an offset, or a local time")]
    DateTime,
    #[error("a local time needs a time zone")]
    LocalTimeNeedsZone,
}

fn check_time_zone(value: String) -> Result<String, CalendarValueError> {
    let zone = jiff::tz::db()
        .get(&value)
        .map_err(|_| CalendarValueError::TimeZone)?;
    Ok(zone.iana_name().map_or(value, str::to_owned))
}

checked_string!(TimeZoneName, CalendarValueError, check_time_zone);

fn check_recurrence_line(value: String) -> Result<String, CalendarValueError> {
    let known = ["RRULE:", "EXDATE", "RDATE"]
        .iter()
        .any(|prefix| value.starts_with(prefix));
    if !known || value.len() > MAX_RECURRENCE_LINE_BYTES || value.chars().any(char::is_control) {
        return Err(CalendarValueError::Recurrence);
    }
    Ok(value)
}

checked_string!(RecurrenceLine, CalendarValueError, check_recurrence_line);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTimeValue {
    Instant(Timestamp),
    Local(DateTime),
}

impl FromStr for DateTimeValue {
    type Err = CalendarValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse::<Timestamp>().map(Self::Instant).or_else(|_| {
            value
                .parse::<DateTime>()
                .map(Self::Local)
                .map_err(|_| CalendarValueError::DateTime)
        })
    }
}

impl fmt::Display for DateTimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Instant(instant) => write!(f, "{instant}"),
            Self::Local(local) => write!(f, "{local}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateTimeAt {
    value: DateTimeValue,
    zone: Option<TimeZoneName>,
}

impl DateTimeAt {
    pub fn new(
        value: DateTimeValue,
        zone: Option<TimeZoneName>,
    ) -> Result<Self, CalendarValueError> {
        if matches!(value, DateTimeValue::Local(_)) && zone.is_none() {
            return Err(CalendarValueError::LocalTimeNeedsZone);
        }
        Ok(Self { value, zone })
    }

    #[must_use]
    pub const fn value(&self) -> DateTimeValue {
        self.value
    }

    #[must_use]
    pub const fn zone(&self) -> Option<&TimeZoneName> {
        self.zone.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventTime {
    Date(Date),
    At(DateTimeAt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum EventStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum AttendeeResponse {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Accepted,
    Declined,
    Tentative,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitee {
    pub email: EmailAddress,
    pub name: Option<String>,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attendee {
    pub invitee: Invitee,
    pub response: AttendeeResponse,
    pub organizer: bool,
}

impl From<Invitee> for Attendee {
    fn from(invitee: Invitee) -> Self {
        Self {
            invitee,
            response: AttendeeResponse::NeedsAction,
            organizer: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConferencePhone {
    pub number: String,
    pub label: Option<String>,
    pub pin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conference {
    pub url: Option<String>,
    pub name: Option<String>,
    pub meeting_id: Option<String>,
    pub passcode: Option<String>,
    pub phones: Vec<ConferencePhone>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesRef {
    pub series: EventId,
    pub original_start: EventTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDetails {
    pub series: Option<SeriesRef>,
    pub group: Slug,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: EventTime,
    pub end: EventTime,
    pub status: EventStatus,
    pub recurrence: Vec<RecurrenceLine>,
    pub conference: Option<Conference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDraft {
    pub details: EventDetails,
    pub attendees: Vec<Attendee>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: EventId,
    pub details: EventDetails,
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventPatch {
    pub title: Option<String>,
    pub description: Edit<String>,
    pub location: Edit<String>,
    pub start: Option<EventTime>,
    pub end: Option<EventTime>,
    pub status: Option<EventStatus>,
    pub recurrence: Option<Vec<RecurrenceLine>>,
    pub attendees: Option<Vec<Invitee>>,
    pub conference: Edit<Conference>,
    pub group: Option<Slug>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a color is # and six hexadecimal digits")]
pub struct ColorError;

fn normalize_color(mut value: String) -> Result<String, ColorError> {
    let digits = value.strip_prefix('#').ok_or(ColorError)?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ColorError);
    }
    value.make_ascii_lowercase();
    Ok(value)
}

checked_string!(Color, ColorError, normalize_color);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventGroup {
    pub slug: Slug,
    pub name: ShortName,
    pub color: Option<Color>,
}

impl EventGroup {
    #[must_use]
    pub fn is_primary(slug: &Slug) -> bool {
        slug.as_str() == PRIMARY_GROUP
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarTerm {
    Title(SearchText),
    Description(SearchText),
    Location(SearchText),
    Attendee(SearchText),
    Organizer(SearchText),
    Status(EventStatus),
    After(Date),
    Before(Date),
}

search_rules! {
    CalendarTerm;
    defaults: Title, Description, Location;
    "title" => text Title,
    "description" => text Description,
    "location" => text Location,
    "attendee" => text Attendee,
    "organizer" => text Organizer,
    "status" => checked Status,
    "after" => date After,
    "before" => date Before,
}

#[derive(Debug, thiserror::Error)]
pub enum CalendarError {
    #[error("no event has that id")]
    NotFound,
    #[error("no group has that slug")]
    GroupNotFound,
    #[error("a group with that slug exists")]
    GroupTaken,
    #[error("the primary group cannot be deleted")]
    PrimaryGroup,
    #[error("the account is not invited to that event")]
    NotInvited,
    #[error(transparent)]
    Backend(#[from] BackendError),
}

#[async_trait]
pub trait Calendar: Send + Sync {
    async fn list(
        &self,
        account: &AccountId,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError>;
    async fn get(&self, account: &AccountId, id: &EventId) -> Result<Event, CalendarError>;
    async fn override_of(
        &self,
        account: &AccountId,
        series: &EventId,
        original_start: &EventTime,
    ) -> Result<Option<Event>, CalendarError>;
    async fn overrides(
        &self,
        account: &AccountId,
        series: &[EventId],
    ) -> Result<Vec<SeriesRef>, CalendarError>;
    async fn create(&self, account: &AccountId, draft: EventDraft) -> Result<Event, CalendarError>;
    async fn update(
        &self,
        account: &AccountId,
        id: &EventId,
        patch: EventPatch,
    ) -> Result<Event, CalendarError>;
    async fn delete(&self, account: &AccountId, id: &EventId) -> Result<(), CalendarError>;
    async fn respond(
        &self,
        account: &AccountId,
        id: &EventId,
        attendee: &EmailAddress,
        reply: Reply,
    ) -> Result<(), CalendarError>;
    async fn search(
        &self,
        account: &AccountId,
        query: SearchQuery<CalendarTerm>,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError>;
    async fn groups(&self, account: &AccountId) -> Result<Vec<EventGroup>, CalendarError>;
    async fn create_group(
        &self,
        account: &AccountId,
        group: EventGroup,
    ) -> Result<(), CalendarError>;
    async fn update_group(
        &self,
        account: &AccountId,
        slug: &Slug,
        name: Option<ShortName>,
        color: Edit<Color>,
    ) -> Result<EventGroup, CalendarError>;
    async fn delete_group(
        &self,
        account: &AccountId,
        slug: &Slug,
    ) -> Result<Vec<EventId>, CalendarError>;
    async fn purge(&self, account: &AccountId) -> Result<(), CalendarError>;
}

#[cfg(test)]
mod tests;
