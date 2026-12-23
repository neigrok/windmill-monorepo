#![cfg(test)]

mod store;
mod world;

use std::collections::BTreeSet;

use crate::world::World;

#[test]
fn whatever_happens_no_page_is_forgotten_paid_for_twice_or_judged_from_a_body_it_no_longer_has() {
    let mut met = world::Met::default();

    for seed in 0..12 {
        let mut world = World::new(seed);
        for _ in 0..4 {
            for _ in 0..200 {
                world.step();
            }
            world.settle();
        }
        met.add(world.met());
    }

    assert_eq!(met.missing(), Vec::<&str>::new());
}

#[test]
fn an_account_that_never_rests_is_judged_for_as_often_as_a_day_allows() {
    let mut world = World::alone(60);

    for _ in 0..500 {
        world.rush();
    }

    assert_eq!(world.busiest_day(), 160);
}

#[test]
fn a_backlog_is_judged_from_its_newest_page_back_and_each_page_once() {
    let mut world = World::backlog(80);

    world.settle();

    let served = world.take_served();
    let newest_first: Vec<usize> = (0..80).rev().collect();
    assert_eq!(served.cut, newest_first);
    assert_eq!(served.judged, newest_first);
}

#[test]
fn a_backlog_larger_than_a_month_s_cuts_is_judged_twice_a_page_at_most() {
    let mut world = World::backlog(130);

    world.settle();

    let served = world.take_served();
    let newest_first: Vec<usize> = (0..130).rev().collect();
    assert_eq!(served.cut, newest_first);
    assert!((0..130).all(|page| {
        let times = served.judged.iter().filter(|judged| **judged == page).count();
        (1..=2).contains(&times)
    }));
}

#[test]
fn a_page_written_the_day_the_embedder_moves_has_its_echoes_once_the_past_is_placed_anew() {
    let mut world = World::alone(48);
    world.write(0, "marta sold the violin.");
    world.write(12, "lisbon tickets are cheap.");
    world.settle();

    world.wait(48 * 3_600_000);
    world.move_versions("apart", "second");
    world.write(40, "saw marta and her new violin.");
    world.settle();

    assert_eq!(world.echoes(40), BTreeSet::from([0]));
}

#[test]
fn a_new_embedder_has_a_page_judged_once_however_many_pages_it_echoes() {
    let topics = [
        "marta", "violin", "lisbon", "tickets", "garden", "piano", "thesis", "dentist",
    ];
    let mut world = World::alone(48);
    for (number, topic) in topics.iter().enumerate() {
        world.write(number, &format!("{topic} again. {topic} slow."));
    }
    let every_topic = topics.map(|topic| format!("about {topic} now."));
    world.write(40, &every_topic.join(" "));
    world.settle();
    assert_eq!(world.echoes(40), (0..8).collect());

    world.wait(48 * 3_600_000);
    world.take_served();
    world.move_versions("apart", "second");
    world.write(47, "nothing much.");
    world.settle();

    let judged = world.take_served().judged;
    assert_eq!(judged.iter().filter(|page| **page == 40).count(), 1);
}

#[test]
fn a_page_whose_calls_are_never_answered_is_asked_about_four_times_a_day_however_often_it_is_saved()
{
    let mut world = World::alone(1);

    let mut asked = 0;
    for minute in 0..24 * 60 - 1 {
        if minute % 120 == 0 {
            world.write(0, &format!("Big task number{minute}"));
        }
        world.wait(60_000);
        world.answer_elsewhere();
        asked += usize::from(world.ask_in_vain());
    }

    assert_eq!(asked, 4);
}

#[test]
fn pages_whose_cuts_are_never_answered_share_the_cuts_of_a_month() {
    let mut world = World::backlog(5);

    // These 27 days lie in two months, of 100 cuts each.
    for _ in 0..27 * 24 * 6 {
        world.wait(600_000);
        world.answer_elsewhere();
        world.ask_in_vain();
    }

    let cut = world.take_served().cut;
    let shares = [0, 1, 2, 3, 4].map(|page| cut.iter().filter(|asked| **asked == page).count());
    assert_eq!(shares, [40; 5]);
}

#[test]
fn while_no_call_at_all_is_answered_each_page_is_tried_before_any_is_tried_again() {
    let mut world = World::backlog(5);

    for _ in 0..5 * 6 {
        world.wait(600_000);
        world.ask_in_vain();
    }

    assert_eq!(world.take_served().cut, [4, 3, 2, 1, 0]);
}

#[test]
fn a_writer_who_pauses_is_looked_at_once_more_after_the_writing() {
    let mut world = World::alone(1);
    let mut body = "Big task".to_owned();
    world.write(0, &body);

    // Each pause is long enough for a claim, and no answer comes before the writer goes on.
    for seconds in [9, 61, 601] {
        world.wait(seconds * 1_000);
        body.push_str(", begun again");
        assert!(world.interrupt(0, &body));
    }

    world.wait(3_599_000);
    world.serve();
    assert_eq!(world.take_served().judged, []);
    world.wait(1_000);
    world.serve();
    assert_eq!(world.take_served().judged, [0]);
}

#[test]
fn an_edit_of_an_old_day_does_not_keep_today_s_page_waiting() {
    let mut world = World::alone(180);
    for number in 0..170 {
        world.write(number, &format!("Big task number{number}"));
        world.wait(1_200_000);
        world.serve();
    }
    world.wait(48 * 3_600_000);
    assert_eq!(world.take_served().judged.len(), 170);

    // The whole night long every later page is looked at again.
    world.write(0, "Small task");
    for _ in 0..12 * 60 {
        world.wait(60_000);
        world.serve();
    }
    assert_eq!(world.take_served().judged.len(), 120);

    world.write(175, "Big task of today");
    world.wait(8_000);
    world.serve();
    assert_eq!(world.take_served().judged, [175]);
}
