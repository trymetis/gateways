use std::sync::Arc;

use jiff::Timestamp;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, Calendar, Event, EventDetails, EventDraft, EventStatus, EventTime,
    Reply, Scheduling, SeriesRef,
};
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::mail::ParsedMail;

use super::ics::{self, Method, Notice};
use super::invite::is_own;
use super::{Move, created, expand, original_of, override_draft, record, updated};
use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::mail::sender;

const CALENDAR_TYPES: [&str; 2] = ["text/calendar", "application/ics"];

pub struct Arrival<'a> {
    pub gateway: &'a Arc<Gateway>,
    pub store: &'a dyn Calendar,
    pub account: &'a AccountId,
    pub me: EmailAddress,
}

fn attached(mail: &ParsedMail) -> Option<(Method, Vec<Notice>)> {
    mail.attachments
        .iter()
        .filter(|file| {
            CALENDAR_TYPES
                .iter()
                .any(|kind| file.media_type.as_str().eq_ignore_ascii_case(kind))
        })
        .find_map(|file| ics::read(&file.bytes))
}

pub async fn receive(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    mail: &ParsedMail,
) -> Result<(), ApiError> {
    let (Some(store), Some((method, notices))) = (&gateway.calendar, attached(mail)) else {
        return Ok(());
    };
    let arrival = Arrival {
        gateway,
        store: store.as_ref(),
        account,
        me: sender(gateway, account).await?.address,
    };
    let from = &mail.head.from.address;
    let (series, occurrences): (Vec<_>, Vec<_>) = notices
        .into_iter()
        .partition(|notice| notice.occurrence.is_none());
    for notice in &series {
        arrival.take(from, method, notice, &occurrences).await?;
    }
    for notice in &occurrences {
        arrival.take(from, method, notice, &[]).await?;
    }
    Ok(())
}

pub const fn is_master(event: &Event) -> bool {
    event.details.series.is_none() && event.scheduling.occurrence.is_none()
}

fn original(event: &Event) -> Option<&EventTime> {
    event
        .details
        .series
        .as_ref()
        .map(|series| &series.original_start)
        .or(event.scheduling.occurrence.as_ref())
}

fn is_at(event: &Event, occurrence: &EventTime) -> bool {
    original(event).is_some_and(|original| {
        matches!(
            (original_of(original), original_of(occurrence)),
            (Ok(one), Ok(other)) if one == other
        )
    })
}

pub fn named<'a>(known: &'a [Event], notice: &Notice) -> Option<&'a Event> {
    known.iter().find(|event| {
        notice
            .occurrence
            .as_ref()
            .map_or_else(|| is_master(event), |occurrence| is_at(event, occurrence))
    })
}

fn is_newer(notice: &Notice, known: &Scheduling) -> bool {
    notice.sequence > known.sequence
        || (notice.sequence == known.sequence
            && match (notice.stamped_at, known.stamped_at) {
                (Some(stamp), Some(known)) => stamp > known,
                (_, None) => true,
                (None, Some(_)) => false,
            })
}

fn is_current(occurrence: &Notice, series: &Scheduling) -> bool {
    occurrence.sequence >= series.sequence || occurrence.stamped_at >= series.stamped_at
}

pub fn is_news(notice: &Notice, known: &[Event]) -> bool {
    let series = known.iter().find(|event| is_master(event));
    match (named(known, notice), series) {
        (Some(current), _) => is_newer(notice, &current.scheduling),
        (None, Some(series)) => is_current(notice, &series.scheduling),
        (None, None) => true,
    }
}

impl Arrival<'_> {
    async fn take(
        &self,
        from: &EmailAddress,
        method: Method,
        notice: &Notice,
        beside: &[Notice],
    ) -> Result<(), ApiError> {
        let known = self.store.with_uid(self.account, &notice.uid).await?;
        let organizer = known.first().map(|event| {
            event
                .organizer
                .as_ref()
                .map_or(&self.me, |organizer| &organizer.invitee.email)
        });
        let mine = organizer.is_some_and(|organizer| is_own(&self.me, organizer));
        let theirs = organizer.is_some_and(|organizer| organizer.is_same_mailbox(from));
        match method {
            Method::Reply if mine => self.answered(from, notice, &known).await,
            Method::Cancel if theirs && !mine => self.cancelled(notice, &known).await,
            Method::Request if known.is_empty() || (theirs && !mine) => {
                self.requested(notice, &known, beside).await
            }
            Method::Request | Method::Reply | Method::Cancel => {
                tracing::debug!(account = %self.account, method = method.as_str(), "a calendar file changes nothing here");
                Ok(())
            }
        }
    }

    async fn keep(&self, known: Option<&Event>, draft: EventDraft) -> Result<(), ApiError> {
        let change = if let Some(known) = known {
            let previous = known.details.group.clone();
            let id = known.id.clone();
            self.store.replace(self.account, &id, draft.clone()).await?;
            updated(
                &Event::new(id, draft, known.created_at, known.updated_at),
                previous,
            )
        } else {
            created(&self.store.create(self.account, draft).await?)
        };
        self.record(change).await
    }

    async fn record(&self, change: (EventId, Move)) -> Result<(), ApiError> {
        record(self.gateway, self.account, vec![change]).await
    }

    fn attendees(&self, notice: &Notice, known: Option<&Event>) -> Vec<Attendee> {
        let answered = known
            .filter(|known| known.scheduling.sequence == notice.sequence)
            .and_then(|known| {
                known
                    .attendees
                    .iter()
                    .find(|guest| is_own(&self.me, &guest.invitee.email))
            });
        notice
            .attendees
            .iter()
            .map(|guest| match answered {
                Some(own)
                    if guest.response == AttendeeResponse::NeedsAction
                        && is_own(&self.me, &guest.invitee.email) =>
                {
                    Attendee {
                        response: own.response,
                        response_at: own.response_at,
                        ..guest.clone()
                    }
                }
                _ => guest.clone(),
            })
            .collect()
    }

    async fn requested(
        &self,
        notice: &Notice,
        known: &[Event],
        beside: &[Notice],
    ) -> Result<(), ApiError> {
        let (Some(details), Some(organizer)) = (&notice.details, &notice.organizer) else {
            tracing::debug!(account = %self.account, "an invitation could not be read");
            return Ok(());
        };
        if is_own(&self.me, &organizer.invitee.email) || !is_news(notice, known) {
            return Ok(());
        }
        self.place(notice, details, organizer, known, beside).await
    }

    pub async fn place(
        &self,
        notice: &Notice,
        details: &EventDetails,
        organizer: &Attendee,
        known: &[Event],
        beside: &[Notice],
    ) -> Result<(), ApiError> {
        let series = known.iter().find(|event| is_master(event));
        let current = named(known, notice);
        let mut draft = EventDraft {
            details: details.clone(),
            organizer: Some(organizer.clone()),
            attendees: self.attendees(notice, current),
            scheduling: Scheduling {
                uid: notice.uid.clone(),
                sequence: notice.sequence,
                stamped_at: notice.stamped_at,
                occurrence: None,
            },
        };
        if let Some(near) = current.or(series) {
            draft.details.group = near.details.group.clone();
        }
        if let Some(occurrence) = &notice.occurrence {
            match series {
                Some(series) => {
                    draft.details.series = Some(SeriesRef {
                        series: series.id.clone(),
                        original_start: occurrence.clone(),
                    });
                }
                None => draft.scheduling.occurrence = Some(occurrence.clone()),
            }
            return self.keep(current, draft).await;
        }
        self.keep(current, draft).await?;
        self.settle(
            notice,
            series,
            known.iter().filter(|event| !is_master(event)),
            beside,
        )
        .await
    }

    async fn settle(
        &self,
        notice: &Notice,
        series: Option<&Event>,
        overrides: impl Iterator<Item = &Event> + Send,
        beside: &[Notice],
    ) -> Result<(), ApiError> {
        let moved = series.is_some_and(|series| notice.sequence > series.scheduling.sequence);
        let overrides: Vec<&Event> = overrides.collect();
        for event in overrides {
            let listed = beside.iter().any(|other| {
                other.uid == notice.uid
                    && other
                        .occurrence
                        .as_ref()
                        .is_some_and(|occurrence| is_at(event, occurrence))
            });
            if moved && !listed {
                self.store.delete(self.account, &event.id).await?;
                self.record(super::deleted(event)).await?;
            } else if let Some(occurrence) = &event.scheduling.occurrence {
                self.adopt(notice, event, occurrence).await?;
            }
        }
        Ok(())
    }

    async fn adopt(
        &self,
        notice: &Notice,
        event: &Event,
        occurrence: &EventTime,
    ) -> Result<(), ApiError> {
        let known = self.store.with_uid(self.account, &notice.uid).await?;
        let Some(series) = known.iter().find(|event| is_master(event)) else {
            return Ok(());
        };
        let mut draft = event.draft();
        draft.scheduling.occurrence = None;
        draft.details.group = series.details.group.clone();
        draft.details.series = Some(SeriesRef {
            series: series.id.clone(),
            original_start: occurrence.clone(),
        });
        self.keep(Some(event), draft).await
    }

    async fn cancelled(&self, notice: &Notice, known: &[Event]) -> Result<(), ApiError> {
        let targets: Vec<&Event> = known
            .iter()
            .filter(|event| {
                notice
                    .occurrence
                    .as_ref()
                    .is_none_or(|occurrence| is_at(event, occurrence))
            })
            .collect();
        let lead = targets
            .iter()
            .find(|event| is_master(event))
            .or_else(|| targets.first());
        if let Some(lead) = lead {
            if !is_newer(notice, &lead.scheduling) {
                return Ok(());
            }
            for event in targets {
                self.keep(Some(event), called_off(event.draft(), notice))
                    .await?;
            }
            return Ok(());
        }
        let (Some(series), Some(occurrence)) = (
            known.iter().find(|event| is_master(event)),
            &notice.occurrence,
        ) else {
            return Ok(());
        };
        if let Some(draft) = occurrence_of(series, occurrence) {
            self.keep(None, called_off(draft, notice)).await?;
        }
        Ok(())
    }

    async fn answered(
        &self,
        from: &EmailAddress,
        notice: &Notice,
        known: &[Event],
    ) -> Result<(), ApiError> {
        let now = self.gateway.platform.now();
        let at = notice.stamped_at.unwrap_or(now).min(now);
        let answer = notice
            .attendees
            .iter()
            .find(|guest| guest.invitee.email.is_same_mailbox(from))
            .and_then(|guest| reply_of(guest.response));
        let Some(reply) = answer else {
            return Ok(());
        };
        let series = known.iter().find(|event| is_master(event));
        if let Some(event) = named(known, notice) {
            if listens(&event.attendees, from, at) {
                self.settle_answer(from, event, reply, at).await?;
            }
            return Ok(());
        }
        let (Some(series), Some(occurrence)) = (series, &notice.occurrence) else {
            return Ok(());
        };
        let Some(draft) = occurrence_of(series, occurrence) else {
            return Ok(());
        };
        if listens(&draft.attendees, from, at) {
            let event = self.store.create(self.account, draft).await?;
            self.record(created(&event)).await?;
            self.settle_answer(from, &event, reply, at).await?;
        }
        Ok(())
    }

    async fn settle_answer(
        &self,
        from: &EmailAddress,
        event: &Event,
        reply: Reply,
        at: Timestamp,
    ) -> Result<(), ApiError> {
        self.store
            .respond(self.account, &event.id, from, reply, at)
            .await?;
        tracing::info!(account = %self.account, event = %event.id, "a guest's answer was recorded");
        self.record(updated(event, event.details.group.clone()))
            .await
    }
}

fn listens(attendees: &[Attendee], from: &EmailAddress, at: Timestamp) -> bool {
    attendees
        .iter()
        .find(|guest| guest.invitee.email.is_same_mailbox(from))
        .is_some_and(|guest| guest.response_at.is_none_or(|known| at > known))
}

const fn reply_of(response: AttendeeResponse) -> Option<Reply> {
    match response {
        AttendeeResponse::Accepted => Some(Reply::Accepted),
        AttendeeResponse::Declined => Some(Reply::Declined),
        AttendeeResponse::Tentative => Some(Reply::Tentative),
        AttendeeResponse::NeedsAction => None,
    }
}

fn occurrence_of(series: &Event, occurrence: &EventTime) -> Option<EventDraft> {
    let original = original_of(occurrence).ok()?;
    expand::occurrence_at(&series.details, original).ok()??;
    override_draft(series, original).ok()
}

fn called_off(mut draft: EventDraft, notice: &Notice) -> EventDraft {
    draft.details.status = EventStatus::Cancelled;
    draft.scheduling.sequence = notice.sequence.max(draft.scheduling.sequence);
    draft.scheduling.stamped_at = notice.stamped_at;
    draft
}

#[cfg(test)]
mod tests;
