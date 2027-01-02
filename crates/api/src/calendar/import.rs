use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, Calendar, CalendarError, Event, EventDetails, EventStatus,
};
use metis_gateway_contract::slug::Slug;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::EventView;
use super::arrival::{Arrival, is_master, is_news, named};
use super::ics::{self, Notice};
use super::invite::{Host, is_own};
use crate::auth::Account;
use crate::error::{ApiError, ErrorBody, ErrorCode};
use crate::extract::{Params, RawBody};
use crate::gateway::Gateway;

pub use super::ics::MAX_BYTES;

const IMPORTED_METHODS: [&str; 2] = ["REQUEST", "PUBLISH"];

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImportParams {
    group: Option<Slug>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportOutcome {
    Added,
    Updated,
    Unchanged,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportedEvent {
    event: EventView,
    outcome: ImportOutcome,
}

struct Entry {
    notice: Notice,
    details: EventDetails,
}

struct Invitation {
    series: Vec<Entry>,
    occurrences: Vec<Entry>,
}

impl Invitation {
    fn lead(&self) -> Option<&Entry> {
        self.series.first().or_else(|| self.occurrences.first())
    }

    fn is_cancelled(&self) -> bool {
        let cancelled = |entry: &Entry| entry.details.status == EventStatus::Cancelled;
        self.series
            .first()
            .map_or_else(|| self.occurrences.iter().all(cancelled), cancelled)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.series.iter().chain(&self.occurrences)
    }

    fn entries_mut(&mut self) -> impl Iterator<Item = &mut Entry> {
        self.series.iter_mut().chain(&mut self.occurrences)
    }

    fn move_to(&mut self, group: &Slug) {
        for entry in self.entries_mut() {
            entry.details.group = group.clone();
        }
    }

    fn drop_guest(&mut self, guest: &EmailAddress) {
        for entry in self.entries_mut() {
            entry
                .notice
                .attendees
                .retain(|other| !is_own(guest, &other.invitee.email));
        }
    }
}

fn entries(file: &[u8]) -> Result<Vec<Entry>, ApiError> {
    let file =
        ics::open(file).ok_or_else(|| ApiError::bad_request("the file is not a calendar file"))?;
    if let Some(method) = &file.method
        && !IMPORTED_METHODS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(method))
    {
        return Err(ApiError::bad_request(
            "the file is a reply or a cancellation, not an invitation",
        ));
    }
    file.events
        .into_iter()
        .map(|event| {
            let notice = event?;
            let details = notice.details.clone()?;
            Some(Entry { notice, details })
        })
        .collect::<Option<_>>()
        .ok_or_else(|| ApiError::bad_request("the file holds an event that cannot be read"))
}

fn read(file: &[u8]) -> Result<(Invitation, Notice), ApiError> {
    let entries = entries(file)?;
    if entries
        .windows(2)
        .any(|pair| pair[0].notice.uid != pair[1].notice.uid)
    {
        return Err(ApiError::bad_request("the file holds more than one event"));
    }
    let has_guests = entries
        .iter()
        .any(|entry| !entry.notice.attendees.is_empty());
    let (series, occurrences) = entries
        .into_iter()
        .partition(|entry| entry.notice.occurrence.is_none());
    let invitation = Invitation {
        series,
        occurrences,
    };
    let Some(lead) = invitation.lead() else {
        return Err(ApiError::bad_request("the file holds no event"));
    };
    if invitation.is_cancelled() {
        return Err(ApiError::bad_request("the event is cancelled"));
    }
    if has_guests && lead.notice.organizer.is_none() {
        return Err(ApiError::bad_request(
            "the event lists guests but no organizer",
        ));
    }
    let lead = lead.notice.clone();
    Ok((invitation, lead))
}

fn organized_by(
    host: &Host<'_>,
    invitation: &Invitation,
    lead: &Notice,
    known: &[Event],
) -> Result<Option<Attendee>, ApiError> {
    let others = |organizer: &&Attendee| !is_own(&host.me.address, &organizer.invitee.email);
    let named = lead.organizer.as_ref();
    let Some(event) = known.first() else {
        return Ok(Some(
            named
                .filter(others)
                .cloned()
                .unwrap_or_else(|| host.organizer()),
        ));
    };
    let Some(organizer) = event.organizer.as_ref().filter(others) else {
        return Ok(None);
    };
    if named.is_some_and(|named| {
        named
            .invitee
            .email
            .is_same_mailbox(&organizer.invitee.email)
    }) {
        return Ok(named.cloned());
    }
    if invitation
        .entries()
        .any(|entry| is_news(&entry.notice, known))
    {
        return Err(ApiError::conflict(
            ErrorCode::OtherOrganizer,
            "the calendar holds this event from another organizer",
        ));
    }
    Ok(None)
}

async fn place(
    arrival: &Arrival<'_>,
    invitation: &Invitation,
    organizer: &Attendee,
) -> Result<bool, ApiError> {
    let beside: Vec<Notice> = invitation
        .occurrences
        .iter()
        .map(|entry| entry.notice.clone())
        .collect();
    let mut placed = false;
    for entry in invitation.entries() {
        let Entry { notice, details } = entry;
        let known = arrival.store.with_uid(arrival.account, &notice.uid).await?;
        if !is_news(notice, &known) {
            continue;
        }
        let beside: &[Notice] = if notice.occurrence.is_none() {
            &beside
        } else {
            &[]
        };
        arrival
            .place(notice, details, organizer, &known, beside)
            .await?;
        placed = true;
    }
    Ok(placed)
}

#[utoipa::path(
    post,
    path = "/v2/calendar/events/import",
    params(ImportParams),
    request_body(content = String, content_type = "text/calendar"),
    responses(
        (status = 200, description = "The event of the calendar file, with its organizer, guests and UID, and whether it was added, updated or already there; nobody is emailed, and group places a new event only", body = ImportedEvent),
        (status = 400, description = "The file cannot be read, holds no event or more than one, is a reply or a cancellation, or lists guests but no organizer", body = ErrorBody),
        (status = 404, description = "No group has that slug", body = ErrorBody),
        (status = 409, description = "The calendar holds the event from another organizer", body = ErrorBody),
        (status = 413, description = "The file is over 1 MB", body = ErrorBody),
    ),
    security(("account" = [])),
    tag = "calendar"
)]
pub async fn import_event(
    State(gateway): State<Arc<Gateway>>,
    State(store): State<Arc<dyn Calendar>>,
    Account(account): Account,
    Params(params): Params<ImportParams>,
    RawBody(file): RawBody,
) -> Result<Json<ImportedEvent>, ApiError> {
    let (mut invitation, lead) = read(&file)?;
    let host = Host::new(&gateway, store.as_ref(), &account).await?;
    let known = store.with_uid(&account, &lead.uid).await?;
    if let Some(group) = params.group.as_ref().filter(|_| known.is_empty()) {
        host.group_exists(group).await?;
    }
    let organizer = organized_by(&host, &invitation, &lead, &known)?;
    let placed = if let Some(organizer) = organizer {
        let arrival = Arrival {
            gateway: &gateway,
            store: store.as_ref(),
            account: &account,
            me: host.me.address.clone(),
        };
        if let Some(group) = &params.group {
            invitation.move_to(group);
        }
        if is_own(&arrival.me, &organizer.invitee.email) {
            invitation.drop_guest(&arrival.me);
        }
        place(&arrival, &invitation, &organizer).await?
    } else {
        false
    };
    let outcome = match (placed, known.is_empty()) {
        (true, true) => ImportOutcome::Added,
        (true, false) => ImportOutcome::Updated,
        (false, _) => ImportOutcome::Unchanged,
    };
    let held = store.with_uid(&account, &lead.uid).await?;
    let event = held
        .iter()
        .find(|event| is_master(event))
        .or_else(|| named(&held, &lead))
        .or_else(|| held.first())
        .cloned()
        .ok_or(CalendarError::NotFound)?;
    tracing::info!(account = %account, event = %event.id, ?outcome, "a calendar file was imported");
    Ok(Json(ImportedEvent {
        event: EventView::from(event),
        outcome,
    }))
}

#[cfg(test)]
mod tests;
