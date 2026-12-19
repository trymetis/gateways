use std::collections::HashMap;

use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, CalendarError, CalendarTerm, DateTimeValue, Event, EventDetails,
    EventDraft, EventPatch, EventStatus, EventTime, Invitee, Reply, SeriesRef,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode;
use crate::sql::{Sql, first, json_list, search_failed};
use crate::statements::{After, Range};

const DATE_MARGIN: SignedDuration = SignedDuration::from_hours(14);

#[derive(Debug, Clone, Copy)]
pub struct SqlCalendar<'a> {
    pub(crate) sql: &'a Sql,
}

const fn status_name(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Confirmed => "confirmed",
        EventStatus::Tentative => "tentative",
        EventStatus::Cancelled => "cancelled",
    }
}

fn status_of(name: &str) -> Result<EventStatus, DatabaseError> {
    match name {
        "confirmed" => Ok(EventStatus::Confirmed),
        "tentative" => Ok(EventStatus::Tentative),
        "cancelled" => Ok(EventStatus::Cancelled),
        _ => Err(DatabaseError::Stored("an event status")),
    }
}

const fn response_name(response: AttendeeResponse) -> &'static str {
    match response {
        AttendeeResponse::NeedsAction => "needs_action",
        AttendeeResponse::Accepted => "accepted",
        AttendeeResponse::Declined => "declined",
        AttendeeResponse::Tentative => "tentative",
    }
}

fn response_of(name: &str) -> Result<AttendeeResponse, DatabaseError> {
    match name {
        "needs_action" => Ok(AttendeeResponse::NeedsAction),
        "accepted" => Ok(AttendeeResponse::Accepted),
        "declined" => Ok(AttendeeResponse::Declined),
        "tentative" => Ok(AttendeeResponse::Tentative),
        _ => Err(DatabaseError::Stored("an attendee response")),
    }
}

fn instant(time: &EventTime) -> Result<Timestamp, DatabaseError> {
    let bad = || DatabaseError::Stored("an event time");
    match time {
        EventTime::Date(date) => date
            .in_tz("UTC")
            .map(|zoned| zoned.timestamp())
            .map_err(|_| bad()),
        EventTime::At(at) => match at.value() {
            DateTimeValue::Instant(instant) => Ok(instant),
            DateTimeValue::Local(local) => {
                let zone = at.zone().ok_or_else(bad)?;
                local
                    .in_tz(zone.as_str())
                    .map(|zoned| zoned.timestamp())
                    .map_err(|_| bad())
            }
        },
    }
}

fn key(time: &EventTime, margin: SignedDuration) -> Result<i64, DatabaseError> {
    let at = instant(time)?;
    let widened = if matches!(time, EventTime::Date(_)) {
        at.saturating_add(margin).unwrap_or(at)
    } else {
        at
    };
    Ok(widened.as_microsecond())
}

fn stored<T: TryFrom<String>>(value: String, what: &'static str) -> Result<T, DatabaseError> {
    T::try_from(value).map_err(|_| DatabaseError::Stored(what))
}

fn attendee(row: &Row) -> Result<(String, Attendee), DatabaseError> {
    Ok((
        row.text(0)?,
        Attendee {
            invitee: Invitee {
                email: stored::<EmailAddress>(row.text(1)?, "an attendee address")?,
                name: row.optional_text(2)?,
                optional: row.boolean(3)?,
            },
            response: response_of(&row.text(4)?)?,
            organizer: row.boolean(5)?,
        },
    ))
}

fn event(row: &Row, people: Vec<Attendee>) -> Result<Event, DatabaseError> {
    let series = match (row.optional_text(2)?, row.optional_text(3)?) {
        (Some(series), Some(original)) => Some(SeriesRef {
            series: stored(series, "an event id")?,
            original_start: encode::event_time_from(&original)?,
        }),
        _ => None,
    };
    let (organizers, attendees): (Vec<Attendee>, Vec<Attendee>) =
        people.into_iter().partition(|person| person.organizer);
    Ok(Event {
        id: stored(row.text(1)?, "an event id")?,
        details: EventDetails {
            series,
            title: row.text(4)?,
            description: row.optional_text(5)?,
            location: row.optional_text(6)?,
            start: encode::event_time_from(&row.text(7)?)?,
            end: encode::event_time_from(&row.text(8)?)?,
            status: status_of(&row.text(9)?)?,
            recurrence: encode::recurrence_from(&row.text(10)?)?,
            conference: row
                .optional_text(11)?
                .map(|text| encode::conference_from(&text))
                .transpose()?,
        },
        organizer: organizers.into_iter().next(),
        attendees,
        created_at: row.timestamp(12)?,
        updated_at: row.timestamp(13)?,
    })
}

fn event_params(account: &AccountId, event: &Event) -> Result<Vec<Value>, DatabaseError> {
    let details = &event.details;
    let attendee_text = event
        .attendees
        .iter()
        .map(|person| person_text(&person.invitee))
        .collect::<Vec<_>>()
        .join(" ");
    let organizer_text = event
        .organizer
        .as_ref()
        .map_or_default(|person| person_text(&person.invitee));
    Ok(vec![
        Value::from(account.as_str()),
        Value::from(event.id.as_str()),
        Value::from(details.series.as_ref().map(|series| series.series.as_str())),
        Value::from(
            details
                .series
                .as_ref()
                .map(|series| encode::event_time(&series.original_start)),
        ),
        Value::from(
            details
                .series
                .as_ref()
                .map(|series| instant(&series.original_start).map(Timestamp::as_microsecond))
                .transpose()?,
        ),
        Value::from(details.title.as_str()),
        Value::from(details.description.clone()),
        Value::from(details.location.clone()),
        Value::from(encode::event_time(&details.start)),
        Value::from(encode::event_time(&details.end)),
        Value::from(key(&details.start, -DATE_MARGIN)?),
        Value::from(key(&details.end, DATE_MARGIN)?),
        Value::from(status_name(details.status)),
        Value::from(encode::recurrence(&details.recurrence)),
        Value::from(!details.recurrence.is_empty()),
        Value::from(details.conference.as_ref().map(encode::conference)),
        Value::from(event.created_at),
        Value::from(event.updated_at),
        Value::from(attendee_text),
        Value::from(organizer_text),
    ])
}

fn person_text(invitee: &Invitee) -> String {
    invitee.name.as_ref().map_or_else(
        || invitee.email.as_str().to_owned(),
        |name| format!("{name} {}", invitee.email.as_str()),
    )
}

fn attendee_statements(
    sql: &'static str,
    account: &AccountId,
    event: &Event,
) -> Result<Vec<Statement>, DatabaseError> {
    event
        .organizer
        .iter()
        .chain(&event.attendees)
        .enumerate()
        .map(|(index, person)| {
            Ok(Statement::new(
                sql,
                vec![
                    Value::from(account.as_str()),
                    Value::from(event.id.as_str()),
                    Value::from(
                        i64::try_from(index).map_err(|_| DatabaseError::Stored("a position"))?,
                    ),
                    Value::from(person.invitee.email.as_str()),
                    Value::from(person.invitee.name.clone()),
                    Value::from(person.invitee.optional),
                    Value::from(response_name(person.response)),
                    Value::from(person.organizer),
                ],
            ))
        })
        .collect()
}

fn invited(invitees: Vec<Invitee>) -> Vec<Attendee> {
    invitees
        .into_iter()
        .map(|invitee| Attendee {
            invitee,
            response: AttendeeResponse::NeedsAction,
            organizer: false,
        })
        .collect()
}

fn after(cursor: Option<&Cursor>) -> Option<After> {
    match cursor::start(cursor, 2) {
        Start::First => Some(After {
            key: i64::MIN,
            seq: -1,
        }),
        Start::After(parts) => Some(After {
            key: cursor::integer(parts.first()?)?,
            seq: cursor::integer(parts.get(1)?)?,
        }),
        Start::Unreadable => None,
    }
}

fn start_key(row: &Row) -> Result<Vec<String>, DatabaseError> {
    Ok(vec![
        row.integer(14)?.to_string(),
        row.integer(0)?.to_string(),
    ])
}

fn apply<T>(slot: &mut Option<T>, edit: Edit<T>) {
    match edit {
        Edit::Keep => {}
        Edit::Clear => *slot = None,
        Edit::Set(value) => *slot = Some(value),
    }
}

impl SqlCalendar<'_> {
    async fn people(
        &self,
        account: &AccountId,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<Attendee>>, DatabaseError> {
        let mut grouped: HashMap<String, Vec<Attendee>> = HashMap::new();
        if ids.is_empty() {
            return Ok(grouped);
        }
        for row in self
            .sql
            .query(
                self.sql.statements().calendar.attendees_of_many,
                vec![Value::from(account.as_str()), Value::from(json_list(ids))],
            )
            .await?
        {
            let (event, person) = attendee(&row)?;
            grouped.entry(event).or_default().push(person);
        }
        Ok(grouped)
    }

    async fn events(&self, account: &AccountId, rows: &[Row]) -> Result<Vec<Event>, DatabaseError> {
        let ids: Vec<String> = rows
            .iter()
            .map(|row| row.text(1))
            .collect::<Result<_, _>>()?;
        let mut people = self.people(account, &ids).await?;
        rows.iter()
            .map(|row| {
                let id = row.text(1)?;
                event(row, people.remove(&id).unwrap_or_default())
            })
            .collect()
    }

    async fn paged(
        &self,
        account: &AccountId,
        rows: Vec<Row>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let wanted = usize::from(limit.get());
        let next_key = rows
            .get(wanted.saturating_sub(1))
            .map(start_key)
            .transpose()?;
        let more = rows.len() > wanted;
        let kept: Vec<Row> = rows.into_iter().take(wanted).collect();
        let items = self.events(account, &kept).await?;
        Ok(Page {
            items,
            next: if more {
                next_key.and_then(|key| cursor::encode(&key))
            } else {
                None
            },
        })
    }

    pub async fn list(
        &self,
        account: &AccountId,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.list,
                vec![
                    Value::from(account.as_str()),
                    Value::from(from),
                    Value::from(to),
                    Value::from(after.key),
                    Value::from(after.seq),
                    Value::from(i64::from(limit.get()) + 1),
                ],
            )
            .await?;
        self.paged(account, rows, limit).await
    }

    pub async fn get(&self, account: &AccountId, id: &EventId) -> Result<Event, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.get,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        let row = first(rows).ok_or(CalendarError::NotFound)?;
        self.events(account, &[row])
            .await?
            .into_iter()
            .next()
            .ok_or(CalendarError::NotFound)
    }

    pub async fn override_of(
        &self,
        account: &AccountId,
        series: &EventId,
        original_start: &EventTime,
    ) -> Result<Option<Event>, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.override_of,
                vec![
                    Value::from(account.as_str()),
                    Value::from(series.as_str()),
                    Value::from(encode::event_time(original_start)),
                ],
            )
            .await?;
        Ok(self.events(account, &rows).await?.into_iter().next())
    }

    async fn write(
        &self,
        account: &AccountId,
        event: &Event,
        sql: &'static str,
        replace: bool,
    ) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let mut batch = vec![Statement::new(sql, event_params(account, event)?)];
        if replace {
            batch.push(Statement::new(
                statements.delete_attendees,
                vec![
                    Value::from(account.as_str()),
                    Value::from(event.id.as_str()),
                ],
            ));
        }
        batch.extend(attendee_statements(
            statements.insert_attendee,
            account,
            event,
        )?);
        self.sql.batch(batch).await?;
        Ok(())
    }

    pub async fn create(
        &self,
        account: &AccountId,
        id: &EventId,
        draft: EventDraft,
        now: Timestamp,
    ) -> Result<Event, CalendarError> {
        let created = Event {
            id: id.clone(),
            details: draft.details,
            organizer: None,
            attendees: invited(draft.invitees),
            created_at: now,
            updated_at: now,
        };
        self.write(
            account,
            &created,
            self.sql.statements().calendar.insert,
            false,
        )
        .await?;
        Ok(created)
    }

    pub async fn update(
        &self,
        account: &AccountId,
        id: &EventId,
        patch: EventPatch,
        now: Timestamp,
    ) -> Result<Event, CalendarError> {
        let mut event = self.get(account, id).await?;
        let details = &mut event.details;
        if let Some(title) = patch.title {
            details.title = title;
        }
        apply(&mut details.description, patch.description);
        apply(&mut details.location, patch.location);
        apply(&mut details.conference, patch.conference);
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
            let mut kept: Vec<Attendee> = Vec::new();
            for invitee in invitees {
                let response = event
                    .attendees
                    .iter()
                    .find(|known| known.invitee.email == invitee.email)
                    .map_or(AttendeeResponse::NeedsAction, |known| known.response);
                kept.push(Attendee {
                    invitee,
                    response,
                    organizer: false,
                });
            }
            event.attendees = kept;
        }
        event.updated_at = now;
        self.write(account, &event, self.sql.statements().calendar.update, true)
            .await?;
        Ok(event)
    }

    pub async fn delete(&self, account: &AccountId, id: &EventId) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let params = vec![Value::from(account.as_str()), Value::from(id.as_str())];
        let changed = self
            .sql
            .batch(vec![
                Statement::new(statements.delete_series_attendees, params.clone()),
                Statement::new(statements.delete_series, params),
            ])
            .await?;
        if changed.get(1).copied().unwrap_or(0) == 0 {
            return Err(CalendarError::NotFound);
        }
        Ok(())
    }

    pub async fn respond(
        &self,
        account: &AccountId,
        id: &EventId,
        attendee_email: &EmailAddress,
        reply: Reply,
        now: Timestamp,
    ) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let response = match reply {
            Reply::Accepted => AttendeeResponse::Accepted,
            Reply::Declined => AttendeeResponse::Declined,
            Reply::Tentative => AttendeeResponse::Tentative,
        };
        let changed = self
            .sql
            .batch(vec![
                Statement::new(
                    statements.respond,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(attendee_email.as_str()),
                        Value::from(response_name(response)),
                    ],
                ),
                Statement::new(
                    statements.touch,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(now),
                        Value::from(attendee_email.as_str()),
                    ],
                ),
            ])
            .await?;
        if changed.first().copied().unwrap_or(0) > 0 {
            return Ok(());
        }
        self.get(account, id).await?;
        Err(CalendarError::NotInvited)
    }

    pub async fn search(
        &self,
        account: &AccountId,
        query: &SearchQuery<CalendarTerm>,
        from: Timestamp,
        to: Timestamp,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let statement = (self.sql.statements().search.calendar)(
            query,
            account.as_str(),
            Range {
                from: from.as_microsecond(),
                to: to.as_microsecond(),
            },
            after,
            i64::from(limit.get()) + 1,
        )
        .map_err(search_failed)?;
        let rows = self.sql.query_statement(statement).await?;
        self.paged(account, rows, limit).await
    }

    pub async fn purge(&self, account: &AccountId) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        self.sql
            .batch(vec![
                Statement::new(
                    statements.purge_attendees,
                    vec![Value::from(account.as_str())],
                ),
                Statement::new(statements.purge, vec![Value::from(account.as_str())]),
            ])
            .await?;
        Ok(())
    }
}
