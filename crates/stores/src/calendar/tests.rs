use std::sync::atomic::{AtomicU64, Ordering};

use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, DateTimeAt, DateTimeValue, EventDetails, EventStatus, Invitee,
    Scheduling,
};

use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::search::parse_search;

use super::*;
use crate::test_store::{TestStore, account, id};

static FIRINGS: AtomicU64 = AtomicU64::new(1);

fn at(value: &str, zone: Option<&str>) -> EventTime {
    let value = value.parse().map_or_else(
        |_| DateTimeValue::Local(value.parse().unwrap()),
        DateTimeValue::Instant,
    );
    EventTime::At(DateTimeAt::new(value, zone.map(id)).unwrap())
}

fn firing(series: Option<SeriesRef>) -> EventDraft {
    EventDraft {
        details: EventDetails {
            series,
            group: id("primary"),
            title: "Kiln firing".to_owned(),
            description: None,
            location: None,
            start: at("2026-03-04T09:30:00Z", None),
            end: at("2026-03-04T10:30:00Z", None),
            status: EventStatus::Confirmed,
            recurrence: Vec::new(),
            conference: None,
        },
        attendees: vec![Attendee {
            response: AttendeeResponse::Tentative,
            ..Attendee::from(Invitee {
                email: id("Ana.Rivas@quillfeather.org"),
                name: None,
                optional: true,
            })
        }],
        organizer: Some(Attendee {
            response: AttendeeResponse::Accepted,
            response_at: Some("2026-03-02T09:15:00Z".parse().unwrap()),
            organizer: true,
            ..Attendee::from(Invitee {
                email: id("odile@lanternworks.net"),
                name: Some("Odile Marchetti".to_owned()),
                optional: false,
            })
        }),
        scheduling: Scheduling {
            uid: id(&format!(
                "firing-{}@lanternworks.net",
                FIRINGS.fetch_add(1, Ordering::Relaxed)
            )),
            sequence: 3,
            stamped_at: Some("2026-03-02T10:45:00Z".parse().unwrap()),
            occurrence: None,
        },
    }
}

#[tokio::test]
async fn a_changed_occurrence_is_found_by_its_moment_in_any_zone() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let weekly = store.create(&account(), firing(None)).await.unwrap().id;
    let series = SeriesRef {
        series: weekly.clone(),
        original_start: at("2026-03-04T09:30:00", Some("Europe/Lisbon")),
    };
    let changed = store
        .create(&account(), firing(Some(series.clone())))
        .await
        .unwrap();
    assert_eq!(
        (
            store
                .override_of(
                    &account(),
                    &weekly,
                    &at("2026-03-04T10:30:00+01:00", Some("Europe/Madrid"))
                )
                .await
                .unwrap(),
            store
                .overrides(&account(), &[weekly.clone(), id("series-8")])
                .await
                .unwrap()
        ),
        (Some(changed), vec![series])
    );
}

#[tokio::test]
async fn an_invitation_is_answered_whatever_the_case_of_its_address() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let event = store.create(&account(), firing(None)).await.unwrap();
    store
        .respond(
            &account(),
            &event.id,
            &id("ana.rivas@quillfeather.org"),
            Reply::Declined,
            "2026-03-04T11:20:00Z".parse().unwrap(),
        )
        .await
        .unwrap();
    let answered = store.get(&account(), &event.id).await.unwrap();
    assert_eq!(answered.attendees[0].response, AttendeeResponse::Declined);
}

fn in_group(group: &str, series: Option<SeriesRef>) -> EventDraft {
    let mut draft = firing(series);
    draft.details.group = id(group);
    draft
}

fn first_firing(series: &Event) -> SeriesRef {
    SeriesRef {
        series: series.id.clone(),
        original_start: at("2026-03-04T09:30:00Z", None),
    }
}

fn named(slug: &str, name: &str, color: Option<&str>) -> EventGroup {
    EventGroup {
        slug: id(slug),
        name: id(name),
        color: color.map(id),
    }
}

async fn create(store: &StoredCalendar, slug: &str, name: &str) {
    store
        .create_group(&account(), named(slug, name, None))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_series_moves_to_a_group_with_its_changed_occurrences() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    let series = store.create(&account(), firing(None)).await.unwrap();
    let changed = firing(Some(first_firing(&series)));
    let changed = store.create(&account(), changed).await.unwrap();
    let mut seen = Vec::new();
    for group in [Some("work"), None, Some("primary")] {
        let patch = EventPatch {
            group: group.map(id),
            ..EventPatch::default()
        };
        store.update(&account(), &series.id, patch).await.unwrap();
        for event in [&series.id, &changed.id] {
            let found = store.get(&account(), event).await.unwrap();
            seen.push(found.details.group.to_string());
        }
    }
    assert_eq!(seen, ["work", "work", "work", "work", "primary", "primary"]);
}

#[tokio::test]
async fn deleting_a_group_brings_its_events_back_to_primary() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    create(&store, "family", "Family").await;
    let mut events = Vec::new();
    for group in ["primary", "work", "family"] {
        let created = store.create(&account(), in_group(group, None)).await;
        events.push(created.unwrap().id);
    }
    let moved = store.delete_group(&account(), &id("work")).await.unwrap();
    let refused = store.delete_group(&account(), &id("primary")).await;
    create(&store, "work", "Work").await;
    let mut groups = Vec::new();
    for event in &events {
        let found = store.get(&account(), event).await.unwrap();
        groups.push(found.details.group.to_string());
    }
    assert!(matches!(refused, Err(CalendarError::PrimaryGroup)));
    assert_eq!(
        (moved, groups),
        (
            vec![events[1].clone()],
            ["primary", "primary", "family"].map(str::to_owned).to_vec()
        )
    );
}

#[tokio::test]
async fn an_event_needs_a_group_its_own_account_has() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let bo = id("account-bo.tanaka");
    store
        .create_group(&bo, named("work", "Work", None))
        .await
        .unwrap();
    let event = store.create(&account(), firing(None)).await.unwrap();
    let created = store.create(&account(), in_group("work", None)).await;
    let patch = EventPatch {
        group: Some(id("work")),
        ..EventPatch::default()
    };
    let moved = store.update(&account(), &event.id, patch).await;
    let renamed = store
        .update_group(&account(), &id("work"), Some(id("Mine")), Edit::Keep)
        .await;
    let deleted = store.delete_group(&account(), &id("work")).await;
    for refused in [
        created.map(drop),
        moved.map(drop),
        renamed.map(drop),
        deleted.map(drop),
    ] {
        assert!(matches!(refused, Err(CalendarError::GroupNotFound)));
    }
}

#[tokio::test]
async fn a_slug_names_one_group_of_an_account() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "family", "Family").await;
    for (slug, name) in [("family", "FAMILY"), ("primary", "Primary")] {
        let again = store
            .create_group(&account(), named(slug, name, None))
            .await;
        assert!(matches!(again, Err(CalendarError::GroupTaken)));
    }
    let bo = id("account-bo.tanaka");
    let foreign = store.create_group(&bo, named("family", "Family", None));
    foreign.await.unwrap();
}

#[tokio::test]
async fn any_group_can_be_renamed_and_coloured_until_the_account_is_purged() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    for (group, name, color) in [
        ("primary", None, Edit::Set(id("#3F8F6B"))),
        ("primary", Some(id("Ana")), Edit::Keep),
        ("work", None, Edit::Set(id("#aa3311"))),
        ("work", Some(id("Studio")), Edit::Clear),
    ] {
        store
            .update_group(&account(), &id(group), name, color)
            .await
            .unwrap();
    }
    let in_primary = store.create(&account(), firing(None)).await.unwrap();
    let listed = store.groups(&account()).await.unwrap();
    store.purge(&account()).await.unwrap();
    let purged = store.groups(&account()).await.unwrap();
    assert_eq!(
        (listed, purged, in_primary.details.group),
        (
            vec![
                named("primary", "Ana", Some("#3f8f6b")),
                named("work", "Studio", None)
            ],
            vec![named("primary", "Primary", None)],
            id("primary")
        )
    );
}

async fn titled(store: &StoredCalendar, word: &str) -> Vec<EventId> {
    store
        .search(
            &account(),
            parse_search(word, id("Europe/Lisbon")).unwrap(),
            "2026-03-01T00:00:00Z".parse().unwrap(),
            "2026-04-01T00:00:00Z".parse().unwrap(),
            None,
            Limit::default(),
        )
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|event| event.id)
        .collect()
}

#[tokio::test]
async fn a_deleted_series_takes_its_changed_occurrences_out_of_the_search() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let weekly = store.create(&account(), firing(None)).await.unwrap();
    let changed = firing(Some(first_firing(&weekly)));
    store.create(&account(), changed).await.unwrap();
    let before = titled(&store, "kiln").await.len();
    store.delete(&account(), &weekly.id).await.unwrap();
    let left = (
        test_store.rows("calendar_events").await,
        test_store.rows("calendar_attendees").await,
    );
    let mut glaze = firing(None);
    glaze.details.title = "Glaze mixing".to_owned();
    let glaze = store.create(&account(), glaze).await.unwrap().id;
    assert_eq!((before, left), (2, (0, 0)));
    assert_eq!(titled(&store, "kiln").await, Vec::new());
    assert_eq!(titled(&store, "glaze").await, vec![glaze]);
}

#[tokio::test]
async fn a_changed_occurrence_needs_its_series() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let orphan = SeriesRef {
        series: id("series-7"),
        original_start: at("2026-03-04T09:30:00Z", None),
    };
    assert!(
        store
            .create(&account(), firing(Some(orphan)))
            .await
            .is_err()
    );
    assert_eq!(test_store.rows("calendar_events").await, 0);
}

#[tokio::test]
async fn purging_a_calendar_removes_its_series_and_their_changed_occurrences() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let weekly = store.create(&account(), firing(None)).await.unwrap();
    let changed = firing(Some(first_firing(&weekly)));
    store.create(&account(), changed).await.unwrap();
    let before = test_store.rows("calendar_events").await;
    store.purge(&account()).await.unwrap();
    assert_eq!((before, test_store.rows("calendar_events").await), (2, 0));
}

#[tokio::test]
async fn an_event_is_found_by_its_shared_id_with_every_field_it_was_given() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let draft = firing(None);
    let mut lone = firing(None);
    lone.scheduling.uid = draft.scheduling.uid.clone();
    lone.scheduling.occurrence = Some(at("2026-03-11T09:30:00Z", None));
    for draft in [draft.clone(), firing(None), lone.clone()] {
        store.create(&account(), draft).await.unwrap();
    }
    let found = store
        .with_uid(&account(), &draft.scheduling.uid)
        .await
        .unwrap();
    let elsewhere = store
        .with_uid(&id("account-bo.tanaka"), &draft.scheduling.uid)
        .await
        .unwrap();
    assert_eq!(
        found.iter().map(Event::draft).collect::<Vec<_>>(),
        [draft, lone]
    );
    assert_eq!(elsewhere, []);
}

#[tokio::test]
async fn a_replaced_event_joins_a_series_and_keeps_its_id() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let series = store.create(&account(), firing(None)).await.unwrap();
    let mut lone = firing(None);
    lone.scheduling.occurrence = Some(at("2026-03-11T09:30:00Z", None));
    let event = store.create(&account(), lone.clone()).await.unwrap();
    lone.scheduling.occurrence = None;
    lone.scheduling.sequence = 9;
    lone.attendees.clear();
    lone.details.series = Some(SeriesRef {
        series: series.id.clone(),
        original_start: at("2026-03-11T09:30:00Z", None),
    });
    store
        .replace(&account(), &event.id, lone.clone())
        .await
        .unwrap();
    let found = store.get(&account(), &event.id).await.unwrap();
    assert_eq!(found.draft(), lone);
}

#[tokio::test]
async fn one_shared_id_names_one_event_of_an_account() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let draft = firing(None);
    store.create(&account(), draft.clone()).await.unwrap();
    assert!(store.create(&account(), draft.clone()).await.is_err());
    store.create(&id("account-bo.tanaka"), draft).await.unwrap();
}

#[tokio::test]
async fn answering_a_series_answers_its_unanswered_occurrences_too() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    let mut draft = firing(None);
    draft.attendees[0].response = AttendeeResponse::NeedsAction;
    let series = store.create(&account(), draft.clone()).await.unwrap();
    let mut answered = Vec::new();
    for (day, response) in [
        ("2026-03-04T09:30:00Z", AttendeeResponse::NeedsAction),
        ("2026-03-05T09:30:00Z", AttendeeResponse::Declined),
    ] {
        draft.attendees[0].response = response;
        draft.details.series = Some(SeriesRef {
            series: series.id.clone(),
            original_start: at(day, None),
        });
        answered.push(store.create(&account(), draft.clone()).await.unwrap().id);
    }
    let when = "2026-03-04T11:20:00Z".parse().unwrap();
    let me = id("ana.rivas@quillfeather.org");
    store
        .respond(&account(), &series.id, &me, Reply::Accepted, when)
        .await
        .unwrap();
    let mut found = Vec::new();
    for event in [&series.id, &answered[0], &answered[1]] {
        let stored = store.get(&account(), event).await.unwrap();
        found.push((
            stored.attendees[0].response,
            stored.attendees[0].response_at,
        ));
    }
    assert_eq!(
        found,
        [
            (AttendeeResponse::Accepted, Some(when)),
            (AttendeeResponse::Accepted, Some(when)),
            (AttendeeResponse::Declined, None),
        ]
    );
}

fn link(group: Option<&str>, secret: &str) -> CalendarLink {
    CalendarLink {
        group: group.map(id),
        secret: LinkSecret::try_from(secret.to_owned()).unwrap(),
    }
}

async fn holder(store: &StoredCalendar, secret: &str) -> Option<(AccountId, Option<Slug>)> {
    store.linked(&link(None, secret).secret).await.unwrap()
}

#[tokio::test]
async fn the_calendar_and_each_group_hold_one_link_that_can_change() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    for (index, group) in [None, Some("primary"), Some("work")]
        .into_iter()
        .enumerate()
    {
        let [first, second] = ["first", "second"].map(|name| format!("{name}-{index}"));
        store
            .create_link(&account(), link(group, &first))
            .await
            .unwrap();
        let again = store.create_link(&account(), link(group, "again")).await;
        assert!(matches!(again, Err(CalendarError::LinkExists)));
        store
            .reset_link(&account(), link(group, &second))
            .await
            .unwrap();
        assert_eq!(holder(&store, &first).await, None);
        assert_eq!(
            holder(&store, &second).await,
            Some((account(), group.map(id)))
        );
    }
    assert_eq!(store.links(&account()).await.unwrap().len(), 3);
    assert_eq!(store.groups(&account()).await.unwrap().len(), 2);
    let work = id("work");
    store.delete_link(&account(), Some(&work)).await.unwrap();
    let gone = store.delete_link(&account(), Some(&work)).await;
    let reset = store
        .reset_link(&account(), link(Some("work"), "late"))
        .await;
    for refused in [gone, reset] {
        assert!(matches!(refused, Err(CalendarError::NoLink)));
    }
    assert_eq!(store.links(&account()).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_link_goes_with_its_group_and_with_its_account() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    let bo = id("account-bo.tanaka");
    let foreign = store.create_link(&bo, link(Some("work"), "foreign")).await;
    assert!(matches!(foreign, Err(CalendarError::GroupNotFound)));
    for (owner, group, secret) in [
        (&account(), Some("work"), "work-link"),
        (&account(), None, "whole-link"),
        (&account(), Some("primary"), "primary-link"),
        (&bo, None, "bo-link"),
    ] {
        store.create_link(owner, link(group, secret)).await.unwrap();
    }
    store.delete_group(&account(), &id("work")).await.unwrap();
    let after_group = store.links(&account()).await.unwrap().len();
    store.purge(&account()).await.unwrap();
    let mut left = Vec::new();
    for secret in ["work-link", "whole-link", "primary-link", "bo-link"] {
        left.push(holder(&store, secret).await.is_some());
    }
    assert_eq!((after_group, left), (2, vec![false, false, false, true]));
}

#[tokio::test]
async fn every_event_is_listed_page_by_page_whatever_its_year() {
    let test_store = TestStore::open().await;
    let store = StoredCalendar::new(test_store.sql.clone(), test_store.platform.clone());
    create(&store, "work", "Work").await;
    let mut wanted = Vec::new();
    for (year, group) in [
        ("1650", "primary"),
        ("2026", "work"),
        ("2026", "primary"),
        ("2300", "work"),
        ("9000", "primary"),
    ] {
        let mut draft = in_group(group, None);
        draft.details.start = at(&format!("{year}-03-04T09:30:00Z"), None);
        draft.details.end = at(&format!("{year}-03-04T10:30:00Z"), None);
        let event = store.create(&account(), draft).await.unwrap();
        wanted.push((event.id, group));
    }
    for group in [None, Some("primary"), Some("work")] {
        let slug = group.map(id::<Slug>);
        let mut found = Vec::new();
        let mut cursor = None;
        loop {
            let page = store
                .every(
                    &account(),
                    slug.as_ref(),
                    cursor,
                    Limit::try_from(2).unwrap(),
                )
                .await
                .unwrap();
            assert!(page.items.len() <= 2);
            found.extend(page.items.into_iter().map(|event| event.id));
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        let expected: Vec<EventId> = wanted
            .iter()
            .filter(|(_, held)| group.is_none_or(|group| group == *held))
            .map(|(event, _)| event.clone())
            .collect();
        assert_eq!(found, expected, "{group:?}");
    }
}
