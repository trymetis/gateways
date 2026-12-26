use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::{Timestamp, ToSpan};
use metis_gateway_contract::address::{EmailAddress, HeaderText, Mailbox};
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, Calendar, CalendarError, Event, EventDetails, EventDraft,
    EventGroup, EventPatch, EventStatus, EventTime, Invitee, Scheduling,
};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::slug::Slug;

use super::expand;
use super::ics::{self, Method, Part};
use crate::error::ApiError;
use crate::extract::parsed;
use crate::gateway::Gateway;
use crate::mail::{Invitation, Outgoing, deliver, new_message_id, sender};
use crate::token;

const MAX_RECIPIENTS: usize = 50;
const UNTITLED: &str = "(no title)";
const DAY: &str = "%a %-d %b %Y";
const HOUR: &str = "%H:%M";

pub fn is_own(me: &EmailAddress, address: &EmailAddress) -> bool {
    let local = address.local();
    let name = local.split_once('+').map_or(local, |(name, _)| name);
    name.eq_ignore_ascii_case(me.local()) && address.domain().eq_ignore_ascii_case(me.domain())
}

fn moment(draft: &EventDraft) -> Option<Timestamp> {
    let original = draft
        .details
        .series
        .as_ref()
        .map(|series| &series.original_start)
        .or(draft.scheduling.occurrence.as_ref())?;
    expand::instant(original).ok()
}

fn original(draft: &EventDraft) -> Option<EventTime> {
    draft
        .details
        .series
        .as_ref()
        .map(|series| series.original_start.clone())
}

#[derive(Debug, Clone)]
struct Letter<'a> {
    method: Method,
    to: Vec<Mailbox>,
    heading: &'static str,
    opening: Option<String>,
    parts: Vec<Part<'a>>,
}

#[derive(Debug)]
struct Guest {
    mailbox: Mailbox,
    before: Vec<usize>,
    after: Vec<usize>,
}

fn attends(me: &EmailAddress, draft: &EventDraft, guest: &EmailAddress) -> bool {
    draft.details.status != EventStatus::Cancelled
        && guests(me, draft).any(|known| known.invitee.email.is_same_mailbox(guest))
}

pub fn guests<'a>(
    me: &'a EmailAddress,
    draft: &'a EventDraft,
) -> impl Iterator<Item = &'a Attendee> {
    draft
        .attendees
        .iter()
        .filter(|guest| !is_own(me, &guest.invitee.email))
}

fn mailbox(invitee: &Invitee) -> Mailbox {
    Mailbox {
        address: invitee.email.clone(),
        name: invitee.name.as_deref().map(HeaderText::cleaned),
    }
}

fn invited(me: &EmailAddress, before: &[EventDraft], after: &[EventDraft]) -> Vec<Guest> {
    let mut found: BTreeMap<String, Mailbox> = BTreeMap::new();
    for draft in after.iter().chain(before) {
        for guest in guests(me, draft) {
            found
                .entry(guest.invitee.email.as_str().to_ascii_lowercase())
                .or_insert_with(|| mailbox(&guest.invitee));
        }
    }
    found
        .into_values()
        .map(|mailbox| {
            let listed = |drafts: &[EventDraft]| {
                (0..)
                    .zip(drafts)
                    .filter(|(_, draft)| attends(me, draft, &mailbox.address))
                    .map(|(index, _)| index)
                    .collect()
            };
            Guest {
                before: listed(before),
                after: listed(after),
                mailbox,
            }
        })
        .collect()
}

fn requested<'a>(drafts: &'a [EventDraft], wanted: &[usize], now: Timestamp) -> Vec<Part<'a>> {
    let chosen = |wanted_in: bool| {
        (0..)
            .zip(drafts)
            .filter(move |(index, _)| wanted.contains(index) == wanted_in)
            .map(|(_, draft)| draft)
    };
    chosen(true)
        .map(|draft| Part {
            draft,
            attendees: draft.attendees.clone(),
            sequence: draft.scheduling.sequence,
            status: draft.details.status,
            excluded: if moment(draft).is_none() {
                chosen(false).filter_map(original).collect()
            } else {
                Vec::new()
            },
            stamped_at: now,
        })
        .collect()
}

fn withdrawn<'a>(
    before: &'a [EventDraft],
    after: &[EventDraft],
    guest: &[usize],
    kept: &[usize],
    now: Timestamp,
) -> Vec<Part<'a>> {
    let kept: Vec<_> = kept
        .iter()
        .filter_map(|index| after.get(*index))
        .map(moment)
        .collect();
    let lost: Vec<&EventDraft> = guest
        .iter()
        .filter_map(|index| before.get(*index))
        .filter(|draft| !kept.contains(&moment(draft)))
        .collect();
    let whole = lost.iter().any(|draft| moment(draft).is_none());
    if kept.contains(&None) {
        return Vec::new();
    }
    lost.into_iter()
        .filter(|draft| !whole || moment(draft).is_none())
        .map(|draft| Part {
            draft,
            attendees: draft.attendees.clone(),
            sequence: draft.scheduling.sequence.saturating_add(1),
            status: EventStatus::Cancelled,
            excluded: Vec::new(),
            stamped_at: now,
        })
        .collect()
}

fn letters<'a>(
    me: &EmailAddress,
    before: &'a [EventDraft],
    after: &'a [EventDraft],
    now: Timestamp,
) -> Vec<Letter<'a>> {
    let mut alike: BTreeMap<(Vec<usize>, Vec<usize>), Vec<Mailbox>> = BTreeMap::new();
    for guest in invited(me, before, after) {
        alike
            .entry((guest.before, guest.after))
            .or_default()
            .push(guest.mailbox);
    }
    alike
        .into_iter()
        .flat_map(|((had, has), to)| {
            let withdrawal = Letter {
                method: Method::Cancel,
                to: to.clone(),
                heading: "Cancelled",
                opening: None,
                parts: withdrawn(before, after, &had, &has, now),
            };
            let request = Letter {
                method: Method::Request,
                to,
                heading: if had.is_empty() {
                    "Invitation"
                } else {
                    "Updated invitation"
                },
                opening: None,
                parts: requested(after, &has, now),
            };
            [withdrawal, request]
        })
        .filter(|letter| !letter.parts.is_empty())
        .collect()
}

fn title(details: &EventDetails) -> &str {
    if details.title.trim().is_empty() {
        UNTITLED
    } else {
        &details.title
    }
}

fn when(details: &EventDetails) -> Option<String> {
    match (&details.start, &details.end) {
        (EventTime::Date { date: first }, EventTime::Date { date: end }) => {
            let last = end.checked_sub(1.day()).ok()?.max(*first);
            let first_day = first.strftime(DAY);
            Some(if last == *first {
                first_day.to_string()
            } else {
                format!("{first_day} to {}", last.strftime(DAY))
            })
        }
        (EventTime::At(at), end) => {
            let zone = expand::zone(at.zone()).ok()?;
            let start = zone.to_datetime(expand::instant(&details.start).ok()?);
            let end = zone.to_datetime(expand::instant(end).ok()?);
            let until = if start.date() == end.date() {
                end.strftime(HOUR).to_string()
            } else {
                format!("{}, {}", end.strftime(DAY), end.strftime(HOUR))
            };
            Some(format!(
                "{}, {} to {until} ({})",
                start.strftime(DAY),
                start.strftime(HOUR),
                at.zone().map_or("UTC", |zone| zone.as_str())
            ))
        }
        (EventTime::Date { .. }, EventTime::At(_)) => None,
    }
}

fn person(invitee: &Invitee) -> String {
    invitee.name.as_ref().map_or_else(
        || invitee.email.to_string(),
        |name| format!("{name} <{}>", invitee.email),
    )
}

fn described(letter: &Letter<'_>) -> Option<String> {
    let draft = letter.parts.first()?.draft;
    let details = &draft.details;
    let mut lines: Vec<String> = letter.opening.iter().cloned().collect();
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines.push(title(details).to_owned());
    lines.extend(when(details).map(|when| format!("When: {when}")));
    if !details.recurrence.is_empty() {
        lines.push("This event repeats.".to_owned());
    }
    lines.extend(
        details
            .location
            .iter()
            .map(|place| format!("Where: {place}")),
    );
    let meeting = details
        .conference
        .as_ref()
        .and_then(|conference| conference.url.as_ref());
    lines.extend(meeting.map(|url| format!("Join: {url}")));
    lines.extend(
        draft
            .organizer
            .iter()
            .map(|organizer| format!("Organizer: {}", person(&organizer.invitee))),
    );
    if letter.method == Method::Request {
        let listed: Vec<_> = draft
            .attendees
            .iter()
            .map(|guest| person(&guest.invitee))
            .collect();
        lines.push(format!("Guests: {}", listed.join(", ")));
        if let Some(description) = &details.description {
            lines.extend([String::new(), description.clone()]);
        }
    }
    Some(lines.join("\n"))
}

fn is_moved(before: &EventDetails, after: &EventDetails) -> bool {
    let at = |time: &EventTime| {
        let whole_day = matches!(time, EventTime::Date { .. });
        (whole_day, expand::instant(time).ok())
    };
    let zone = |details: &EventDetails| match &details.start {
        EventTime::At(at) if !details.recurrence.is_empty() => at.zone().cloned(),
        _ => None,
    };
    at(&before.start) != at(&after.start)
        || at(&before.end) != at(&after.end)
        || before.recurrence != after.recurrence
        || zone(before) != zone(after)
}

fn is_changed(before: &EventDraft, after: &EventDraft) -> bool {
    let shown = |draft: &EventDraft| {
        let details = &draft.details;
        let invitees: Vec<Invitee> = draft
            .attendees
            .iter()
            .map(|guest| guest.invitee.clone())
            .collect();
        (
            details.title.clone(),
            details.description.clone(),
            details.location.clone(),
            details.conference.clone(),
            details.status,
            invitees,
        )
    };
    shown(before) != shown(after) || is_moved(&before.details, &after.details)
}

fn absent(from: &[Attendee], within: &[Attendee]) -> Vec<Attendee> {
    from.iter()
        .filter(|guest| {
            !within
                .iter()
                .any(|other| other.invitee.email.is_same_mailbox(&guest.invitee.email))
        })
        .cloned()
        .collect()
}

fn regrouped(mut draft: EventDraft, dropped: &[Attendee], joined: &[Attendee]) -> EventDraft {
    let kept = absent(&draft.attendees, dropped);
    if kept.len() < draft.attendees.len() {
        draft.scheduling.sequence = draft.scheduling.sequence.saturating_add(1);
    }
    draft.attendees = kept;
    let newcomers = absent(joined, &draft.attendees);
    draft.attendees.extend(newcomers);
    draft
}

pub struct Host<'a> {
    gateway: &'a Arc<Gateway>,
    store: &'a dyn Calendar,
    account: &'a AccountId,
    pub me: Mailbox,
}

impl<'a> Host<'a> {
    pub async fn new(
        gateway: &'a Arc<Gateway>,
        store: &'a dyn Calendar,
        account: &'a AccountId,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            gateway,
            store,
            account,
            me: sender(gateway, account).await?,
        })
    }

    pub fn organizer(&self) -> Attendee {
        Attendee {
            response: AttendeeResponse::Accepted,
            organizer: true,
            ..Attendee::from(Invitee {
                email: self.me.address.clone(),
                name: self.me.name.clone().map(String::from),
                optional: false,
            })
        }
    }

    pub fn scheduling(&self) -> Result<Scheduling, ApiError> {
        let id = token::new_id(self.gateway.platform.as_ref())?;
        Ok(Scheduling {
            uid: parsed("uid", &format!("{id}@{}", self.gateway.settings.domain))?,
            sequence: 0,
            stamped_at: None,
            occurrence: None,
        })
    }

    pub fn organizes(&self, draft: &EventDraft) -> bool {
        draft
            .organizer
            .as_ref()
            .is_none_or(|organizer| is_own(&self.me.address, &organizer.invitee.email))
    }

    pub fn own<'b>(&self, draft: &'b EventDraft) -> Option<&'b Attendee> {
        draft
            .attendees
            .iter()
            .find(|guest| is_own(&self.me.address, &guest.invitee.email))
    }

    pub async fn group_exists(&self, slug: &Slug) -> Result<(), ApiError> {
        if EventGroup::is_primary(slug) {
            return Ok(());
        }
        let groups = self.store.groups(self.account).await?;
        if groups.iter().any(|group| &group.slug == slug) {
            Ok(())
        } else {
            Err(CalendarError::GroupNotFound.into())
        }
    }

    pub async fn overrides(&self, event: &Event) -> Result<Vec<Event>, ApiError> {
        if event.details.series.is_some() || event.details.recurrence.is_empty() {
            return Ok(Vec::new());
        }
        let known = self
            .store
            .with_uid(self.account, &event.scheduling.uid)
            .await?;
        Ok(known
            .into_iter()
            .filter(|other| other.details.series.is_some())
            .collect())
    }

    async fn send(&self, letters: Vec<Letter<'_>>) -> Result<(), ApiError> {
        let Some(mail) = &self.gateway.mail else {
            return Ok(());
        };
        let now = self.gateway.platform.now();
        for letter in letters {
            let Some(draft) = letter.parts.first().map(|part| part.draft) else {
                continue;
            };
            let file = ics::write(letter.method, &letter.parts).map_err(super::expanded)?;
            let text = described(&letter);
            let subject = format!("{}: {}", letter.heading, title(&draft.details));
            for to in letter.to.chunks(MAX_RECIPIENTS) {
                let outgoing = Outgoing {
                    from: self.me.clone(),
                    to: to.to_vec(),
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    reply_to: Vec::new(),
                    subject: HeaderText::cleaned(&subject),
                    html: None,
                    text: text.clone(),
                    in_reply_to: None,
                    references: Vec::new(),
                    attachments: Vec::new(),
                    invitation: Some(Invitation {
                        method: letter.method.as_str(),
                        file: file.clone(),
                    }),
                    message_id: new_message_id(self.gateway)?,
                    date: now,
                };
                deliver(self.gateway, mail.as_ref(), self.account, &outgoing).await?;
            }
            tracing::info!(account = %self.account, method = letter.method.as_str(), guests = letter.to.len(), "an invitation was sent");
        }
        Ok(())
    }

    pub async fn announce(
        &self,
        before: &[EventDraft],
        after: &[EventDraft],
    ) -> Result<(), ApiError> {
        let letters = letters(&self.me.address, before, after, self.gateway.platform.now());
        if self.gateway.mail.is_some() && !letters.is_empty() {
            for draft in after {
                self.group_exists(&draft.details.group).await?;
            }
        }
        self.send(letters).await
    }

    pub async fn revise(
        &self,
        old: &EventDraft,
        overrides: &[EventDraft],
        patch: &mut EventPatch,
    ) -> Result<Vec<EventDraft>, ApiError> {
        let mut new = old.clone();
        new.apply(patch.clone());
        if !is_changed(old, &new) {
            return Ok(overrides.to_vec());
        }
        let me = &self.me.address;
        let is_cancelled = |draft: &EventDraft| draft.details.status == EventStatus::Cancelled;
        let moved = is_moved(&old.details, &new.details);
        let dropped = absent(&old.attendees, &new.attendees);
        let joined = absent(&new.attendees, &old.attendees);
        patch.revised = moved || !dropped.is_empty() || is_cancelled(old) != is_cancelled(&new);
        patch.reset_at = moved.then(|| self.gateway.platform.now());
        let mut new = old.clone();
        new.apply(patch.clone());
        let revised: Vec<EventDraft> = overrides
            .iter()
            .map(|draft| regrouped(draft.clone(), &dropped, &joined))
            .collect();
        let before: Vec<EventDraft> = std::iter::once(old).chain(overrides).cloned().collect();
        let after: Vec<EventDraft> = if is_cancelled(&new) {
            Vec::new()
        } else {
            std::iter::once(&new).chain(&revised).cloned().collect()
        };
        if guests(me, old).chain(guests(me, &new)).next().is_some() {
            self.announce(&before, &after).await?;
        }
        Ok(revised)
    }

    pub async fn answer(
        &self,
        draft: &EventDraft,
        response: AttendeeResponse,
    ) -> Result<(), ApiError> {
        let (Some(organizer), Some(own)) = (&draft.organizer, self.own(draft)) else {
            return Ok(());
        };
        if draft.details.status == EventStatus::Cancelled || own.response == response {
            return Ok(());
        }
        let (heading, verb) = match response {
            AttendeeResponse::Accepted => ("Accepted", "accepted"),
            AttendeeResponse::Declined => ("Declined", "declined"),
            AttendeeResponse::Tentative => ("Tentatively accepted", "tentatively accepted"),
            AttendeeResponse::NeedsAction => return Ok(()),
        };
        let name = self
            .me
            .name
            .as_ref()
            .map_or_else(|| self.me.address.as_str(), |name| name.as_str());
        self.send(vec![Letter {
            method: Method::Reply,
            to: vec![mailbox(&organizer.invitee)],
            heading,
            opening: Some(format!("{name} {verb} this invitation.")),
            parts: vec![Part {
                draft,
                attendees: vec![Attendee {
                    response,
                    ..own.clone()
                }],
                sequence: draft.scheduling.sequence,
                status: draft.details.status,
                excluded: Vec::new(),
                stamped_at: self.gateway.platform.now(),
            }],
        }])
        .await
    }
}

#[cfg(test)]
mod tests;
