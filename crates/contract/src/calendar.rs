use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use async_trait::async_trait;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::{TimeZone, TimeZoneDatabase};
use metis_gateway_macros::DebugCustom;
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
pub const MAX_UID_BYTES: usize = 1024;
pub const MAX_LINK_SECRET_BYTES: usize = 128;

static ZONES: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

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
    #[error("an event's shared id is 1 to {MAX_UID_BYTES} bytes on one line")]
    Uid,
}

fn check_uid(value: String) -> Result<String, CalendarValueError> {
    if value.is_empty() || value.len() > MAX_UID_BYTES || value.chars().any(char::is_control) {
        return Err(CalendarValueError::Uid);
    }
    Ok(value)
}

checked_string!(EventUid, CalendarValueError, check_uid);

fn check_time_zone(value: String) -> Result<String, CalendarValueError> {
    let zone = ZONES
        .get(&value)
        .map_err(|_| CalendarValueError::TimeZone)?;
    Ok(zone.iana_name().map_or(value, str::to_owned))
}

checked_string!(TimeZoneName, CalendarValueError, check_time_zone);

impl TimeZoneName {
    pub fn zone(&self) -> Result<TimeZone, CalendarValueError> {
        ZONES
            .get(self.as_str())
            .map_err(|_| CalendarValueError::TimeZone)
    }
}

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

impl From<Reply> for AttendeeResponse {
    fn from(reply: Reply) -> Self {
        match reply {
            Reply::Accepted => Self::Accepted,
            Reply::Declined => Self::Declined,
            Reply::Tentative => Self::Tentative,
        }
    }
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
    pub response_at: Option<Timestamp>,
    pub organizer: bool,
}

impl From<Invitee> for Attendee {
    fn from(invitee: Invitee) -> Self {
        Self {
            invitee,
            response: AttendeeResponse::NeedsAction,
            response_at: None,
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
pub struct Scheduling {
    pub uid: EventUid,
    pub sequence: u32,
    pub stamped_at: Option<Timestamp>,
    pub occurrence: Option<EventTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDraft {
    pub details: EventDetails,
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
    pub scheduling: Scheduling,
}

fn edited<T>(slot: &mut Option<T>, edit: Edit<T>) {
    match edit {
        Edit::Keep => {}
        Edit::Clear => *slot = None,
        Edit::Set(value) => *slot = Some(value),
    }
}

impl EventDraft {
    pub fn apply(&mut self, patch: EventPatch) {
        let details = &mut self.details;
        if let Some(title) = patch.title {
            details.title = title;
        }
        edited(&mut details.description, patch.description);
        edited(&mut details.location, patch.location);
        edited(&mut details.conference, patch.conference);
        if let Some(group) = patch.group {
            details.group = group;
        }
        if let Some(start) = patch.start {
            details.start = start;
        }
        if let Some(end) = patch.end {
            details.end = end;
        }
        if let Some(status) = patch.status {
            details.status = status;
        }
        if let Some(recurrence) = patch.recurrence {
            details.recurrence = recurrence;
        }
        if let Some(invitees) = patch.attendees {
            self.attendees = invitees
                .into_iter()
                .map(|invitee| {
                    let known = self
                        .attendees
                        .iter()
                        .find(|known| known.invitee.email.is_same_mailbox(&invitee.email));
                    Attendee {
                        response: known
                            .map_or(AttendeeResponse::NeedsAction, |known| known.response),
                        response_at: known.and_then(|known| known.response_at),
                        ..Attendee::from(invitee)
                    }
                })
                .collect();
        }
        if patch.revised {
            self.scheduling.sequence = self.scheduling.sequence.saturating_add(1);
        }
        if let Some(at) = patch.reset_at {
            let organizer = self.organizer.as_ref().map(|person| &person.invitee.email);
            for guest in &mut self.attendees {
                if organizer.is_none_or(|email| !email.is_same_mailbox(&guest.invitee.email)) {
                    guest.response = AttendeeResponse::NeedsAction;
                    guest.response_at = Some(at);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: EventId,
    pub details: EventDetails,
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
    pub scheduling: Scheduling,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Event {
    #[must_use]
    pub fn new(
        id: EventId,
        draft: EventDraft,
        created_at: Timestamp,
        updated_at: Timestamp,
    ) -> Self {
        Self {
            id,
            details: draft.details,
            organizer: draft.organizer,
            attendees: draft.attendees,
            scheduling: draft.scheduling,
            created_at,
            updated_at,
        }
    }

    #[must_use]
    pub fn draft(&self) -> EventDraft {
        EventDraft {
            details: self.details.clone(),
            organizer: self.organizer.clone(),
            attendees: self.attendees.clone(),
            scheduling: self.scheduling.clone(),
        }
    }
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
    pub revised: bool,
    pub reset_at: Option<Timestamp>,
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

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "a calendar link's secret is letters, digits, hyphens and underscores, at most {MAX_LINK_SECRET_BYTES}"
)]
pub struct LinkSecretError;

#[derive(Clone, PartialEq, Eq, DebugCustom)]
pub struct LinkSecret(#[debug(redact)] String);

impl LinkSecret {
    #[must_use]
    pub const fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for LinkSecret {
    type Error = LinkSecretError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let plain = value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if value.is_empty() || value.len() > MAX_LINK_SECRET_BYTES || !plain {
            return Err(LinkSecretError);
        }
        Ok(Self(value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarLink {
    pub group: Option<Slug>,
    pub secret: LinkSecret,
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
    #[error("the calendar or group already has a link")]
    LinkExists,
    #[error("the calendar or group has no link")]
    NoLink,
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
    async fn every(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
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
    async fn with_uid(
        &self,
        account: &AccountId,
        uid: &EventUid,
    ) -> Result<Vec<Event>, CalendarError>;
    async fn create(&self, account: &AccountId, draft: EventDraft) -> Result<Event, CalendarError>;
    async fn replace(
        &self,
        account: &AccountId,
        id: &EventId,
        draft: EventDraft,
    ) -> Result<(), CalendarError>;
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
        at: Timestamp,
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
    async fn links(&self, account: &AccountId) -> Result<Vec<CalendarLink>, CalendarError>;
    async fn linked(
        &self,
        secret: &LinkSecret,
    ) -> Result<Option<(AccountId, Option<Slug>)>, CalendarError>;
    async fn create_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError>;
    async fn reset_link(
        &self,
        account: &AccountId,
        link: CalendarLink,
    ) -> Result<(), CalendarError>;
    async fn delete_link(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
    ) -> Result<(), CalendarError>;
    async fn purge(&self, account: &AccountId) -> Result<(), CalendarError>;
}

#[cfg(test)]
mod tests;
