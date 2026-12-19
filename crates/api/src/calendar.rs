mod expand;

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
    Attendee, AttendeeResponse, Calendar, CalendarTerm, Conference, ConferencePhone, DateTimeAt,
    DateTimeValue, Event, EventDetails, EventDraft, EventPatch, EventStatus, EventTime, Invitee,
    RecurrenceLine, Reply, SeriesRef, TimeZoneName,
};
use metis_gateway_contract::change::{Change, ChangeKind, ItemChange};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::page::{Cursor, Limit, MAX_LIMIT, Page};
use metis_gateway_contract::search::{SearchQuery, parse_search};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

pub use expand::{ExpandError, Original};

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

fn expand_page(
    events: &[Event],
    from: Timestamp,
    to: Timestamp,
    after: Option<&(Timestamp, String)>,
    limit: Limit,
) -> Result<EventList, ApiError> {
    let wanted = usize::from(limit.get());
    let overridden: HashSet<(String, String)> = events
        .iter()
        .filter_map(|event| {
            let series = event.details.series.as_ref()?;
            let original = expand::instant(&series.original_start).ok()?;
            let original = match series.original_start {
                EventTime::Date(date) => Original::Date(date),
                EventTime::At(_) => Original::Instant(original),
            };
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
        (status = 200, description = "Events and occurrences in the range, by start", body = EventList),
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
    let events = drained(|cursor| async {
        store
            .list(&account, range.from, range.to, cursor, store_limit())
            .await
            .map_err(ApiError::from)
    })
    .await?;
    Ok(Json(expand_page(
        &events,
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
    let events = drained(|cursor| {
        let query = query.clone();
        async {
            store
                .search(&account, query, range.from, range.to, cursor, store_limit())
                .await
                .map_err(ApiError::from)
        }
    })
    .await?;
    Ok(Json(expand_page(
        &events,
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
}

async fn record(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    changes: Vec<(EventId, ChangeKind)>,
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
        (status = 201, description = "The new event", body = EventView),
        (status = 400, description = "A value is refused", body = ErrorBody),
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
    let details = EventDetails {
        series: None,
        title: body.title,
        description: body.description,
        location: body.location,
        start: event_time("start", body.start)?,
        end: event_time("end", body.end)?,
        status: body.status.map_or(EventStatus::Confirmed, Into::into),
        recurrence: recurrence_lines(body.recurrence)?,
        conference: body.conference.map(Into::into),
    };
    checked_rules(&details)?;
    let event = store
        .create(
            &account,
            EventDraft {
                details,
                invitees: invitees(body.attendees)?,
            },
        )
        .await?;
    record(
        &gateway,
        &account,
        vec![(event.id.clone(), ChangeKind::Created)],
    )
    .await?;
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
        invitees: series
            .attendees
            .iter()
            .map(|attendee| attendee.invitee.clone())
            .collect(),
    })
}

async fn ensure_override(
    gateway: &Arc<Gateway>,
    store: &dyn Calendar,
    account: &AccountId,
    series: &Event,
    original: Original,
) -> Result<Event, ApiError> {
    if let Some(found) = existing_override(store, account, series, original).await? {
        return Ok(found);
    }
    let created = store
        .create(account, override_draft(series, original)?)
        .await?;
    record(
        gateway,
        account,
        vec![(created.id.clone(), ChangeKind::Created)],
    )
    .await?;
    Ok(created)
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
    })
}

#[utoipa::path(
    patch,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    request_body = EventPatchInput,
    responses(
        (status = 200, description = "The event after the change; an occurrence becomes an override", body = EventView),
        (status = 404, description = "No event has that id", body = ErrorBody),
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
    let patch = patch_of(input)?;
    let id = match target(store.as_ref(), &account, &id).await? {
        Target::Event(id) => id,
        Target::Occurrence { series, original } => {
            ensure_override(&gateway, store.as_ref(), &account, &series, original)
                .await?
                .id
        }
    };
    if patch.recurrence.is_some() || patch.start.is_some() || patch.end.is_some() {
        let mut details = store.get(&account, &id).await?.details;
        if let Some(recurrence) = &patch.recurrence {
            details.recurrence.clone_from(recurrence);
        }
        if let Some(start) = &patch.start {
            details.start = start.clone();
        }
        if let Some(end) = &patch.end {
            details.end = end.clone();
        }
        checked_rules(&details)?;
    }
    let updated = store.update(&account, &id, patch).await?;
    record(
        &gateway,
        &account,
        vec![(updated.id.clone(), ChangeKind::Updated)],
    )
    .await?;
    Ok(Json(EventView::from(&updated)))
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    responses(
        (status = 204, description = "The event, or that one occurrence, is deleted"),
        (status = 404, description = "No event has that id", body = ErrorBody),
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
    match target(store.as_ref(), &account, &id).await? {
        Target::Event(id) => {
            store.delete(&account, &id).await?;
            record(&gateway, &account, vec![(id, ChangeKind::Deleted)]).await?;
        }
        Target::Occurrence { series, original } => {
            let mut changes = Vec::new();
            if let Some(found) =
                existing_override(store.as_ref(), &account, &series, original).await?
            {
                store.delete(&account, &found.id).await?;
                changes.push((found.id, ChangeKind::Deleted));
            }
            let mut lines = series.details.recurrence.clone();
            lines.push(checked("recurrence", expand::exdate_line(original))?);
            store
                .update(
                    &account,
                    &series.id,
                    EventPatch {
                        recurrence: Some(lines),
                        ..EventPatch::default()
                    },
                )
                .await?;
            changes.push((series.id, ChangeKind::Updated));
            record(&gateway, &account, changes).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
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
        (status = 204, description = "The answer is recorded"),
        (status = 404, description = "No event has that id", body = ErrorBody),
        (status = 409, description = "The account is not invited", body = ErrorBody),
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
    let id = match target(store.as_ref(), &account, &id).await? {
        Target::Event(id) => id,
        Target::Occurrence { series, original } => {
            ensure_override(&gateway, store.as_ref(), &account, &series, original)
                .await?
                .id
        }
    };
    let me = crate::mail::sender(&gateway, &account).await?.address;
    let reply = match body.response {
        ReplyName::Accepted => Reply::Accepted,
        ReplyName::Declined => Reply::Declined,
        ReplyName::Tentative => Reply::Tentative,
    };
    store.respond(&account, &id, &me, reply).await?;
    record(&gateway, &account, vec![(id, ChangeKind::Updated)]).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
