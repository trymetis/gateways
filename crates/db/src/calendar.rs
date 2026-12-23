use std::collections::HashMap;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, CalendarError, CalendarLink, CalendarTerm, Color, DateTimeValue,
    Event, EventDetails, EventDraft, EventGroup, EventPatch, EventTime, EventUid, Invitee,
    LinkSecret, PRIMARY_GROUP, Reply, Scheduling, SeriesRef,
};
use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::id::{AccountId, EventId};
use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::page::{Cursor, Limit, Page};
use metis_gateway_contract::search::SearchQuery;
use metis_gateway_contract::slug::Slug;

use crate::cursor::{self, Start};
use crate::database::{DatabaseError, Row, Statement, Value};
use crate::encode::{self, name, parsed};
use crate::search;
use crate::sql::{Sql, first, json_list, search_failed};
use crate::statements::{After, Range};

const PRIMARY_NAME: &str = "Primary";
const DATE_MARGIN: SignedDuration = SignedDuration::from_hours(14);

#[derive(Debug, Clone, Copy)]
pub struct SqlCalendar<'a> {
    pub(crate) sql: &'a Sql,
}

fn instant(time: &EventTime) -> Result<Timestamp, DatabaseError> {
    let bad = || DatabaseError::Stored("an event time");
    match time {
        EventTime::Date(date) => date
            .to_zoned_datetime(TimeZone::UTC)
            .map(|zoned| zoned.timestamp())
            .map_err(|_| bad()),
        EventTime::At(at) => match at.value() {
            DateTimeValue::Instant(instant) => Ok(instant),
            DateTimeValue::Local(local) => {
                let zone = at.zone().ok_or_else(bad)?;
                local
                    .to_zoned_datetime(zone.zone().map_err(|_| bad())?)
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
            response: parsed(&row.text(4)?, "an attendee response")?,
            organizer: row.boolean(5)?,
            response_at: row.optional_timestamp(6)?,
        },
    ))
}

fn event(row: &Row, people: Vec<Attendee>) -> Result<Event, DatabaseError> {
    let original = row
        .optional_text(3)?
        .map(|original| encode::event_time_from(&original))
        .transpose()?;
    let (series, occurrence) = match (row.optional_text(2)?, original) {
        (Some(series), Some(original_start)) => (
            Some(SeriesRef {
                series: stored(series, "an event id")?,
                original_start,
            }),
            None,
        ),
        (_, original) => (None, original),
    };
    let (organizers, attendees): (Vec<Attendee>, Vec<Attendee>) =
        people.into_iter().partition(|person| person.organizer);
    Ok(Event {
        id: stored(row.text(1)?, "an event id")?,
        details: EventDetails {
            series,
            group: stored(
                row.optional_text(15)?
                    .unwrap_or_else(|| PRIMARY_GROUP.to_owned()),
                "a group slug",
            )?,
            title: row.text(4)?,
            description: row.optional_text(5)?,
            location: row.optional_text(6)?,
            start: encode::event_time_from(&row.text(7)?)?,
            end: encode::event_time_from(&row.text(8)?)?,
            status: parsed(&row.text(9)?, "an event status")?,
            recurrence: encode::recurrence_from(&row.text(10)?)?,
            conference: row
                .optional_text(11)?
                .map(|text| encode::conference_from(&text))
                .transpose()?,
        },
        organizer: organizers.into_iter().next(),
        attendees,
        scheduling: Scheduling {
            uid: stored(row.text(16)?, "an event's shared id")?,
            sequence: u32::try_from(row.integer(17)?)
                .map_err(|_| DatabaseError::Stored("an event's sequence"))?,
            stamped_at: row.optional_timestamp(18)?,
            occurrence,
        },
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
    let original = details
        .series
        .as_ref()
        .map(|series| &series.original_start)
        .or(event.scheduling.occurrence.as_ref());
    Ok(vec![
        Value::from(account.as_str()),
        Value::from(event.id.as_str()),
        Value::from(details.series.as_ref().map(|series| series.series.as_str())),
        Value::from(original.map(encode::event_time)),
        Value::from(
            original
                .map(|time| instant(time).map(Timestamp::as_microsecond))
                .transpose()?,
        ),
        Value::from(details.title.as_str()),
        Value::from(details.description.clone()),
        Value::from(details.location.clone()),
        Value::from(encode::event_time(&details.start)),
        Value::from(encode::event_time(&details.end)),
        Value::from(key(&details.start, -DATE_MARGIN)?),
        Value::from(key(&details.end, DATE_MARGIN)?),
        Value::from(name(details.status)),
        Value::from(encode::recurrence(&details.recurrence)),
        Value::from(!details.recurrence.is_empty()),
        Value::from(details.conference.as_ref().map(encode::conference)),
        Value::from(event.created_at),
        Value::from(event.updated_at),
        Value::from(attendee_text),
        Value::from(organizer_text),
        Value::from(
            Some(&details.group)
                .filter(|slug| !EventGroup::is_primary(slug))
                .map(Slug::as_str),
        ),
        Value::from(event.scheduling.uid.as_str()),
        Value::from(i64::from(event.scheduling.sequence)),
        Value::from(event.scheduling.stamped_at),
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
                    Value::from(name(person.response)),
                    Value::from(person.organizer),
                    Value::from(person.response_at),
                ],
            ))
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

fn group(row: &Row) -> Result<EventGroup, DatabaseError> {
    Ok(EventGroup {
        slug: stored(row.text(0)?, "a group slug")?,
        name: stored(row.text(1)?, "a group name")?,
        color: row
            .optional_text(2)?
            .map(|color| stored(color, "a color"))
            .transpose()?,
    })
}

fn primary() -> Result<EventGroup, DatabaseError> {
    Ok(EventGroup {
        slug: stored(PRIMARY_GROUP.to_owned(), "a group slug")?,
        name: stored(PRIMARY_NAME.to_owned(), "a group name")?,
        color: None,
    })
}

fn link_group(row: &Row, index: usize) -> Result<Option<Slug>, DatabaseError> {
    row.optional_text(index)?
        .map(|slug| stored(slug, "a group slug"))
        .transpose()
}

fn link_params(account: &AccountId, link: &CalendarLink) -> Vec<Value> {
    vec![
        Value::from(account.as_str()),
        Value::from(link.group.as_ref().map_or("", Slug::as_str)),
        Value::from(link.secret.expose()),
    ]
}

fn taken(error: DatabaseError) -> CalendarError {
    match error {
        DatabaseError::Unique => CalendarError::GroupTaken,
        error => error.into(),
    }
}

impl SqlCalendar<'_> {
    async fn group(&self, account: &AccountId, slug: &Slug) -> Result<EventGroup, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.group,
                vec![Value::from(account.as_str()), Value::from(slug.as_str())],
            )
            .await?;
        match first(rows) {
            Some(row) => Ok(group(&row)?),
            None if EventGroup::is_primary(slug) => Ok(primary()?),
            None => Err(CalendarError::GroupNotFound),
        }
    }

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

    pub async fn every(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
        cursor: Option<Cursor>,
        limit: Limit,
    ) -> Result<Page<Event>, CalendarError> {
        let Some(after) = after(cursor.as_ref()) else {
            return Ok(cursor::empty());
        };
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.every,
                vec![
                    Value::from(account.as_str()),
                    Value::from(after.seq),
                    Value::from(group.map_or("", Slug::as_str)),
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
                    Value::from(instant(original_start)?),
                ],
            )
            .await?;
        Ok(self.events(account, &rows).await?.into_iter().next())
    }

    pub async fn overrides(
        &self,
        account: &AccountId,
        series: &[EventId],
    ) -> Result<Vec<SeriesRef>, CalendarError> {
        if series.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = series.iter().map(EventId::as_str).collect();
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.overrides,
                vec![Value::from(account.as_str()), Value::from(json_list(&ids))],
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                Ok(SeriesRef {
                    series: stored(row.text(0)?, "an event id")?,
                    original_start: encode::event_time_from(&row.text(1)?)?,
                })
            })
            .collect::<Result<_, DatabaseError>>()?)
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
        if replace {
            batch.push(Statement::new(
                statements.move_overrides,
                vec![
                    Value::from(account.as_str()),
                    Value::from(event.id.as_str()),
                ],
            ));
        }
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
        self.group(account, &draft.details.group).await?;
        let created = Event::new(id.clone(), draft, now, now);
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
        let event = self.get(account, id).await?;
        let mut draft = event.draft();
        draft.apply(patch);
        self.group(account, &draft.details.group).await?;
        let updated = Event::new(event.id, draft, event.created_at, now);
        self.write(
            account,
            &updated,
            self.sql.statements().calendar.update,
            true,
        )
        .await?;
        Ok(updated)
    }

    pub async fn replace(
        &self,
        account: &AccountId,
        id: &EventId,
        draft: EventDraft,
        now: Timestamp,
    ) -> Result<(), CalendarError> {
        let known = self.get(account, id).await?;
        let replaced = Event::new(known.id, draft, known.created_at, now);
        self.write(
            account,
            &replaced,
            self.sql.statements().calendar.update,
            true,
        )
        .await
    }

    pub async fn with_uid(
        &self,
        account: &AccountId,
        uid: &EventUid,
    ) -> Result<Vec<Event>, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.with_uid,
                vec![Value::from(account.as_str()), Value::from(uid.as_str())],
            )
            .await?;
        Ok(self.events(account, &rows).await?)
    }

    pub async fn delete(&self, account: &AccountId, id: &EventId) -> Result<(), CalendarError> {
        let deleted = self
            .sql
            .execute(
                self.sql.statements().calendar.delete_event,
                vec![Value::from(account.as_str()), Value::from(id.as_str())],
            )
            .await?;
        if deleted == 0 {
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
        at: Timestamp,
        now: Timestamp,
    ) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let changed = self
            .sql
            .batch(vec![
                Statement::new(
                    statements.respond,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(id.as_str()),
                        Value::from(attendee_email.as_str()),
                        Value::from(name(AttendeeResponse::from(reply))),
                        Value::from(at),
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
        let plan = search::calendar(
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
        let statement = (self.sql.statements().search)(&plan);
        let rows = self.sql.query_statement(statement).await?;
        self.paged(account, rows, limit).await
    }

    pub async fn groups(&self, account: &AccountId) -> Result<Vec<EventGroup>, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.groups,
                vec![Value::from(account.as_str())],
            )
            .await?;
        let (mut groups, others) = rows
            .iter()
            .map(group)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .partition::<Vec<_>, _>(|group| EventGroup::is_primary(&group.slug));
        if groups.is_empty() {
            groups.push(primary()?);
        }
        groups.extend(others);
        Ok(groups)
    }

    async fn write_group(
        &self,
        sql: &'static str,
        account: &AccountId,
        group: &EventGroup,
    ) -> Result<u64, CalendarError> {
        self.sql
            .execute(
                sql,
                vec![
                    Value::from(account.as_str()),
                    Value::from(group.slug.as_str()),
                    Value::from(group.name.as_str()),
                    Value::from(group.color.as_ref().map(Color::as_str)),
                ],
            )
            .await
            .map_err(taken)
    }

    pub async fn create_group(
        &self,
        account: &AccountId,
        group: EventGroup,
    ) -> Result<(), CalendarError> {
        if EventGroup::is_primary(&group.slug) {
            return Err(CalendarError::GroupTaken);
        }
        let sql = self.sql.statements().calendar.insert_group;
        self.write_group(sql, account, &group).await?;
        Ok(())
    }

    pub async fn update_group(
        &self,
        account: &AccountId,
        slug: &Slug,
        name: Option<ShortName>,
        color: Edit<Color>,
    ) -> Result<EventGroup, CalendarError> {
        let mut updated = self.group(account, slug).await?;
        if let Some(name) = name {
            updated.name = name;
        }
        apply(&mut updated.color, color);
        let statements = &self.sql.statements().calendar;
        let sql = if EventGroup::is_primary(slug) {
            statements.write_primary
        } else {
            statements.update_group
        };
        if self.write_group(sql, account, &updated).await? == 0 {
            return Err(CalendarError::GroupNotFound);
        }
        Ok(updated)
    }

    pub async fn delete_group(
        &self,
        account: &AccountId,
        slug: &Slug,
        now: Timestamp,
    ) -> Result<Vec<EventId>, CalendarError> {
        if EventGroup::is_primary(slug) {
            return Err(CalendarError::PrimaryGroup);
        }
        let statements = &self.sql.statements().calendar;
        let group = || vec![Value::from(account.as_str()), Value::from(slug.as_str())];
        let events = self
            .sql
            .query(statements.group_events, group())
            .await?
            .iter()
            .map(|row| stored(row.text(0)?, "an event id"))
            .collect::<Result<_, DatabaseError>>()?;
        let mut clearing = group();
        clearing.push(Value::from(now));
        let changed = self
            .sql
            .batch(vec![
                Statement::new(statements.clear_group, clearing),
                Statement::new(statements.delete_group, group()),
            ])
            .await?;
        if changed.last().copied().unwrap_or(0) == 0 {
            return Err(CalendarError::GroupNotFound);
        }
        Ok(events)
    }

    pub async fn links(&self, account: &AccountId) -> Result<Vec<CalendarLink>, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.links,
                vec![Value::from(account.as_str())],
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                Ok(CalendarLink {
                    group: link_group(row, 0)?,
                    secret: stored(row.text(1)?, "a calendar link")?,
                })
            })
            .collect::<Result<_, DatabaseError>>()?)
    }

    pub async fn linked(
        &self,
        secret: &LinkSecret,
    ) -> Result<Option<(AccountId, Option<Slug>)>, CalendarError> {
        let rows = self
            .sql
            .query(
                self.sql.statements().calendar.linked,
                vec![Value::from(secret.expose())],
            )
            .await?;
        Ok(first(rows)
            .map(|row| {
                let account = stored(row.text(0)?, "an account id")?;
                Ok::<_, DatabaseError>((account, link_group(&row, 1)?))
            })
            .transpose()?)
    }

    pub async fn create_link(
        &self,
        account: &AccountId,
        link: &CalendarLink,
    ) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let mut batch = Vec::new();
        if let Some(slug) = &link.group {
            let group = self.group(account, slug).await?;
            if EventGroup::is_primary(slug) {
                batch.push(Statement::new(
                    statements.keep_primary,
                    vec![
                        Value::from(account.as_str()),
                        Value::from(slug.as_str()),
                        Value::from(group.name.as_str()),
                    ],
                ));
            }
        }
        batch.push(Statement::new(
            statements.insert_link,
            link_params(account, link),
        ));
        self.sql.batch(batch).await.map_err(|error| match error {
            DatabaseError::Unique => CalendarError::LinkExists,
            DatabaseError::Reference => CalendarError::GroupNotFound,
            error => error.into(),
        })?;
        Ok(())
    }

    async fn change_link(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
        sql: &'static str,
        params: Vec<Value>,
    ) -> Result<(), CalendarError> {
        if self.sql.execute(sql, params).await? > 0 {
            return Ok(());
        }
        if let Some(slug) = group {
            self.group(account, slug).await?;
        }
        Err(CalendarError::NoLink)
    }

    pub async fn reset_link(
        &self,
        account: &AccountId,
        link: &CalendarLink,
    ) -> Result<(), CalendarError> {
        let sql = self.sql.statements().calendar.reset_link;
        let params = link_params(account, link);
        self.change_link(account, link.group.as_ref(), sql, params)
            .await
    }

    pub async fn delete_link(
        &self,
        account: &AccountId,
        group: Option<&Slug>,
    ) -> Result<(), CalendarError> {
        let sql = self.sql.statements().calendar.delete_link;
        let params = vec![
            Value::from(account.as_str()),
            Value::from(group.map_or("", Slug::as_str)),
        ];
        self.change_link(account, group, sql, params).await
    }

    pub async fn purge(&self, account: &AccountId) -> Result<(), CalendarError> {
        let statements = &self.sql.statements().calendar;
        let batch = [
            statements.purge_links,
            statements.purge,
            statements.purge_groups,
        ]
        .map(|sql| Statement::new(sql, vec![Value::from(account.as_str())]));
        self.sql.batch(batch.to_vec()).await?;
        Ok(())
    }
}
