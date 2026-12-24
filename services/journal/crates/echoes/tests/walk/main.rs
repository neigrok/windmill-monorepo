#![cfg(test)]

mod store;
mod world;

use std::collections::{BTreeMap, BTreeSet};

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
    world.silence(BTreeSet::from([0]));

    for minute in 0..24 * 60 - 1 {
        if minute % 120 == 0 {
            world.write(0, &format!("Big task number{minute}"));
        }
        world.wait(60_000);
        world.answer_elsewhere();
        world.serve();
    }

    assert_eq!(world.take_unanswered(), BTreeMap::from([(0, 4)]));
}

#[test]
fn a_backlog_that_is_never_answered_is_asked_about_less_and_less() {
    let mut world = World::backlog(5);
    world.silence((0..5).collect());

    world.live(27 * 24);

    // At once, after 6 hours, a day, and then three weeks.
    let six_times = (0..5).map(|page| (page, 6));
    assert_eq!(world.take_unanswered(), six_times.collect());
}

#[test]
fn while_no_call_at_all_is_answered_no_page_of_a_backlog_takes_another_s_turn() {
    let mut world = World::backlog(5);
    world.silence((0..5).collect());

    // Nobody else is answered either, so that the pause grows to its longest.
    for _ in 0..27 * 24 * 6 {
        world.wait(600_000);
        world.serve();
    }

    let six_times = (0..5).map(|page| (page, 6));
    assert_eq!(world.take_unanswered(), six_times.collect());
}

#[test]
fn an_edit_of_an_old_day_reaches_the_later_pages_past_one_that_is_never_answered() {
    let mut world = World::alone(48);
    world.write(0, "lisbon tickets are cheap.");
    world.write(12, "a page no model finishes.");
    world.write(40, "saw marta and her new violin.");
    world.silence(BTreeSet::from([12]));
    world.live(72);
    assert_eq!(world.echoes(40), BTreeSet::new());

    world.write(0, "lisbon tickets are cheap. marta sold the violin.");
    world.live(8);

    assert_eq!(world.echoes(40), BTreeSet::from([0]));
}

#[test]
fn a_new_segmenter_has_today_s_page_judged_twice_however_many_pages_it_echoes() {
    let topics = [
        "marta", "violin", "lisbon", "tickets", "garden", "piano", "thesis", "dentist",
    ];
    let mut world = World::alone(48);
    for (number, topic) in topics.iter().enumerate() {
        world.write(number, &format!("{topic} again. {topic} slow."));
    }
    world.settle();

    world.wait(48 * 3_600_000);
    world.take_served();
    world.move_versions("joined", "first");
    let every_topic = topics.map(|topic| format!("about {topic} now."));
    world.write(40, &every_topic.join(" "));
    world.live(6);

    // Once as it is saved, and once when every page it could echo is cut again.
    let judged = world.take_served().judged;
    assert_eq!(judged.iter().filter(|page| **page == 40).count(), 2);
}

#[test]
fn a_page_that_is_never_answered_leaves_a_new_segmenter_the_cuts_of_the_month() {
    let mut world = World::alone(48);
    for number in 0..41 {
        world.write(number, &format!("Big task number{number}. It rained."));
    }
    world.silence(BTreeSet::from([20]));
    world.live(19 * 24);
    world.take_served();

    world.move_versions("joined", "first");
    world.write(47, "Small task");
    world.live(24);

    let newest_first = (0..41).rev().filter(|page| *page != 20);
    assert_eq!(world.take_served().cut, newest_first.collect::<Vec<_>>());
}

#[test]
fn a_page_of_a_day_without_answers_is_judged_though_the_cuts_of_the_month_are_spent() {
    let mut world = World::alone(180);
    for number in 0..130 {
        world.write(number, &format!("Big task number{number}. It rained."));
    }
    world.wait(72 * 3_600_000);
    world.live(48);
    assert_eq!(world.take_served().cut.len(), 100);

    world.write(175, "Big task of today");
    world.silence(BTreeSet::from([175]));
    world.live(24);
    world.silence(BTreeSet::new());
    world.live(8);

    assert_eq!(world.take_unanswered(), BTreeMap::from([(175, 2)]));
    assert_eq!(world.take_served().judged, [175]);
}

#[test]
fn a_journal_saved_in_one_day_is_cut_outside_the_month_s_cuts_for_that_day_alone() {
    let mut world = World::alone(200);
    for number in 0..200 {
        world.write(number, &format!("Big task number{number}. It rained."));
    }

    for _ in 0..200 {
        world.wait(60_000);
        world.serve();
    }
    world.live(72);

    let left_after_160: Vec<usize> = (0..40).rev().collect();
    assert_eq!(world.take_served().cut, left_after_160);
}

#[test]
fn a_page_left_without_writing_takes_its_echoes_along_and_no_answer_under_way() {
    let mut world = World::alone(48);
    world.write(0, "marta sold the violin.");
    world.settle();
    world.write(40, "saw marta and her new violin.");
    world.settle();
    assert_eq!(world.echoes(40), BTreeSet::from([0]));

    world.wait(24 * 3_600_000);
    world.take_served();
    world.write(0, "marta kept the violin.");
    world.wait(8_000);
    assert!(world.interrupt(0, " "));

    assert_eq!(world.echoes(40), BTreeSet::new());
    world.settle();
    assert_eq!(world.take_served().judged, [40]);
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
    // A word for each page, of letters that few of the others have.
    let word = |number: usize| -> String {
        let letters = (0..6).map(|place| (number * (place + 3) + place * place * 5) % 26);
        letters.map(|letter| char::from(b'a' + letter as u8)).collect()
    };
    let mut world = World::alone(180);
    for number in 0..170 {
        world.write(number, &word(number));
        world.wait(1_200_000);
        world.serve();
    }
    world.wait(48 * 3_600_000);
    assert_eq!(world.take_served().judged.len(), 170);

    // The whole night long every later page is looked at again, and the curator asked about the word it finds there.
    let words: Vec<String> = (7..170).map(|number| format!("{} task.", word(number))).collect();
    world.write(0, &words.join(" "));
    for _ in 0..12 * 60 {
        world.wait(60_000);
        world.serve();
    }
    assert_eq!(world.busiest_day(), 120);
    world.take_served();

    world.write(175, "Big task of today");
    world.wait(8_000);
    world.serve();
    assert_eq!(world.take_served().judged, [175]);
}
