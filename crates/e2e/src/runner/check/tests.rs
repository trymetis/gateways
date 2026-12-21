use super::{Failure, Outcome, Report, equal};

#[test]
fn a_mismatch_names_both_values() {
    assert_eq!(
        equal("the folder", &"spam", &"inbox"),
        Err(Failure::new(
            "the folder: found \"spam\", expected \"inbox\""
        ))
    );
}

#[test]
fn a_report_counts_only_failures() {
    let mut report = Report::default();
    report.record("kiln sends", Ok(()));
    report.record("glaze arrives", Err(Failure::new("late")));
    report.skip("bounce", "no events");
    assert_eq!(
        (
            report.failed(),
            report.results.last().map(|(_, outcome)| outcome.clone())
        ),
        (1, Some(Outcome::Skipped("no events".to_owned())))
    );
}
