use metis_gateway_contract::calendar::{
    Attendee, AttendeeResponse, DateTimeAt, DateTimeValue, EventDetails, EventStatus, Invitee,
};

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
    let series = SeriesRef {
        series: id("series-7"),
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
                    &id("series-7"),
                    &at("2026-03-04T10:30:00+01:00", Some("Europe/Madrid"))
                )
                .await
                .unwrap(),
            store
                .overrides(&account(), &[id("series-7"), id("series-8")])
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
