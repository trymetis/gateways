use std::str::FromStr;
use std::sync::LazyLock;

use async_trait::async_trait;
use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::{TimeZone, TimeZoneDatabase};
use metis_gateway_macros::DebugCustom;
use serde::{Deserialize, Serialize};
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
    #[error("an event time is a date, or a dateTime with the timeZone it is in")]
    EventTime,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[serde(expecting = "a date-time is an instant with an offset, or a local time")]
pub enum DateTimeValue {
    Instant(Timestamp),
    Local(DateTime),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DateTimeAt {
    date_time: DateTimeValue,
    time_zone: Option<TimeZoneName>,
}

impl DateTimeAt {
    pub fn new(
        date_time: DateTimeValue,
        time_zone: Option<TimeZoneName>,
    ) -> Result<Self, CalendarValueError> {
        if matches!(date_time, DateTimeValue::Local(_)) && time_zone.is_none() {
            return Err(CalendarValueError::LocalTimeNeedsZone);
        }
        Ok(Self {
            date_time,
            time_zone,
        })
    }

    #[must_use]
    pub const fn value(&self) -> DateTimeValue {
        self.date_time
    }

    #[must_use]
    pub const fn zone(&self) -> Option<&TimeZoneName> {
        self.time_zone.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(untagged, try_from = "EventTimeFields")]
pub enum EventTime {
    Date { date: Date },
    At(DateTimeAt),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventTimeFields {
    date: Option<Date>,
    date_time: Option<DateTimeValue>,
    time_zone: Option<TimeZoneName>,
}

impl TryFrom<EventTimeFields> for EventTime {
    type Error = CalendarValueError;

    fn try_from(fields: EventTimeFields) -> Result<Self, Self::Error> {
        match (fields.date, fields.date_time) {
            (Some(date), _) => Ok(Self::Date { date }),
            (None, Some(date_time)) => DateTimeAt::new(date_time, fields.time_zone).map(Self::At),
            (None, None) => Err(CalendarValueError::EventTime),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum EventStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, EnumString, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[strum(serialize_all = "snake_case")]
pub enum AttendeeResponse {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Invitee {
    pub email: EmailAddress,
    pub name: Option<String>,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Attendee {
    #[serde(flatten)]
    pub invitee: Invitee,
    pub response: AttendeeResponse,
    #[serde(skip)]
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

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct ConferencePhone {
    pub number: String,
    pub label: Option<String>,
    pub pin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(default, rename_all = "camelCase")]
pub struct Conference {
    pub url: Option<String>,
    pub name: Option<String>,
    pub meeting_id: Option<String>,
    pub passcode: Option<String>,
    pub phones: Vec<ConferencePhone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct SeriesRef {
    #[serde(rename = "id")]
    pub series: EventId,
    pub original_start: EventTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct EventDetails {
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub series: Option<SeriesRef>,
    pub group: Slug,
    pub title: String,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub description: Option<String>,
    #[cfg_attr(feature = "utoipa", schema(required))]
    pub location: Option<String>,
    pub start: EventTime,
    pub end: EventTime,
    pub status: EventStatus,
    pub recurrence: Vec<RecurrenceLine>,
    #[cfg_attr(feature = "utoipa", schema(required))]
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

impl EventDraft {
    pub fn apply(&mut self, patch: EventPatch) {
        let details = &mut self.details;
        if let Some(title) = patch.title {
            details.title = title;
        }
        patch.description.apply(&mut details.description);
        patch.location.apply(&mut details.location);
        patch.conference.apply(&mut details.conference);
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct EventPatch {
    pub title: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
    pub description: Edit<String>,
    #[serde(default)]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
    pub location: Edit<String>,
    pub start: Option<EventTime>,
    pub end: Option<EventTime>,
    pub status: Option<EventStatus>,
    pub recurrence: Option<Vec<RecurrenceLine>>,
    pub attendees: Option<Vec<Invitee>>,
    #[serde(default)]
    #[cfg_attr(feature = "utoipa", schema(value_type = Option<Conference>))]
    pub conference: Edit<Conference>,
    pub group: Option<Slug>,
    #[serde(skip)]
    pub revised: bool,
    #[serde(skip)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct EventGroup {
    pub slug: Slug,
    pub name: ShortName,
    #[cfg_attr(feature = "utoipa", schema(required))]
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

impl FromStr for LinkSecret {
    type Err = LinkSecretError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let plain = value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if value.is_empty() || value.len() > MAX_LINK_SECRET_BYTES || !plain {
            return Err(LinkSecretError);
        }
        Ok(Self(value.to_owned()))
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
