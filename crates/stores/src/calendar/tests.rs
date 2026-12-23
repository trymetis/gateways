use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, DateTimeAt, DateTimeValue, EventDetails, EventStatus, Invitee,
};

use metis_gateway_contract::edit::Edit;
use metis_gateway_contract::search::parse_search;

use super::*;
use crate::studio::{Studio, account, id};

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
    }
}

#[tokio::test]
async fn a_changed_occurrence_is_found_by_its_moment_in_any_zone() {
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
    let event = store.create(&account(), firing(None)).await.unwrap();
    store
        .respond(
            &account(),
            &event.id,
            &id("ana.rivas@quillfeather.org"),
            Reply::Declined,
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
    let weekly = store.create(&account(), firing(None)).await.unwrap();
    let changed = firing(Some(first_firing(&weekly)));
    store.create(&account(), changed).await.unwrap();
    let before = titled(&store, "kiln").await.len();
    store.delete(&account(), &weekly.id).await.unwrap();
    let left = (
        studio.rows("calendar_events").await,
        studio.rows("calendar_attendees").await,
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
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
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
    assert_eq!(studio.rows("calendar_events").await, 0);
}

#[tokio::test]
async fn purging_a_calendar_removes_its_series_and_their_changed_occurrences() {
    let studio = Studio::open().await;
    let store = StoredCalendar::new(studio.sql.clone(), studio.platform.clone());
    let weekly = store.create(&account(), firing(None)).await.unwrap();
    let changed = firing(Some(first_firing(&weekly)));
    store.create(&account(), changed).await.unwrap();
    let before = studio.rows("calendar_events").await;
    store.purge(&account()).await.unwrap();
    assert_eq!((before, studio.rows("calendar_events").await), (2, 0));
}
