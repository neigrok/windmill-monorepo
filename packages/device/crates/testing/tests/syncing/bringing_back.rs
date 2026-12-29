use std::time::Instant;

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::turn::{Lane, Turn};
use device_kit::syncing::orders::Heard;
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Each room that is counted, and how it stands with the one that opens first.
fn arrival(phone: &WholePhone<'_>) -> Option<(Vec<String>, String)> {
    let (looked, turn) = phone.device.look_at_arrival();
    assert_eq!(turn, Turn::default());

    let (rows, step) = looked?;
    let rows = rows.iter().map(|row| {
        let whole = if row.is_whole() { ", whole" } else { "" };
        format!(
            "{} {} of {}{whole}",
            row.product().as_str(),
            row.landed(),
            row.total()
        )
    });
    Some((rows.collect(), format!("{step:?}")))
}

fn shown(rows: &[&str], step: &str) -> Option<(Vec<String>, String)> {
    let rows = rows.iter().map(|row| (*row).to_owned()).collect();
    Some((rows, step.to_owned()))
}

#[test]
fn a_new_phone_counts_what_comes_back_and_opens_the_room_last_written_to() {
    let services = Services::new();
    let folder = Folder::new("written_on_another");
    let mut other = WholePhone::new(&folder, &services);
    other.signs_in("John Doe");
    other.writes_page("2026-01-01");
    other.makes_routine("Big day");
    other.starts_workout("Big day");
    other.logs_set();
    other.finishes_workout();
    assert!(
        arrival(&other).is_none(),
        "nothing came back to the first phone"
    );

    let folder = Folder::new("brought_back");
    let mut phone = WholePhone::new(&folder, &services);
    phone.slow = Some(Lane::Gym);
    assert_eq!(
        phone.signs_in("John Doe"),
        Progress::Stands(Standstill::Rests)
    );
    let journal = "journal 1 of 1, whole";
    let gym = r#"(ProductName("gym"))"#;
    assert_eq!(
        arrival(&phone),
        shown(&["gym 0 of 1", journal], &format!("Waits{gym}"))
    );

    phone.slow = None;
    phone.late_answers_come();
    phone.comes_to_the_front();
    assert_eq!(
        arrival(&phone),
        shown(&["gym 1 of 1, whole", journal], &format!("Whole{gym}"))
    );
    assert_eq!(arrival(&phone), None);
}

#[test]
fn a_room_opens_as_it_is_where_nothing_can_come_and_a_sign_out_brings_back_no_more() {
    let services = Services::new();
    let folder = Folder::new("written_before");
    let mut other = WholePhone::new(&folder, &services);
    other.signs_in("John Doe");
    other.writes_page("2026-01-01");

    let folder = Folder::new("out_of_reach");
    let mut phone = WholePhone::new(&folder, &services);
    phone.slow = Some(Lane::Journal);
    phone.signs_in("John Doe");
    phone.leaves("John Doe");
    assert_eq!(arrival(&phone), None);
    phone.answers_to_leave(SignOutAnswer::Keep);

    phone.signs_in("John Doe");
    let gone = phone.device.hear(Lane::Journal, Heard::NetworkGone);
    phone.follow(gone);
    let opens = r#"Opens(ProductName("journal"))"#;
    assert_eq!(arrival(&phone), shown(&["journal 0 of 1"], opens));
    assert_eq!(arrival(&phone), None);
}

#[test]
fn whoever_has_roadmaps_alone_comes_to_them_uncounted_and_whoever_has_nothing_to_no_room() {
    let services = Services::new();
    let folder = Folder::new("planted");
    let mut other = WholePhone::new(&folder, &services);
    other.signs_in("John Doe");
    assert_eq!(arrival(&other), None);
    other.plants_roadmap("# Big roadmap\n\n- Big task\n");

    let folder = Folder::new("planted_elsewhere");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    assert_eq!(
        arrival(&phone),
        shown(&[], r#"Opens(ProductName("roadmap"))"#)
    );
    assert_eq!(arrival(&phone), None);
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_look_takes_at_three_thousand_pages_and_three_hundred_workouts_is_told() {
    let services = Services::new();
    let folder = Folder::new("many_made");
    let mut other = WholePhone::new(&folder, &services);
    other.signs_in("John Doe");
    for number in 0..3_000 {
        let (year, month, day) = (2015 + number / 336, number / 28 % 12 + 1, number % 28 + 1);
        other.writes_page(&format!("{year}-{month:02}-{day:02}"));
    }
    other.makes_routine("Big day");
    for _ in 0..300 {
        other.starts_workout("Big day");
        for _ in 0..20 {
            other.logs_set();
        }
        other.finishes_workout();
    }

    let folder = Folder::new("many_brought_back");
    let mut phone = WholePhone::new(&folder, &services);
    let looks = |phone: &WholePhone<'_>, moment: &str| {
        let started = Instant::now();
        let looked = arrival(phone);
        println!("{moment}: {:?}, {looked:?}", started.elapsed());
    };
    phone.slow = Some(Lane::Gym);
    phone.signs_in("John Doe");
    for moment in ["the pages first", "the same again"] {
        looks(&phone, moment);
    }
    phone.writes_page("2026-01-01");
    looks(&phone, "one page more");

    phone.slow = None;
    phone.late_answers_come();
    phone.comes_to_the_front();
    looks(&phone, "the workouts first");
}
