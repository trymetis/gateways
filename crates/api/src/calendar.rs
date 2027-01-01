mod arrival;
mod expand;
mod ics;
pub mod import;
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
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, Calendar, CalendarError, CalendarLink, CalendarTerm, Color,
    Conference, Event, EventDetails, EventDraft, EventGroup, EventPatch, EventStatus, EventTime,
    Invitee, PRIMARY_GROUP, RecurrenceLine, Reply, SeriesRef, TimeZoneName,
};
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::name::ShortName;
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
use crate::extract::{JsonBody, Params, Segments, checked, parsed};
use crate::gateway::Gateway;
use crate::notify;
use crate::wire::list;

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    pub id: String,
    pub recurring: bool,
    #[serde(flatten)]
    pub details: EventDetails,
    #[schema(required)]
    pub organizer: Option<Attendee>,
    pub attendees: Vec<Attendee>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<Event> for EventView {
    fn from(event: Event) -> Self {
        let details = event.details;
        Self {
            id: event.id.into(),
            recurring: details.series.is_some() || !details.recurrence.is_empty(),
            details,
            organizer: event.organizer,
            attendees: event.attendees,
            created_at: event.created_at,
            updated_at: event.updated_at,
        }
    }
}

fn occurrence_view(series: &Event, occurrence: expand::Occurrence) -> EventView {
    let mut view = EventView::from(series.clone());
    view.id = expand::occurrence_id(series.id.as_str(), occurrence.original);
    view.details.series = Some(SeriesRef {
        series: series.id.clone(),
        original_start: occurrence.start.clone(),
    });
    view.details.start = occurrence.start;
    view.details.end = occurrence.end;
    view.details.recurrence = Vec::new();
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

fn encode_cursor(sort: Timestamp, id: &str) -> Result<Cursor, ApiError> {
    checked("cursor", URL_SAFE_NO_PAD.encode(format!("{sort}\n{id}")))
}

fn decode_cursor(cursor: &Cursor) -> Result<(Timestamp, String), ApiError> {
    let refused = || ApiError::invalid("cursor", "the cursor cannot be read");
    let text = URL_SAFE_NO_PAD
        .decode(cursor.as_str())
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
        EventTime::Date { date } => Original::Date(*date),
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
                items.push((occurrence.sort, id, occurrence_view(event, occurrence)));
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
            items.push((start, event.id.to_string(), EventView::from(event.clone())));
        }
    }
    items.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
    let next = (items.len() > wanted)
        .then(|| items.get(wanted.saturating_sub(1)))
        .flatten()
        .map(|(sort, id, _)| encode_cursor(*sort, id))
        .transpose()?;
    items.truncate(wanted);
    Ok(EventList {
        items: items.into_iter().map(|(_, _, view)| view).collect(),
        next,
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RangeParams {
    from: Timestamp,
    to: Timestamp,
    cursor: Option<Cursor>,
    limit: Option<Limit>,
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
    from: Timestamp,
    to: Timestamp,
    cursor: Option<&Cursor>,
    limit: Option<Limit>,
) -> Result<Range, ApiError> {
    if to <= from {
        return Err(ApiError::invalid("to", "the range ends before it starts"));
    }
    Ok(Range {
        from,
        to,
        after: cursor.map(decode_cursor).transpose()?,
        limit: limit.unwrap_or_default(),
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
    let range = range(params.from, params.to, params.cursor.as_ref(), params.limit)?;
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
    time_zone: TimeZoneName,
    from: Timestamp,
    to: Timestamp,
    cursor: Option<Cursor>,
    limit: Option<Limit>,
    #[serde(default)]
    group: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/v2/calendar/search",
    operation_id = "calendar_search",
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
    let query: SearchQuery<CalendarTerm> = parse_search(&request.query, request.time_zone)
        .map_err(|error| ApiError::invalid("query", error))?;
    let range = range(
        request.from,
        request.to,
        request.cursor.as_ref(),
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

fn checked_times(details: &EventDetails) -> Result<(), ApiError> {
    if matches!(details.start, EventTime::Date { .. })
        != matches!(details.end, EventTime::Date { .. })
    {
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
    start: EventTime,
    end: EventTime,
    status: Option<EventStatus>,
    #[serde(default)]
    recurrence: Vec<RecurrenceLine>,
    #[serde(default)]
    attendees: Vec<Invitee>,
    conference: Option<Conference>,
    group: Option<Slug>,
}

fn primary() -> Result<Slug, ApiError> {
    checked("group", PRIMARY_GROUP.to_owned())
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
        (status = 422, description = "The mail provider refused the email to a guest or the organizer, and would again; nothing changed, and the error says why", body = ErrorBody),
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
        group: body.group.map_or_else(primary, Ok)?,
        title: body.title,
        description: body.description,
        location: body.location,
        start: body.start,
        end: body.end,
        status: body.status.unwrap_or(EventStatus::Confirmed),
        recurrence: body.recurrence,
        conference: body.conference,
    };
    checked_times(&details)?;
    checked_rules(&details)?;
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let draft = EventDraft {
        details,
        organizer: Some(host.organizer()),
        attendees: body.attendees.into_iter().map(Attendee::from).collect(),
        scheduling: host.scheduling()?,
    };
    host.announce(&[], std::slice::from_ref(&draft)).await?;
    let event = store.create(&account, draft).await?;
    record(&gateway, &account, vec![created(&event)]).await?;
    Ok((StatusCode::CREATED, Json(EventView::from(event))))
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
        Target::Event(id) => EventView::from(store.get(&account, &id).await?),
        Target::Occurrence { series, original } => {
            if let Some(found) =
                existing_override(store.as_ref(), &account, &series, original).await?
            {
                EventView::from(found)
            } else {
                let occurrence = expand::occurrence_at(&series.details, original)
                    .map_err(expanded)?
                    .ok_or_else(|| ApiError::not_found("no event has that id"))?;
                occurrence_view(&series, occurrence)
            }
        }
    }))
}

#[utoipa::path(
    patch,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    request_body = EventPatch,
    responses(
        (status = 200, description = "The event after the change; an occurrence becomes an override, and guests of an own event hear of it by email", body = EventView),
        (status = 400, description = "A value is refused, or an occurrence is moved without its series", body = ErrorBody),
        (status = 404, description = "No event has that id, or no group has that slug", body = ErrorBody),
        (status = 422, description = "The mail provider refused the email to a guest or the organizer, and would again; nothing changed, and the error says why", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn patch_event(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Segments(id): Segments<String>,
    JsonBody(mut patch): JsonBody<EventPatch>,
) -> Result<Json<EventView>, ApiError> {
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
    Ok(Json(EventView::from(event)))
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/events/{id}",
    params(("id" = String, Path, description = "An event's, series' or occurrence's id")),
    responses(
        (status = 204, description = "The event, or that one occurrence, is deleted; its guests, or the organizer of an invited one, hear of it by email"),
        (status = 404, description = "No event has that id", body = ErrorBody),
        (status = 422, description = "The mail provider refused the email to a guest or the organizer, and would again; nothing changed, and the error says why", body = ErrorBody),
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

#[derive(Debug, Deserialize, ToSchema)]
pub struct RespondRequest {
    response: Reply,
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
        (status = 422, description = "The mail provider refused the email to a guest or the organizer, and would again; nothing changed, and the error says why", body = ErrorBody),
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
    if !host.organizes(&draft) {
        host.answer(&draft, body.response.into()).await?;
    }
    let place = subject.details().group.clone();
    let id = subject.store(&gateway, store.as_ref(), &account).await?;
    store
        .respond(
            &account,
            &id,
            &own.invitee.email,
            body.response,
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
    #[serde(flatten)]
    pub group: EventGroup,
    #[schema(required)]
    pub link: Option<String>,
}

fn group_view(gateway: &Gateway, group: EventGroup, links: &[CalendarLink]) -> EventGroupView {
    let link = links
        .iter()
        .find(|link| link.group.as_ref() == Some(&group.slug));
    EventGroupView {
        link: link.map(|link| link::address(gateway, &link.secret)),
        group,
    }
}

list!(EventGroupList, EventGroupView);

#[utoipa::path(
    get,
    path = "/v2/calendar/groups",
    operation_id = "calendar_groups",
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
    name: ShortName,
    color: Option<Color>,
}

#[utoipa::path(
    post,
    path = "/v2/calendar/groups",
    operation_id = "calendar_create_group",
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
    let NewEventGroup { name, color } = body;
    let slug = gateway
        .slugger
        .slug(&name)
        .map_err(|_| ApiError::invalid("name", "a group name needs a letter or a digit"))?;
    let group = EventGroup { slug, name, color };
    store.create_group(&account, group.clone()).await?;
    Ok((StatusCode::CREATED, Json(group_view(&gateway, group, &[]))))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EventGroupPatch {
    name: Option<ShortName>,
    #[serde(default)]
    #[schema(value_type = Option<Color>)]
    color: Edit<Color>,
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
    Segments(slug): Segments<Slug>,
    JsonBody(body): JsonBody<EventGroupPatch>,
) -> Result<Json<EventGroupView>, ApiError> {
    let updated = store
        .update_group(&account, &slug, body.name, body.color)
        .await?;
    let links = store.links(&account).await?;
    Ok(Json(group_view(&gateway, updated, &links)))
}

#[utoipa::path(
    delete,
    path = "/v2/calendar/groups/{slug}",
    operation_id = "calendar_delete_group",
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
    Segments(previous): Segments<Slug>,
) -> Result<StatusCode, ApiError> {
    let location = primary()?;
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
