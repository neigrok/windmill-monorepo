use std::collections::BTreeSet;
use std::env;

use device_app::journal::TypedPage;
use device_app::turn::{End, Lane};
use device_journal::journal::Journal;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::Heard;
use product_journal::day::Day;
use sync_replica::instance::presence::Presence;

use crate::pages::Folder;
use crate::refusals::ReadRefusals;
use crate::whole_phone::{Services, WholePhone};

// Two phones of one person who writes and deletes words of one long day on both, each word once. Together the words are often more than a page may hold, and the service then refuses a save for good.
struct Walk<'s> {
    services: &'s Services,
    folders: &'s [Folder; 2],
    phones: Vec<WholePhone<'s>>,
    chance: u64,
    // The words each phone was given, and those that somebody deleted.
    typed: [BTreeSet<String>; 2],
    deleted: BTreeSet<String>,
    // How many refusals a save let go of.
    carried: u64,
}

impl<'s> Walk<'s> {
    fn new(services: &'s Services, folders: &'s [Folder; 2], seed: u64) -> Walk<'s> {
        let phones = folders.iter().map(|folder| WholePhone::signed_in(folder, services));
        let mut walk = Walk {
            services,
            folders,
            phones: phones.collect(),
            chance: seed * 7919,
            typed: [BTreeSet::new(), BTreeSet::new()],
            deleted: BTreeSet::new(),
            carried: 0,
        };

        let long = "x".repeat(131_000);
        assert!(walk.saves(0, &long, ""));
        walk.syncs(0);
        walk.syncs(1);
        walk
    }

    fn below(&mut self, end: usize) -> usize {
        self.chance = self
            .chance
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.chance >> 33) as usize % end
    }

    fn shown(&self, phone: usize) -> String {
        let room = self.phones[phone].device.journal_room().0.unwrap();
        let page = room.shown().page(Day::new("2026-01-01").unwrap());
        page.document().body().to_owned()
    }

    fn refused_days(&self, phone: usize) -> Vec<String> {
        let room = self.phones[phone].device.journal_room().0.unwrap();
        room.shown().refused_days().iter().map(|day| day.text()).collect()
    }

    fn words(&self, phone: usize) -> Vec<String> {
        self.shown(phone).split_whitespace().map(str::to_owned).collect()
    }

    // The refusals that stand on a phone, as another opening of its store reads them.
    fn standing(&self, phone: usize) -> BTreeSet<String> {
        let place = DataPlace::new(self.folders[phone].path(), self.folders[phone].path());
        let journal = Journal::new(&place, Presence::new(true)).unwrap();
        let refusals = journal.store().read(ReadRefusals).unwrap().into_parts().0;
        refusals.all().iter().map(|refusal| refusal.as_read().id().to_owned()).collect()
    }

    // Whether the page was not too long to be saved.
    fn saves(&mut self, number: usize, words: &str, over: &str) -> bool {
        let standing = self.standing(number);
        let phone = &mut self.phones[number];
        let room = phone.device.journal_room().0.unwrap();
        let typed = TypedPage::new(Day::new("2026-01-01").unwrap(), words, over);
        let answer = phone.device.save_page(&room, typed);
        phone.follow(answer.turn().clone());

        let left = self.standing(number);
        self.carried += standing.difference(&left).count() as u64;

        match answer.end() {
            End::Done(()) => true,
            End::Refused(_) => false,
            end @ (End::NotWritten | End::NotKnown) => panic!("{end:?}"),
        }
    }

    fn syncs(&mut self, phone: usize) {
        let turn = self.phones[phone].device.hear(Lane::Journal, Heard::InFront);
        self.phones[phone].follow(turn);
    }

    fn step(&mut self, number: usize) {
        let phone = self.below(2);
        match self.below(10) {
            0..=4 => {
                let shown = self.shown(phone);
                let mut words = self.words(phone);
                let place = 1 + self.below(words.len());
                let word = format!("w{number:0>15}");
                words.insert(place, word.clone());
                if self.saves(phone, &words.join(" "), &shown) {
                    self.typed[phone].insert(word);
                }
            }
            5..=6 => {
                let shown = self.shown(phone);
                let mut words = self.words(phone);
                let place = self.below(words.len());
                if place > 0 {
                    let word = words.remove(place);
                    if self.saves(phone, &words.join(" "), &shown) {
                        self.deleted.insert(word);
                    }
                }
            }
            7 => {
                let is_down = self.phones[phone].down.is_some();
                self.phones[phone].down = (!is_down).then_some(Lane::Journal);
            }
            8 => self.syncs(phone),
            9 => {
                let down = self.phones[phone].down;
                self.phones[phone] = WholePhone::new(&self.folders[phone], self.services);
                self.phones[phone].down = down;
            }
            _ => unreachable!("there are ten things to do"),
        }
    }

    // Each word that nobody deleted stands on a page once, and none stands there twice.
    fn check(&self, phone: usize, typed: &BTreeSet<String>, at: &str) {
        let words = self.words(phone);
        let once: BTreeSet<String> = words.iter().cloned().collect();
        assert_eq!(
            once.len(),
            words.len(),
            "{at}: phone {phone} says a word twice: {:?}",
            &words[1..]
        );
        let lost: Vec<&String> = typed
            .iter()
            .filter(|word| !self.deleted.contains(*word) && !once.contains(*word))
            .collect();
        assert_eq!(
            lost,
            Vec::<&String>::new(),
            "{at}: phone {phone} lost words, and shows {:?}",
            &words[1..]
        );
    }
}

#[test]
fn on_any_walk_of_two_phones_no_word_is_lost_and_none_is_said_twice() {
    let walks = env::var("FUZZ_N").map_or(4, |walks| walks.parse().unwrap());
    let mut met = 0;

    for seed in 1..=walks {
        let services = Services::new();
        let folders = [
            Folder::new(&format!("walk_first_{seed}")),
            Folder::new(&format!("walk_second_{seed}")),
        ];
        let mut walk = Walk::new(&services, &folders, seed);
        for number in 0..80 {
            walk.step(number);
            for phone in 0..2 {
                walk.check(
                    phone,
                    &walk.typed[phone],
                    &format!("seed {seed}, step {number}"),
                );
            }
        }

        // The page is made shorter, and each phone writes once more.
        for phone in [0, 1, 0, 1] {
            walk.phones[phone].down = None;
            walk.syncs(phone);
        }
        let shown = walk.shown(0);
        let shorter = shown.trim_start_matches('x');
        assert!(walk.saves(0, &format!("x{shorter}"), &shown));
        walk.syncs(1);
        for phone in 0..2 {
            let shown = walk.shown(phone);
            assert!(walk.saves(phone, &format!("{shown} last{phone}"), &shown));
        }
        for phone in [0, 1, 0, 1] {
            walk.syncs(phone);
        }

        let all: BTreeSet<String> = walk.typed[0].union(&walk.typed[1]).cloned().collect();
        for phone in 0..2 {
            walk.check(phone, &all, &format!("seed {seed}, at the end"));
        }
        assert_eq!(walk.shown(0), walk.shown(1), "seed {seed}");
        met += walk.carried;
    }
    assert!(
        met > walks,
        "refused words were carried on {met} times alone"
    );
}

// Two phones write a day at once, and the two together are longer than a page may be. The refused words stay in the page they were written on, which is then too long to be saved until it is made shorter. That save brings them to both phones.
#[test]
fn a_refused_page_is_shown_whole_and_the_save_that_makes_it_shorter_carries_it_on() {
    let services = Services::new();
    let folders = [
        Folder::new("too_long_first"),
        Folder::new("too_long_second"),
    ];
    let mut walk = Walk::new(&services, &folders, 1);
    walk.phones[1].down = Some(Lane::Journal);
    let start = walk.shown(0);
    let first = format!("{start} {}", "a".repeat(60));
    let second = format!("{start} {}", "b".repeat(60));
    assert!(walk.saves(0, &first, &start));
    assert!(walk.saves(1, &second, &start));
    let phone = &mut walk.phones[1];
    let room = phone.device.journal_room().0.unwrap();
    let next_day = Day::new("2026-01-02").unwrap();
    let answer = phone.device.save_page(&room, TypedPage::new(next_day, "Small task", ""));
    assert_eq!(answer.end(), &End::Done(()));
    phone.follow(answer.turn().clone());
    assert_eq!(walk.refused_days(1), [""; 0]);

    walk.phones[1].down = None;
    walk.syncs(1);
    let whole = walk.shown(1);
    assert_eq!(walk.refused_days(1), ["2026-01-01"]);
    let both = |words: &str| words.contains(&"a".repeat(60)) && words.contains(&"b".repeat(60));
    assert!(both(&whole) && whole.len() > 131_072);
    assert_eq!(walk.shown(0), first);
    assert!(!walk.saves(1, &format!("{whole} more"), &whole));
    assert_eq!(walk.shown(1), whole);

    let shorter = whole.trim_start_matches('x').to_owned();
    assert!(walk.saves(1, &shorter, &whole));
    walk.syncs(0);

    assert_eq!(walk.refused_days(1), [""; 0]);
    assert!(both(&shorter));
    assert_eq!(walk.shown(0), shorter);
    assert_eq!(walk.shown(1), walk.shown(0));
}

// Nothing is left to write where only the refused words go, or the whole page does and no record holds it: the refusal goes alone, and the screen is told that the page is another.
#[test]
fn refused_words_that_a_person_takes_out_do_not_come_back() {
    let services = Services::new();
    let folders = [
        Folder::new("taken_out_first"),
        Folder::new("taken_out_second"),
    ];
    let mut walk = Walk::new(&services, &folders, 1);
    walk.phones[1].down = Some(Lane::Journal);
    let start = walk.shown(0);
    let first = format!("{start} {}", "a".repeat(60));
    assert!(walk.saves(0, &first, &start));
    assert!(walk.saves(1, &format!("{start} {}", "b".repeat(60)), &start));
    walk.phones[1].down = None;
    walk.syncs(1);

    let whole = walk.shown(1);
    let phone = &walk.phones[1];
    let room = phone.device.journal_room().0.unwrap();
    let day = Day::new("2026-01-01").unwrap();
    let answer = phone.device.save_page(&room, TypedPage::new(day, &first, &whole));

    assert_eq!(answer.end(), &End::Done(()));
    assert_eq!(answer.turn().changed(), [Lane::Journal]);
    assert_eq!(walk.refused_days(1), [""; 0]);
    walk.syncs(1);
    assert_eq!(walk.shown(1), first);
    assert_eq!(walk.shown(0), first);
}

#[test]
fn a_page_that_is_deleted_goes_with_the_words_that_were_refused() {
    let services = Services::new();
    let folders = [Folder::new("deleted_first"), Folder::new("deleted_second")];
    let mut walk = Walk::new(&services, &folders, 1);
    walk.phones[1].down = Some(Lane::Journal);
    let start = walk.shown(0);
    assert!(walk.saves(0, &format!("{start} {}", "a".repeat(60)), &start));
    assert!(walk.saves(1, &format!("{start} {}", "b".repeat(60)), &start));
    walk.phones[1].down = None;
    walk.syncs(1);

    let phone = &mut walk.phones[1];
    let room = phone.device.journal_room().0.unwrap();
    let answer = phone.device.delete_page(&room, Day::new("2026-01-01").unwrap());
    assert_eq!(answer.end(), &End::Done(()));
    phone.follow(answer.turn().clone());
    walk.syncs(0);

    assert_eq!(walk.refused_days(1), [""; 0]);
    assert_eq!([walk.shown(0), walk.shown(1)], ["", ""]);
}

// The day has no page on the account any more, and the words that it never took stand on the phone that wrote them still.
#[test]
fn refused_words_stay_in_sight_where_their_page_is_deleted_elsewhere() {
    let services = Services::new();
    let folders = [Folder::new("gone_first"), Folder::new("gone_second")];
    let mut walk = Walk::new(&services, &folders, 1);
    walk.phones[1].down = Some(Lane::Journal);
    let start = walk.shown(0);
    let refused = "b".repeat(60);
    assert!(walk.saves(0, &format!("{start} {}", "a".repeat(60)), &start));
    assert!(walk.saves(1, &format!("{start} {refused}"), &start));
    walk.phones[1].down = None;
    walk.syncs(1);

    let phone = &mut walk.phones[0];
    let room = phone.device.journal_room().0.unwrap();
    let answer = phone.device.delete_page(&room, Day::new("2026-01-01").unwrap());
    phone.follow(answer.turn().clone());
    walk.syncs(1);
    let left = walk.shown(1);
    assert_eq!(left.trim(), refused);
    assert_eq!(walk.refused_days(1), ["2026-01-01"]);

    assert!(walk.saves(1, &format!("{left} more"), &left));
    walk.syncs(0);
    assert_eq!(walk.refused_days(1), [""; 0]);
    assert_eq!(walk.shown(0), format!("{left} more"));
}
