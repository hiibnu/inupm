//! The rules that both sides share.

use inupm_protocol::{
    ContentId, Dates, Day, Due, IdMint, ProjectId, Rank, StageId, TaskField, Timestamp, limits,
};

const NOW: Timestamp = Timestamp::from_unix_millis(1_798_000_000_000);

#[test]
fn a_later_id_is_always_higher() {
    let mut mint = IdMint::default();
    let first = mint.next(NOW, u64::MAX);
    let same_moment = mint.next(NOW, 0);
    let clock_set_back = mint.next(Timestamp::from_unix_millis(0), 5);
    let project = mint.next_project(NOW, 0);
    let other_project = mint.next_project(NOW, 0);
    let after_projects = mint.next(NOW, 0);

    assert!(first < same_moment && same_moment < clock_set_back);
    assert!(project < other_project);
    assert!(clock_set_back < after_projects);

    let mut other = IdMint::default();
    other.pass(after_projects);
    assert!(other.next(NOW, 0) > after_projects);
}

#[test]
fn ids_stay_in_range_whatever_the_clock_says() {
    for millis in [i64::MIN, 0, NOW.unix_millis(), i64::MAX] {
        let now = Timestamp::from_unix_millis(millis);
        let mut mint = IdMint::default();
        for _ in 0..1000 {
            let project = mint.next_project(now, u64::MAX);
            let id = mint.next(now, u64::MAX);
            assert!(ProjectId::new(project.get()).is_some());
            assert!(ContentId::new(id.get()).is_some());
        }
    }
    // The standard stages of the last project there can be.
    assert!(StageId::new((ProjectId::LIMIT - 1) * 10 + 4).is_some());
}

#[test]
fn two_devices_rarely_choose_the_same_id_in_one_millisecond() {
    let one = IdMint::default().next(NOW, 1);
    let two = IdMint::default().next(NOW, 2);
    assert_ne!(one, two);
}

#[test]
fn a_rank_fits_between_its_neighbours_until_there_is_no_room() {
    let rank = |before, after| Rank::between(before, after);
    assert_eq!(rank(None, None), Some(Rank(0)));
    assert_eq!(rank(None, Some(Rank(0))), Some(Rank(-Rank::GAP)));
    assert_eq!(rank(Some(Rank(0)), None), Some(Rank(Rank::GAP)));
    assert_eq!(rank(Some(Rank(1)), Some(Rank(2))), None);
    assert_eq!(rank(Some(Rank(-2)), Some(Rank(-1))), None);
    assert_eq!(rank(Some(Rank(i64::MAX)), None), None);

    let (mut before, after) = (Rank(0), Rank(Rank::GAP));
    let mut count = 0;
    while let Some(next) = rank(Some(before), Some(after)) {
        assert!(before < next && next < after);
        before = next;
        count += 1;
    }
    assert_eq!(count, 32);
}

#[test]
fn a_start_is_never_after_the_due_date() {
    let day = |day| Day::new(day).unwrap();
    let dates = |start, due| Dates {
        start: Some(day(start)),
        due: Some(Due {
            day: day(due),
            minute: None,
        }),
    };
    assert!(dates(5, 5).is_possible());
    assert!(!dates(6, 5).is_possible());
    assert!(Dates::default().is_possible());
}

#[test]
fn texts_are_cleaned_and_measured_alike() {
    assert_eq!(
        limits::clean_title("  Siapkan \n gudang "),
        "Siapkan gudang"
    );
    assert_eq!(limits::clean_text("\n satu\ndua \n"), "satu\ndua");
    assert!(limits::fits("ééé", 3));
    assert!(!limits::fits("éééé", 3));
    assert!(!limits::fits("a\0", 3));
}

#[test]
fn a_field_is_compared_by_its_name() {
    let title = |value: &str| TaskField::Title {
        value: value.into(),
    };
    assert!(title("a").is_same_field(&title("b")));
    assert!(!title("a").is_same_field(&TaskField::Description { value: "a".into() }));
}
