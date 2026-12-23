mod arrival;
mod expand;
mod ics;
mod invite;
pub mod link;
mod zone;

use std::collections::HashSet;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use jiff::civil::Date;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, Calendar, CalendarError, CalendarLink, CalendarTerm, Conference,
    ConferencePhone, DateTimeAt, DateTimeValue, Event, EventDetails, EventDraft, EventGroup,
    EventPatch, EventStatus, EventTime, Invitee, PRIMARY_GROUP, RecurrenceLine, Reply, SeriesRef,
    TimeZoneName,
};
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::page::{Cursor, Limit, MAX_LIMIT, Page};
use metis_gateway_contract::search::{SearchQuery, parse_search};
use metis_gateway_contract::slug::Slug;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

pub use arrival::receive;
pub use expand::{ExpandError, Original};

use self::invite::Host;
use crate::auth::Account;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{Field, JsonBody, Params, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::notify;
use crate::wire::list;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum EventTimeView {
    Date {
        #[schema(value_type = String, format = Date)]
        date: Date,
    },
    #[serde(rename_all = "camelCase")]
    At {
        date_time: String,
        time_zone: Option<String>,
    },
}

impl From<&EventTime> for EventTimeView {
    fn from(time: &EventTime) -> Self {
        match time {
            EventTime::Date(date) => Self::Date { date: *date },
            EventTime::At(at) => Self::At {
                date_time: at.value().to_string(),
                time_zone: at.zone().map(ToString::to_string),
            },
        }
    }
}

fn event_time(field: &str, view: EventTimeView) -> Result<EventTime, ApiError> {
    match view {
        EventTimeView::Date { date } => Ok(EventTime::Date(date)),
        EventTimeView::At {
            date_time,
            time_zone,
        } => {
            let value: DateTimeValue = parsed(field, &date_time)?;
            let zone = time_zone
                .map(|zone| checked::<TimeZoneName, _>(field, zone))
                .transpose()?;
            DateTimeAt::new(value, zone)
                .map(EventTime::At)
                .map_err(|error| ApiError::invalid(field, error))
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StatusName {
    Confirmed,
    Tentative,
    Cancelled,
}

impl From<EventStatus> for StatusName {
    fn from(status: EventStatus) -> Self {
        match status {
            EventStatus::Confirmed => Self::Confirmed,
            EventStatus::Tentative => Self::Tentative,
            EventStatus::Cancelled => Self::Cancelled,
        }
    }
}

impl From<StatusName> for EventStatus {
    fn from(status: StatusName) -> Self {
        match status {
            StatusName::Confirmed => Self::Confirmed,
            StatusName::Tentative => Self::Tentative,
            StatusName::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ResponseName {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AttendeeView {
    pub email: String,
    pub name: Option<String>,
    pub optional: bool,
    pub response: ResponseName,
    pub organizer: bool,
}

impl From<&Attendee> for AttendeeView {
    fn from(attendee: &Attendee) -> Self {
        Self {
            email: attendee.invitee.email.to_string(),
            name: attendee.invitee.name.clone(),
            optional: attendee.invitee.optional,
            response: match attendee.response {
                AttendeeResponse::NeedsAction => ResponseName::NeedsAction,
                AttendeeResponse::Accepted => ResponseName::Accepted,
                AttendeeResponse::Declined => ResponseName::Declined,
                AttendeeResponse::Tentative => ResponseName::Tentative,
            },
            organizer: attendee.organizer,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct PhoneView {
    pub number: String,
    pub label: Option<String>,
    pub pin: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct ConferenceView {
    pub url: Option<String>,
    pub name: Option<String>,
    pub meeting_id: Option<String>,
    pub passcode: Option<String>,
    pub phones: Vec<PhoneView>,
}

impl From<&Conference> for ConferenceView {
    fn from(conference: &Conference) -> Self {
        Self {
            url: conference.url.clone(),
            name: conference.name.clone(),
            meeting_id: conference.meeting_id.clone(),
            passcode: conference.passcode.clone(),
            phones: conference
                .phones
                .iter()
                .map(|phone| PhoneView {
                    number: phone.number.clone(),
                    label: phone.label.clone(),
                    pin: phone.pin.clone(),
                })
                .collect(),
        }
    }
}

impl From<ConferenceView> for Conference {
    fn from(view: ConferenceView) -> Self {
        Self {
            url: view.url,
            name: view.name,
            meeting_id: view.meeting_id,
            passcode: view.passcode,
            phones: view
                .phones
                .into_iter()
                .map(|phone| ConferencePhone {
                    number: phone.number,
                    label: phone.label,
                    pin: phone.pin,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeriesView {
    pub id: String,
    pub original_start: EventTimeView,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    pub id: String,
    pub series: Option<SeriesView>,
    pub group: String,
    pub recurring: bool,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: EventTimeView,
    pub end: EventTimeView,
    pub status: StatusName,
    pub recurrence: Vec<String>,
    pub conference: Option<ConferenceView>,
    pub organizer: Option<AttendeeView>,
    pub attendees: Vec<AttendeeView>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

impl From<&Event> for EventView {
    fn from(event: &Event) -> Self {
        let details = &event.details;
        Self {
            id: event.id.to_string(),
            series: details.series.as_ref().map(|series| SeriesView {
                id: series.series.to_string(),
                original_start: EventTimeView::from(&series.original_start),
            }),
            group: details.group.to_string(),
            recurring: details.series.is_some() || !details.recurrence.is_empty(),
            title: details.title.clone(),
            description: details.description.clone(),
            location: details.location.clone(),
            start: EventTimeView::from(&details.start),
            end: EventTimeView::from(&details.end),
            status: details.status.into(),
            recurrence: details.recurrence.iter().map(ToString::to_string).collect(),
            conference: details.conference.as_ref().map(ConferenceView::from),
            organizer: event.organizer.as_ref().map(AttendeeView::from),
            attendees: event.attendees.iter().map(AttendeeView::from).collect(),
            created_at: event.created_at,
            updated_at: event.updated_at,
        }
    }
}

fn occurrence_view(series: &Event, occurrence: &expand::Occurrence) -> EventView {
    let mut view = EventView::from(series);
    view.id = expand::occurrence_id(series.id.as_str(), occurrence.original);
    view.series = Some(SeriesView {
        id: series.id.to_string(),
        original_start: EventTimeView::from(&occurrence.start),
    });
    view.start = EventTimeView::from(&occurrence.start);
    view.end = EventTimeView::from(&occurrence.end);
    view.recurrence = Vec::new();
    view
}

list!(EventList, EventView);

fn keep(events: &mut Vec<Event>, groups: &[String]) {
    if !groups.is_empty() {
        events.retain(|event| {
            groups
                .iter()
                .any(|slug| slug == event.details.group.as_str())
        });
    }
}

fn expanded(error: ExpandError) -> ApiError {
    ApiError::bad_request(error)
}

fn encode_cursor(sort: Timestamp, id: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{sort}\n{id}"))
}

fn decode_cursor(cursor: &str) -> Result<(Timestamp, String), ApiError> {
    let refused = || ApiError::invalid("cursor", "the cursor cannot be read");
    let text = URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(refused)?;
    let (sort, id) = text.split_once('\n').ok_or_else(refused)?;
    Ok((sort.parse().map_err(|_| refused())?, id.to_owned()))
}

async fn drained<F, Fut>(mut page: F) -> Result<Vec<Event>, ApiError>
where
    F: FnMut(Option<Cursor>) -> Fut,
    Fut: Future<Output = Result<Page<Event>, ApiError>>,
{
    let mut events = Vec::new();
    let mut cursor = None;
    loop {
        let next = page(cursor).await?;
        events.extend(next.items);
        match next.next {
            Some(more) => cursor = Some(more),
            None => return Ok(events),
        }
    }
}

fn store_limit() -> Limit {
    Limit::try_from(MAX_LIMIT).unwrap_or_default()
}

fn original_of(start: &EventTime) -> Result<Original, ExpandError> {
    Ok(match start {
        EventTime::Date(date) => Original::Date(*date),
        EventTime::At(_) => Original::Instant(expand::instant(start)?),
    })
}

fn expand_page(
    events: &[Event],
    changed: &[SeriesRef],
    from: Timestamp,
    to: Timestamp,
    after: Option<&(Timestamp, String)>,
    limit: Limit,
) -> Result<EventList, ApiError> {
    let wanted = usize::from(limit.get());
    let overridden: HashSet<(String, String)> = events
        .iter()
        .filter_map(|event| event.details.series.as_ref())
        .chain(changed)
        .filter_map(|series| {
            let original = original_of(&series.original_start).ok()?;
            Some((series.series.to_string(), expand::stamp(original)))
        })
        .collect();
    let past_cursor = |sort: Timestamp, id: &str| {
        after.is_none_or(|(after_sort, after_id)| (sort, id) > (*after_sort, after_id.as_str()))
    };
    let mut items: Vec<(Timestamp, String, EventView)> = Vec::new();
    for event in events {
        if event.details.series.is_none() && !event.details.recurrence.is_empty() {
            let mut kept = 0;
            for occurrence in
                expand::occurrences(&event.details, from, to, usize::MAX).map_err(expanded)?
            {
                let id = expand::occurrence_id(event.id.as_str(), occurrence.original);
                if overridden.contains(&(event.id.to_string(), expand::stamp(occurrence.original)))
                    || !past_cursor(occurrence.sort, &id)
                {
                    continue;
                }
                items.push((occurrence.sort, id, occurrence_view(event, &occurrence)));
                kept += 1;
                if kept > wanted {
                    break;
                }
            }
            continue;
        }
        let start = expand::instant(&event.details.start).map_err(expanded)?;
        let end = expand::instant(&event.details.end).map_err(expanded)?;
        if expand::overlaps(start, end, from, to) && past_cursor(start, event.id.as_str()) {
            items.push((start, event.id.to_string(), EventView::from(event)));
        }
    }
    items.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
    let next = (items.len() > wanted)
        .then(|| items.get(wanted.saturating_sub(1)))
        .flatten()
        .map(|(sort, id, _)| encode_cursor(*sort, id));
    items.truncate(wanted);
    Ok(EventList {
        items: items.into_iter().map(|(_, _, view)| view).collect(),
        next,
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RangeParams {
    #[param(value_type = String, format = DateTime)]
    from: String,
    #[param(value_type = String, format = DateTime)]
    to: String,
    cursor: Option<String>,
    limit: Option<u16>,
    #[serde(default)]
    group: Vec<String>,
}

struct Range {
    from: Timestamp,
    to: Timestamp,
    after: Option<(Timestamp, String)>,
    limit: Limit,
}

fn range(
    from: &str,
    to: &str,
    cursor: Option<&str>,
    limit: Option<u16>,
) -> Result<Range, ApiError> {
    let from: Timestamp = parsed("from", from)?;
    let to: Timestamp = parsed("to", to)?;
    if to <= from {
        return Err(ApiError::invalid("to", "the range ends before it starts"));
    }
    let limit = limit
        .map(|limit| Limit::try_from(limit).map_err(|error| ApiError::invalid("limit", error)))
        .transpose()?
        .unwrap_or_default();
    Ok(Range {
        from,
        to,
        after: cursor.map(decode_cursor).transpose()?,
        limit,
    })
}

#[utoipa::path(
    get,
    path = "/v2/calendar/events",
    params(RangeParams),
    responses(
        (status = 200, description = "Events and occurrences in the range, by start; group limits them to the groups with those slugs", body = EventList),
        (status = 400, description = "The range or cursor is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn list_events(
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Params(params): Params<RangeParams>,
) -> Result<Json<EventList>, ApiError> {
    let range = range(
        &params.from,
        &params.to,
        params.cursor.as_deref(),
        params.limit,
    )?;
    let mut events = drained(|cursor| async {
        store
            .list(&account, range.from, range.to, cursor, store_limit())
            .await
            .map_err(ApiError::from)
    })
    .await?;
    keep(&mut events, &params.group);
    Ok(Json(expand_page(
        &events,
        &[],
        range.from,
        range.to,
        range.after.as_ref(),
        range.limit,
    )?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalendarSearchRequest {
    query: String,
    time_zone: String,
    #[schema(value_type = String, format = DateTime)]
    from: String,
    #[schema(value_type = String, format = DateTime)]
    to: String,
    cursor: Option<String>,
    limit: Option<u16>,
    #[serde(default)]
    group: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/v2/calendar/search",
    request_body = CalendarSearchRequest,
    responses(
        (status = 200, description = "Matching events and occurrences in the range", body = EventList),
        (status = 400, description = "The query, zone or range is refused", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn search(
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    JsonBody(request): JsonBody<CalendarSearchRequest>,
) -> Result<Json<EventList>, ApiError> {
    let zone: TimeZoneName = checked("timeZone", request.time_zone)?;
    let query: SearchQuery<CalendarTerm> =
        parse_search(&request.query, zone).map_err(|error| ApiError::invalid("query", error))?;
    let range = range(
        &request.from,
        &request.to,
        request.cursor.as_deref(),
        request.limit,
    )?;
    let mut events = drained(|cursor| {
        let query = query.clone();
        async {
            store
                .search(&account, query, range.from, range.to, cursor, store_limit())
                .await
                .map_err(ApiError::from)
        }
    })
    .await?;
    keep(&mut events, &request.group);
    let repeating: Vec<EventId> = events
        .iter()
        .filter(|event| !event.details.recurrence.is_empty())
        .map(|event| event.id.clone())
        .collect();
    let changed = store.overrides(&account, &repeating).await?;
    Ok(Json(expand_page(
        &events,
        &changed,
        range.from,
        range.to,
        range.after.as_ref(),
        range.limit,
    )?))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InviteeInput {
    email: String,
    name: Option<String>,
    #[serde(default)]
    optional: bool,
}

fn invitees(inputs: Vec<InviteeInput>) -> Result<Vec<Invitee>, ApiError> {
    inputs
        .into_iter()
        .map(|input| {
            Ok(Invitee {
                email: parsed::<EmailAddress, _>("attendees", &input.email)?,
                name: input.name,
                optional: input.optional,
            })
        })
        .collect()
}

fn recurrence_lines(lines: Vec<String>) -> Result<Vec<RecurrenceLine>, ApiError> {
    lines
        .into_iter()
        .map(|line| checked::<RecurrenceLine, _>("recurrence", line))
        .collect()
}

fn checked_times(details: &EventDetails) -> Result<(), ApiError> {
    if matches!(details.start, EventTime::Date(_)) != matches!(details.end, EventTime::Date(_)) {
        return Err(ApiError::invalid(
            "end",
            "a whole-day event ends on a day and a timed one at a time",
        ));
    }
    let length = expand::length(details).map_err(|error| ApiError::invalid("end", error))?;
    if length.is_negative() {
        return Err(ApiError::invalid("end", "the event ends before it starts"));
    }
    Ok(())
}

fn checked_rules(details: &EventDetails) -> Result<(), ApiError> {
    if details.recurrence.is_empty() {
        return Ok(());
    }
    expand::rules(details)
        .map(drop)
        .map_err(|error| ApiError::invalid("recurrence", error))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewEvent {
    title: String,
    description: Option<String>,
    location: Option<String>,
    start: EventTimeView,
    end: EventTimeView,
    status: Option<StatusName>,
    #[serde(default)]
    recurrence: Vec<String>,
    #[serde(default)]
    attendees: Vec<InviteeInput>,
    conference: Option<ConferenceView>,
    group: Option<String>,
}

type Move = LocatedKind<Slug>;

fn created(event: &Event) -> (EventId, Move) {
    let place = event.details.group.clone();
    (event.id.clone(), LocatedKind::Created(place))
}

fn updated(event: &Event, previous: Slug) -> (EventId, Move) {
    let location = event.details.group.clone();
    (
        event.id.clone(),
        LocatedKind::Updated { location, previous },
    )
}

fn deleted(event: &Event) -> (EventId, Move) {
    let place = event.details.group.clone();
    (event.id.clone(), LocatedKind::Deleted(place))
}

async fn record(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    changes: Vec<(EventId, Move)>,
) -> Result<(), ApiError> {
    let at = gateway.platform.now();
    notify::record(
        gateway,
        account,
        changes
            .into_iter()
            .map(|(id, kind)| Change::Calendar(ItemChange { id, kind, at }))
            .collect(),
    )
    .await
}

#[utoipa::path(
    post,
    path = "/v2/calendar/events",
    request_body = NewEvent,
    responses(
        (status = 201, description = "The new event, its guests invited by email", body = EventView),
        (status = 400, description = "A value is refused", body = ErrorBody),
        (status = 404, description = "No group has that slug", body = ErrorBody),
        (status = 502, description = "The mail provider refused the email to a guest or the organizer, and nothing changed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn create_event(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    JsonBody(body): JsonBody<NewEvent>,
) -> Result<(StatusCode, Json<EventView>), ApiError> {
    let group = body.group.unwrap_or_else(|| PRIMARY_GROUP.to_owned());
    let details = EventDetails {
        series: None,
        group: checked("group", group)?,
        title: body.title,
        description: body.description,
        location: body.location,
        start: event_time("start", body.start)?,
        end: event_time("end", body.end)?,
        status: body.status.map_or(EventStatus::Confirmed, Into::into),
        recurrence: recurrence_lines(body.recurrence)?,
        conference: body.conference.map(Into::into),
    };
    checked_times(&details)?;
    checked_rules(&details)?;
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let draft = EventDraft {
        details,
        organizer: Some(host.organizer()),
        attendees: invitees(body.attendees)?
            .into_iter()
            .map(Attendee::from)
            .collect(),
        scheduling: host.scheduling()?,
    };
    host.announce(&[], std::slice::from_ref(&draft)).await?;
    let event = store.create(&account, draft).await?;
    record(&gateway, &account, vec![created(&event)]).await?;
    Ok((StatusCode::CREATED, Json(EventView::from(&event))))
}

enum Target {
    Event(EventId),
    Occurrence {
        series: Box<Event>,
        original: Original,
    },
}

async fn target(store: &dyn Calendar, account: &AccountId, id: &str) -> Result<Target, ApiError> {
    let Some((series, original)) = expand::split_occurrence(id) else {
        return Ok(Target::Event(parsed("id", id)?));
    };
    let series: EventId = parsed("id", series)?;
    let series = store.get(account, &series).await?;
    if series.details.recurrence.is_empty()
        || expand::occurrence_at(&series.details, original)
            .map_err(expanded)?
            .is_none()
    {
        return Err(ApiError::not_found("no event has that id"));
    }
    Ok(Target::Occurrence {
        series: Box::new(series),
        original,
    })
}

async fn existing_override(
    store: &dyn Calendar,
    account: &AccountId,
    series: &Event,
    original: Original,
) -> Result<Option<Event>, ApiError> {
    let time = expand::original_time(&series.details, original).map_err(expanded)?;
    Ok(store.override_of(account, &series.id, &time).await?)
}

fn override_draft(series: &Event, original: Original) -> Result<EventDraft, ApiError> {
    let occurrence = expand::occurrence_at(&series.details, original)
        .map_err(expanded)?
        .ok_or_else(|| ApiError::not_found("no event has that id"))?;
    let mut details = series.details.clone();
    details.series = Some(SeriesRef {
        series: series.id.clone(),
        original_start: expand::original_time(&series.details, original).map_err(expanded)?,
    });
    details.start = occurrence.start;
    details.end = occurrence.end;
    details.recurrence = Vec::new();
    Ok(EventDraft {
        details,
        organizer: series.organizer.clone(),
        attendees: series.attendees.clone(),
        scheduling: series.scheduling.clone(),
    })
}

enum Subject {
    Stored(Box<Event>),
    Occurrence(Box<EventDraft>),
}

impl Subject {
    const fn details(&self) -> &EventDetails {
        match self {
            Self::Stored(event) => &event.details,
            Self::Occurrence(draft) => &draft.details,
        }
    }

    fn draft(&self) -> EventDraft {
        match self {
            Self::Stored(event) => event.draft(),
            Self::Occurrence(draft) => draft.as_ref().clone(),
        }
    }

    async fn overrides(&self, host: &Host<'_>) -> Result<Vec<Event>, ApiError> {
        match self {
            Self::Stored(event) => host.overrides(event).await,
            Self::Occurrence(_) => Ok(Vec::new()),
        }
    }

    async fn store(
        self,
        gateway: &Arc<Gateway>,
        store: &dyn Calendar,
        account: &AccountId,
    ) -> Result<EventId, ApiError> {
        let draft = match self {
            Self::Stored(event) => return Ok(event.id),
            Self::Occurrence(draft) => *draft,
        };
        let event = store.create(account, draft).await?;
        record(gateway, account, vec![created(&event)]).await?;
        Ok(event.id)
    }
}

async fn subject(store: &dyn Calendar, account: &AccountId, id: &str) -> Result<Subject, ApiError> {
    let event = match target(store, account, id).await? {
        Target::Event(id) => store.get(account, &id).await?,
        Target::Occurrence { series, original } => {
            match existing_override(store, account, &series, original).await? {
                Some(found) => found,
                None => {
                    return Ok(Subject::Occurrence(Box::new(override_draft(
                        &series, original,
                    )?)));
                }
            }
        }
    };
    Ok(Subject::Stored(Box::new(event)))
}

#[utoipa::path(
    get,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    responses(
        (status = 200, description = "The event or occurrence", body = EventView),
        (status = 404, description = "No event has that id", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn get_event(
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<Json<EventView>, ApiError> {
    Ok(Json(match target(store.as_ref(), &account, &id).await? {
        Target::Event(id) => EventView::from(&store.get(&account, &id).await?),
        Target::Occurrence { series, original } => {
            if let Some(found) =
                existing_override(store.as_ref(), &account, &series, original).await?
            {
                EventView::from(&found)
            } else {
                let occurrence = expand::occurrence_at(&series.details, original)
                    .map_err(expanded)?
                    .ok_or_else(|| ApiError::not_found("no event has that id"))?;
                occurrence_view(&series, &occurrence)
            }
        }
    }))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct EventPatchInput {
    title: Option<String>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    description: Field<String>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    location: Field<String>,
    start: Option<EventTimeView>,
    end: Option<EventTimeView>,
    status: Option<StatusName>,
    recurrence: Option<Vec<String>>,
    attendees: Option<Vec<InviteeInput>>,
    #[serde(default)]
    #[schema(value_type = Option<ConferenceView>)]
    conference: Field<ConferenceView>,
    group: Option<String>,
}

fn edit<T>(field: Field<T>) -> Edit<T> {
    match field {
        Field::Missing => Edit::Keep,
        Field::Null => Edit::Clear,
        Field::Value(value) => Edit::Set(value),
    }
}

fn patch_of(input: EventPatchInput) -> Result<EventPatch, ApiError> {
    Ok(EventPatch {
        title: input.title,
        description: edit(input.description),
        location: edit(input.location),
        start: input
            .start
            .map(|start| event_time("start", start))
            .transpose()?,
        end: input.end.map(|end| event_time("end", end)).transpose()?,
        status: input.status.map(Into::into),
        recurrence: input.recurrence.map(recurrence_lines).transpose()?,
        attendees: input.attendees.map(invitees).transpose()?,
        conference: match input.conference {
            Field::Missing => Edit::Keep,
            Field::Null => Edit::Clear,
            Field::Value(conference) => Edit::Set(conference.into()),
        },
        group: input.group.map(|slug| checked("group", slug)).transpose()?,
        revised: false,
        reset_at: None,
    })
}

#[utoipa::path(
    patch,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    request_body = EventPatchInput,
    responses(
        (status = 200, description = "The event after the change; an occurrence becomes an override, and guests of an own event hear of it by email", body = EventView),
        (status = 400, description = "A value is refused, or an occurrence is moved without its series", body = ErrorBody),
        (status = 404, description = "No event has that id, or no group has that slug", body = ErrorBody),
        (status = 502, description = "The mail provider refused the email to a guest or the organizer, and nothing changed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn patch_event(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(input): JsonBody<EventPatchInput>,
) -> Result<Json<EventView>, ApiError> {
    let mut patch = patch_of(input)?;
    let subject = subject(store.as_ref(), &account, &id).await?;
    if patch.group.is_some() && subject.details().series.is_some() {
        return Err(ApiError::invalid(
            "group",
            "an occurrence stays in its series' group",
        ));
    }
    if patch.recurrence.is_some() || patch.start.is_some() || patch.end.is_some() {
        let mut details = subject.details().clone();
        if let Some(recurrence) = &patch.recurrence {
            details.recurrence.clone_from(recurrence);
        }
        if let Some(start) = &patch.start {
            details.start = start.clone();
        }
        if let Some(end) = &patch.end {
            details.end = end.clone();
        }
        checked_times(&details)?;
        checked_rules(&details)?;
    }
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let draft = subject.draft();
    let revised = if host.organizes(&draft) {
        let overrides = subject.overrides(&host).await?;
        let before: Vec<EventDraft> = overrides.iter().map(Event::draft).collect();
        let after = host.revise(&draft, &before, &mut patch).await?;
        overrides
            .into_iter()
            .zip(before)
            .zip(after)
            .filter(|((_, before), after)| before != after)
            .map(|((event, _), after)| (event, after))
            .collect()
    } else {
        Vec::new()
    };
    let previous = subject.details().group.clone();
    let id = subject.store(&gateway, store.as_ref(), &account).await?;
    let mut changes = Vec::new();
    for (event, draft) in revised {
        store.replace(&account, &event.id, draft).await?;
        changes.push(updated(&event, event.details.group.clone()));
    }
    let event = store.update(&account, &id, patch).await?;
    changes.insert(0, updated(&event, previous));
    record(&gateway, &account, changes).await?;
    Ok(Json(EventView::from(&event)))
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    responses(
        (status = 204, description = "The event, or that one occurrence, is deleted; its guests, or the organizer of an invited one, hear of it by email"),
        (status = 404, description = "No event has that id", body = ErrorBody),
        (status = 502, description = "The mail provider refused the email to a guest or the organizer, and nothing changed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn delete_event(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(id): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let subject = subject(store.as_ref(), &account, &id).await?;
    let draft = subject.draft();
    if host.organizes(&draft) {
        let mut before = vec![draft];
        let overrides = subject.overrides(&host).await?;
        before.extend(overrides.iter().map(Event::draft));
        host.announce(&before, &[]).await?;
    } else {
        host.answer(&draft, AttendeeResponse::Declined).await?;
    }
    let changes = match target(store.as_ref(), &account, &id).await? {
        Target::Event(id) => {
            let event = store.get(&account, &id).await?;
            let excluded = match &event.details.series {
                Some(reference) => {
                    let series = store.get(&account, &reference.series).await?;
                    let original = original_of(&reference.original_start).map_err(expanded)?;
                    exclude(store.as_ref(), &account, &series, original).await?
                }
                None => None,
            };
            store.delete(&account, &id).await?;
            std::iter::once(deleted(&event)).chain(excluded).collect()
        }
        Target::Occurrence { series, original } => {
            let changed = existing_override(store.as_ref(), &account, &series, original).await?;
            let excluded = exclude(store.as_ref(), &account, &series, original).await?;
            if let Some(found) = &changed {
                store.delete(&account, &found.id).await?;
            }
            changed.iter().map(deleted).chain(excluded).collect()
        }
    };
    record(&gateway, &account, changes).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn exclude(
    store: &dyn Calendar,
    account: &AccountId,
    series: &Event,
    original: Original,
) -> Result<Option<(EventId, Move)>, ApiError> {
    if !matches!(
        expand::occurrence_at(&series.details, original),
        Ok(Some(_))
    ) {
        return Ok(None);
    }
    let mut lines = series.details.recurrence.clone();
    lines.push(checked("recurrence", expand::exdate_line(original))?);
    let patch = EventPatch {
        recurrence: Some(lines),
        ..EventPatch::default()
    };
    store.update(account, &series.id, patch).await?;
    Ok(Some(updated(series, series.details.group.clone())))
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReplyName {
    Accepted,
    Declined,
    Tentative,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RespondRequest {
    response: ReplyName,
}

#[utoipa::path(
    post,
    path = "/v2/calendar/events/{id}/respond",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id; an occurrence's answers that occurrence only")),
    request_body = RespondRequest,
    responses(
        (status = 204, description = "The answer is recorded and emailed to the organizer"),
        (status = 404, description = "No event has that id", body = ErrorBody),
        (status = 409, description = "The account is not invited", body = ErrorBody),
        (status = 502, description = "The mail provider refused the email to a guest or the organizer, and nothing changed", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn respond(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(body): JsonBody<RespondRequest>,
) -> Result<StatusCode, ApiError> {
    let subject = subject(store.as_ref(), &account, &id).await?;
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let draft = subject.draft();
    let own = host.own(&draft).ok_or(CalendarError::NotInvited)?;
    let reply = match body.response {
        ReplyName::Accepted => Reply::Accepted,
        ReplyName::Declined => Reply::Declined,
        ReplyName::Tentative => Reply::Tentative,
    };
    if !host.organizes(&draft) {
        host.answer(&draft, reply.into()).await?;
    }
    let place = subject.details().group.clone();
    let id = subject.store(&gateway, store.as_ref(), &account).await?;
    store
        .respond(
            &account,
            &id,
            &own.invitee.email,
            reply,
            gateway.platform.now(),
        )
        .await?;
    let change = LocatedKind::Updated {
        location: place.clone(),
        previous: place,
    };
    record(&gateway, &account, vec![(id, change)]).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventGroupView {
    pub slug: String,
    pub name: String,
    pub color: Option<String>,
    pub link: Option<String>,
}

fn group_view(gateway: &Gateway, group: EventGroup, links: &[CalendarLink]) -> EventGroupView {
    let link = links
        .iter()
        .find(|link| link.group.as_ref() == Some(&group.slug));
    EventGroupView {
        link: link.map(|link| link::address(gateway, &link.secret)),
        slug: group.slug.into(),
        name: group.name.into(),
        color: group.color.map(Into::into),
    }
}

list!(EventGroupList, EventGroupView);

#[utoipa::path(
    get,
    path = "/v2/calendar/groups",
    responses((status = 200, description = "Every group of events, primary first", body = EventGroupList)),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn groups(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
) -> Result<Json<EventGroupList>, ApiError> {
    let groups = store.groups(&account).await?;
    let links = store.links(&account).await?;
    Ok(Json(EventGroupList {
        items: groups
            .into_iter()
            .map(|group| group_view(&gateway, group, &links))
            .collect(),
        next: None,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewEventGroup {
    name: String,
    color: Option<String>,
}

#[utoipa::path(
    post,
    path = "/v2/calendar/groups",
    request_body = NewEventGroup,
    responses(
        (status = 201, description = "The new group, with the slug made from its name", body = EventGroupView),
        (status = 400, description = "The color is refused, or the name makes no slug", body = ErrorBody),
        (status = 409, description = "A group with that slug exists", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn create_group(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    JsonBody(body): JsonBody<NewEventGroup>,
) -> Result<(StatusCode, Json<EventGroupView>), ApiError> {
    let name = checked("name", body.name)?;
    let slug = gateway
        .slugger
        .slug(&name)
        .map_err(|_| ApiError::invalid("name", "a group name needs a letter or a digit"))?;
    let color = body
        .color
        .map(|color| checked("color", color))
        .transpose()?;
    let group = EventGroup { slug, name, color };
    store.create_group(&account, group.clone()).await?;
    Ok((StatusCode::CREATED, Json(group_view(&gateway, group, &[]))))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EventGroupPatch {
    name: Option<String>,
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    color: Field<String>,
}

#[utoipa::path(
    patch,
    path = "/v2/calendar/groups/{slug}",
    params(("slug" = String, Path, description = "The group's slug, which no change of name alters")),
    request_body = EventGroupPatch,
    responses(
        (status = 200, description = "The group after the change", body = EventGroupView),
        (status = 400, description = "The name or color is refused", body = ErrorBody),
        (status = 404, description = "No group has that slug", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn update_group(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
    JsonBody(body): JsonBody<EventGroupPatch>,
) -> Result<Json<EventGroupView>, ApiError> {
    let slug = checked("slug", slug)?;
    let name = body.name.map(|name| checked("name", name)).transpose()?;
    let color = match body.color {
        Field::Missing => Edit::Keep,
        Field::Null => Edit::Clear,
        Field::Value(color) => Edit::Set(checked("color", color)?),
    };
    let updated = store.update_group(&account, &slug, name, color).await?;
    let links = store.links(&account).await?;
    Ok(Json(group_view(&gateway, updated, &links)))
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/groups/{slug}",
    params(("slug" = String, Path, description = "The group's slug")),
    responses(
        (status = 204, description = "The group is deleted and its events are in primary"),
        (status = 404, description = "No group has that slug", body = ErrorBody),
        (status = 409, description = "The primary group cannot be deleted", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn delete_group(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(slug): Segments<String>,
) -> Result<StatusCode, ApiError> {
    let previous: Slug = checked("slug", slug)?;
    let location: Slug = checked("group", PRIMARY_GROUP.to_owned())?;
    let changes = store
        .delete_group(&account, &previous)
        .await?
        .into_iter()
        .map(|event| {
            let (location, previous) = (location.clone(), previous.clone());
            (event, LocatedKind::Updated { location, previous })
        })
        .collect();
    record(&gateway, &account, changes).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
