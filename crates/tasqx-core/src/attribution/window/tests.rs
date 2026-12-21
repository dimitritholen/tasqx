use super::*;
use crate::attribution::tests::sample;

#[test]
fn window_includes_both_endpoints_and_excludes_outside() {
    let samples = [
        sample("2026-07-24T09:59:59Z", 1, 1),       // before window
        sample("2026-07-24T10:00:00Z", 10, 20),     // exactly at start (inclusive)
        sample("2026-07-24T10:30:00Z", 100, 200),   // inside
        sample("2026-07-24T11:00:00Z", 1000, 2000), // exactly at end (inclusive)
        sample("2026-07-24T11:00:01Z", 1, 1),       // after window
    ];
    let (totals, n, _, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-24T10:00:00Z",
        "2026-07-24T11:00:00Z",
        &[],
        &HashSet::new(),
    );
    assert_eq!(n, 3, "only the three in-window samples count");
    assert_eq!(totals.input, 1110);
    assert_eq!(totals.output, 2220);
}

#[test]
fn a_sample_inside_two_windows_is_banked_for_neither() {
    let samples = vec![sample("2026-07-25T09:47:00Z", 1000, 2000)];
    let foreign = vec![(
        "2026-07-25T09:46:53Z".to_string(),
        "2026-07-25T10:01:44Z".to_string(),
    )];
    let (totals, counted, contested, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-25T09:46:53Z",
        "2026-07-25T09:49:37Z",
        &foreign,
        &HashSet::new(),
    );
    assert_eq!(counted, 0);
    assert_eq!(contested, 1);
    assert_eq!(totals.input, 0);
}

#[test]
fn a_sample_outside_every_foreign_window_is_counted_normally() {
    let samples = vec![sample("2026-07-25T09:47:00Z", 1000, 2000)];
    let foreign = vec![(
        "2026-07-25T10:30:00Z".to_string(),
        "2026-07-25T10:45:00Z".to_string(),
    )];
    let (totals, counted, contested, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-25T09:46:53Z",
        "2026-07-25T09:49:37Z",
        &foreign,
        &HashSet::new(),
    );
    assert_eq!((counted, contested), (1, 0));
    assert_eq!(totals.input, 1000);
}

#[test]
fn an_unparseable_foreign_window_contests_nothing() {
    let samples = vec![sample("2026-07-25T09:47:00Z", 1000, 2000)];
    let foreign = vec![("not-a-time".to_string(), "2026-07-25T10:01:44Z".to_string())];
    let (_, counted, contested, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-25T09:46:53Z",
        "2026-07-25T09:49:37Z",
        &foreign,
        &HashSet::new(),
    );
    assert_eq!((counted, contested), (1, 0));
}

#[test]
fn a_bad_window_attributes_nothing_rather_than_everything() {
    let samples = [sample("2026-07-24T10:30:00Z", 10, 20)];
    let (totals, n, _, _, _) = totals_in_window_refusing(
        &samples,
        "not-a-timestamp",
        "2026-07-24T11:00:00Z",
        &[],
        &HashSet::new(),
    );
    assert_eq!(n, 0);
    assert_eq!(totals.total(), 0);
}

#[test]
fn an_unparseable_sample_timestamp_is_skipped_not_counted() {
    let samples = [
        sample("garbage", 999, 999),
        sample("2026-07-24T10:30:00Z", 10, 20),
    ];
    let (totals, n, _, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-24T10:00:00Z",
        "2026-07-24T11:00:00Z",
        &[],
        &HashSet::new(),
    );
    assert_eq!(n, 1);
    assert_eq!(totals.input, 10);
}

fn model_sample(ts: &str, model: Option<&str>) -> UsageSample {
    UsageSample {
        model: model.map(str::to_string),
        ..sample(ts, 1, 1)
    }
}

#[test]
fn counted_samples_naming_different_models_agree_on_none() {
    let window = ("2026-07-24T10:00:00Z", "2026-07-24T11:00:00Z");
    let run = |samples: &[UsageSample]| {
        totals_in_window_refusing(samples, window.0, window.1, &[], &HashSet::new()).4
    };
    // Agreement (an unnamed sample is silent, not a dissent) keeps the model.
    assert_eq!(
        run(&[
            model_sample("2026-07-24T10:10:00Z", Some("m1")),
            model_sample("2026-07-24T10:20:00Z", None),
            model_sample("2026-07-24T10:30:00Z", Some("m1")),
        ]),
        Some("m1".to_string())
    );
    // One dissent anywhere, even after the first two agreed, voids it.
    assert_eq!(
        run(&[
            model_sample("2026-07-24T10:10:00Z", Some("m1")),
            model_sample("2026-07-24T10:20:00Z", Some("m1")),
            model_sample("2026-07-24T10:30:00Z", Some("m2")),
        ]),
        None
    );
    // A dissenter that is not counted (contested) does not void it.
    let foreign = [(
        "2026-07-24T10:25:00Z".to_string(),
        "2026-07-24T10:35:00Z".to_string(),
    )];
    let (_, n, contested, _, model) = totals_in_window_refusing(
        &[
            model_sample("2026-07-24T10:10:00Z", Some("m1")),
            model_sample("2026-07-24T10:30:00Z", Some("m2")),
        ],
        window.0,
        window.1,
        &foreign,
        &HashSet::new(),
    );
    assert_eq!((n, contested), (1, 1));
    assert_eq!(model, Some("m1".to_string()));
}

#[test]
fn an_inverted_window_is_normalized_not_emptied() {
    let samples = [
        sample("2026-07-24T09:59:59Z", 1, 1),
        sample("2026-07-24T10:30:00Z", 10, 20),
        sample("2026-07-24T11:00:01Z", 1, 1),
    ];
    // `done` earlier than `start`: the same instants as the forward window.
    let (totals, n, _, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-24T11:00:00Z",
        "2026-07-24T10:00:00Z",
        &[],
        &HashSet::new(),
    );
    assert_eq!((n, totals.input, totals.output), (1, 10, 20));
    assert_eq!(
        parse_window("2026-07-24T11:00:00Z", "2026-07-24T10:00:00Z"),
        parse_window("2026-07-24T10:00:00Z", "2026-07-24T11:00:00Z"),
    );
    // An inverted FOREIGN window still contests.
    let foreign = [(
        "2026-07-24T10:40:00Z".to_string(),
        "2026-07-24T10:20:00Z".to_string(),
    )];
    let (_, n, contested, _, _) = totals_in_window_refusing(
        &samples,
        "2026-07-24T10:00:00Z",
        "2026-07-24T11:00:00Z",
        &foreign,
        &HashSet::new(),
    );
    assert_eq!((n, contested), (0, 1));
}
