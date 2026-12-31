use std::collections::BTreeMap;
use std::fs;

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::device::Device;
use device_app::turn::{Lane, Turn};
use device_kit::acts::Held;
use device_kit::syncing::orders::Heard;
use device_kit::watch::{Observed, Watch};
use device_roadmap::acts::mark_step::StepMark;
use device_roadmap::details::RoadmapDetails;
use device_roadmap::list::RoadmapList;
use device_roadmap::open::Asked;
use device_roadmap::step::draft::{Saving, StepDraft, Typed};
use device_roadmap::step::page::StepPage;
use product_journal::day::Day;
use product_roadmap::ids::TreeId;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % end
    }
}

// What a phone has read of its roadmaps and holds on to, as its screens do.
pub struct KeptReadings {
    list: Option<Observed<Held<RoadmapList>>>,
    roadmaps: BTreeMap<TreeId, Observed<Asked>>,
    chance: Chance,
    // How often one that was held was called current, and how often outdated.
    current: usize,
    outdated: usize,
}

impl KeptReadings {
    fn new(seed: u64) -> KeptReadings {
        KeptReadings {
            list: None,
            roadmaps: BTreeMap::new(),
            chance: Chance(seed),
            current: 0,
            outdated: 0,
        }
    }

    // Reads all of it once more: what is called current is what a person would read now. What is outdated is held on to for a while.
    pub fn compare(&mut self, device: &Device) -> Turn {
        let (list, mut turn) = device.roadmaps();
        let list = list.unwrap();
        let listed = list.answer().shown().listings().iter().map(|listing| listing.tree());
        let mut trees: Vec<TreeId> = self.roadmaps.keys().copied().chain(listed).collect();
        trees.sort();
        trees.dedup();

        if let Some(held) = &self.list
            && !device.is_roadmap_outdated(held.watch()).0
        {
            assert_eq!(shown_list(held), shown_list(&list));
            self.current += 1;
        } else if self.takes_another() {
            self.list = Some(list);
        }

        for tree in trees {
            let (asked, read) = device.open_roadmap(tree);
            let asked = asked.unwrap();
            turn = turn.followed_by(read);

            if let Some(held) = self.roadmaps.get(&tree)
                && !device.is_roadmap_outdated(held.watch()).0
            {
                assert_eq!(shown_roadmap(held), shown_roadmap(&asked));
                self.current += 1;
            } else if self.takes_another() {
                self.roadmaps.insert(tree, asked);
            }
        }
        turn
    }

    fn takes_another(&mut self) -> bool {
        self.outdated += 1;

        self.chance.below(3) > 0
    }
}

// What the rest of it waits for changes with the network, and no reading knows of that.
fn shown_list(list: &Observed<Held<RoadmapList>>) -> (RoadmapList, bool) {
    let list = list.answer().shown();

    (list.clone().with_awaits(None), list.awaits().is_some())
}

// None of one that is not here, or not all of it.
fn shown_roadmap(
    asked: &Observed<Asked>,
) -> Option<(String, Vec<StepPage>, Option<RoadmapDetails>)> {
    let Asked::Open(open) = asked.answer() else {
        return None;
    };

    let open = open.shown();
    let pages = open.rows().iter().map(|row| open.page(row.step()).unwrap());
    Some((open.title().to_owned(), pages.collect(), open.details()))
}

// Something that a person does with a roadmap of theirs, or that comes over the phone.
fn go_on(phone: &mut WholePhone<'_>, chance: &mut Chance) {
    match chance.below(24) {
        0 => {
            let number = chance.below(1_000);
            phone.plants_roadmap(&format!("# Roadmap {number}\n\n- Big task\n- Small task\n"));
        }
        1 => phone.down = Some(Lane::Roadmap),
        2 => phone.slow = Some(Lane::Roadmap),
        3 | 4 => {
            phone.slow = None;
            phone.late_answers_come();
        }
        5..=8 => {
            phone.down = None;
            phone.comes_to_the_front();
        }
        9 => match phone.credentials.is_empty() {
            true => {
                let progress = phone.signs_in("John Doe");
                if let Progress::Stands(Standstill::Asks(_)) = progress {
                    phone.answers(SignInChoice::Add);
                }
            }
            false => {
                let progress = phone.leaves("John Doe");
                if let Progress::Stands(Standstill::AsksToLeave(_)) = progress {
                    phone.answers_to_leave(SignOutAnswer::Keep);
                }
            }
        },
        10..=12 => change_folders(phone, chance),
        _ => change_roadmap(phone, chance),
    }
}

// Few names, so that both phones make folders of one name.
fn change_folders(phone: &mut WholePhone<'_>, chance: &mut Chance) {
    let device = &phone.device;
    let list = device.roadmaps().0.unwrap().into_parts().0;
    let trees: Vec<TreeId> = list.shown().listings().iter().map(|listing| listing.tree()).collect();
    let tree = (!trees.is_empty()).then(|| trees[chance.below(trees.len())]);
    let name = ["Work", "Reading", "Old"][chance.below(3)];

    let folders = list.shown().folders();
    if folders.is_empty() || chance.below(4) == 0 {
        let made = device.create_folder(&list, name, tree);
        phone.follow(made.turn().clone());
        return;
    }

    let folder = folders[chance.below(folders.len())].id();
    let turn = match (chance.below(6), tree) {
        (0, _) => device.rename_folder(&list, folder, name).turn().clone(),
        (1, _) => device
            .write_folder_guide(&list, folder, Typed::new(name.to_owned(), String::new()))
            .turn()
            .clone(),
        (2, _) => {
            let asked = trees.into_iter().take(chance.below(2)).collect();
            device.delete_folder(&list, folder, asked).turn().clone()
        }
        (3, Some(tree)) => device.file_roadmap(&list, tree, None).turn().clone(),
        (4, Some(tree)) => device.file_roadmap(&list, tree, Some(folder)).turn().clone(),
        (_, _) => device.settle_folders(&list).turn().clone(),
    };
    phone.follow(turn);
}

fn change_roadmap(phone: &mut WholePhone<'_>, chance: &mut Chance) {
    let list = phone.device.roadmaps().0.unwrap().into_parts().0;
    let trees: Vec<TreeId> = list.shown().listings().iter().map(|listing| listing.tree()).collect();
    if trees.is_empty() {
        return;
    }

    let tree = trees[chance.below(trees.len())];
    let asked = phone.device.open_roadmap(tree).0.unwrap().into_parts().0;
    let Asked::Open(open) = asked else {
        return;
    };

    let rows = open.shown().rows();
    let step = rows[chance.below(rows.len())].step().clone();
    let words = format!("Words {}", chance.below(1_000));
    let typed = Typed::new(words.clone(), String::new());
    let device = &phone.device;
    let answer = match chance.below(12) {
        0 => device.rename_roadmap(&open, &words),
        1 => device.rename_step(&open, step, &words),
        2 => device.keep_draft(&open, step, StepDraft::default().with_note(Some(typed))),
        3 => {
            let saved = StepDraft::default().with_note(Some(typed));
            device.save_step(&open, step, Saving::new(saved, StepDraft::default()))
        }
        4 => device.write_guide(&open, typed),
        5 => {
            let opened = trees[chance.below(trees.len())];
            device.point_step(&open, step, Some(opened))
        }
        6 => device.delete_steps(&open, vec![step]),
        7 if trees.len() > 3 => device.delete_roadmap(&list, tree),
        8 => device.mark_step(&open, step, StepMark::Reset),
        _ => {
            let complete = StepMark::Complete { out_of_order: true };
            device.mark_step(&open, step, complete)
        }
    };
    phone.follow(answer.turn().clone());

    // A delete waits on the phone until its app is left.
    if chance.below(2) == 0 {
        let left = phone.device.hear(Lane::Roadmap, Heard::Behind);
        phone.follow(left);
    }
}

// John goes on with his roadmaps on two phones, whose network comes and goes. He leaves his account and comes back to it, and each app is ended now and then, though what it had read is held on to here. After every turn, whatever is called current is just what would be read then.
#[test]
fn a_reading_that_is_called_current_is_what_would_be_read_now() {
    let mut current = 0;
    let mut outdated = 0;

    for seed in 1..=3 {
        let services = Services::new();
        let mut chance = Chance(seed);
        let folders = [0, 1].map(|phone| Folder::new(&format!("kept_{seed}_{phone}")));
        let mut phones = folders.each_ref().map(|folder| {
            let mut phone = WholePhone::new(folder, &services);
            phone.kept = Some(KeptReadings::new(seed));
            phone.signs_in("John Doe");
            phone
        });

        for _ in 0..70 {
            let held = chance.below(2);
            go_on(&mut phones[held], &mut chance);

            if chance.below(30) == 0 {
                let ended = &mut phones[held];
                let mut opened = WholePhone::new(&folders[held], &services);
                opened.credentials = ended.credentials.clone();
                opened.kept = ended.kept.take();
                *ended = opened;
            }
        }

        for phone in phones {
            let kept = phone.kept.as_ref().unwrap();
            current += kept.current;
            outdated += kept.outdated;
        }
    }
    assert!(
        current > 1_000 && outdated > 200,
        "{current} current, {outdated} outdated"
    );
}

// John writes and erases pages on two phones, whose network comes and goes, and leaves his account and comes back to it. A copy of the phone's stores that is opened for the first time has kept nothing, so it reads every page.
#[test]
fn a_journal_that_goes_on_is_drawn_as_one_that_is_read_whole() {
    let drawn = |device: &Device| {
        let room = device.journal_room().0.unwrap();
        format!("{:?}", room.shown())
    };

    for seed in 1..=3 {
        let services = Services::new();
        let mut chance = Chance(seed);
        let folders = [0, 1].map(|phone| Folder::new(&format!("kept_journal_{seed}_{phone}")));
        let mut phones = folders.each_ref().map(|folder| {
            let mut phone = WholePhone::new(folder, &services);
            phone.signs_in("John Doe");
            phone
        });

        for step in 0..60 {
            let held = chance.below(2);
            let phone = &mut phones[held];
            let day =
                Day::new(["2030-01-01", "2030-01-02", "2030-01-03"][chance.below(3)]).unwrap();
            let room = phone.device.journal_room().0.unwrap();
            let words = room.shown().page(day).document().body().to_owned();
            match chance.below(10) {
                0 => phone.down = Some(Lane::Journal),
                1 | 2 => {
                    phone.down = None;
                    phone.comes_to_the_front();
                }
                3 => match phone.credentials.is_empty() {
                    true => {
                        let progress = phone.signs_in("John Doe");
                        if let Progress::Stands(Standstill::Asks(_)) = progress {
                            phone.answers(SignInChoice::Add);
                        }
                    }
                    false => {
                        let progress = phone.leaves("John Doe");
                        if let Progress::Stands(Standstill::AsksToLeave(_)) = progress {
                            phone.answers_to_leave(SignOutAnswer::Keep);
                        }
                    }
                },
                4 | 5 => {
                    let erased = phone.device.delete_page(&room, day);
                    phone.follow(erased.turn().clone());
                }
                _ => phone.writes_over(&day.text(), &words, &format!("{words} Line {step}.")),
            }

            let copy = folders[held].copied(&format!("kept_journal_{seed}_{step}_copy"));
            let read_whole = WholePhone::new(&copy, &services);
            assert_eq!(
                drawn(&phones[held].device),
                drawn(&read_whole.device),
                "step {step} of seed {seed}"
            );
        }
    }
}

// What a mark brings back is told in three turns: that it is sent, that it was taken, and when the service had it. Only the last is read by anybody, since it dates the step and its roadmap.
#[test]
fn a_mark_that_comes_back_outdates_what_was_read_after_it_once() {
    let services = Services::new();
    let folder = Folder::new("kept_after_a_mark");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.plants_roadmap("# Original roadmap\n\n- Big task\n");
    let open = phone.first_roadmap();
    let step = open.shown().rows()[1].step().clone();

    let watches = |phone: &WholePhone<'_>| {
        let list = phone.device.roadmaps().0.unwrap();
        let roadmap = phone.device.open_roadmap(open.shown().tree()).0.unwrap();
        [list.into_parts().1, roadmap.into_parts().1]
    };
    let outdated = |phone: &WholePhone<'_>, watches: &[Watch; 2]| {
        watches.each_ref().map(|watch| phone.device.is_roadmap_outdated(watch).0)
    };
    let before = watches(&phone);
    let complete = StepMark::Complete { out_of_order: true };
    let marked = phone.device.mark_step(&open, step, complete);
    let after = watches(&phone);
    assert_eq!(
        [&before, &after].map(|read| outdated(&phone, read)),
        [[true; 2], [false; 2]]
    );

    phone.slow = Some(Lane::Roadmap);
    phone.follow(marked.turn().clone());
    assert_eq!(outdated(&phone, &after), [false; 2]);
    phone.late_answers_come();
    assert_eq!(outdated(&phone, &after), [false; 2]);
    phone.late_answers_come();
    assert_eq!(outdated(&phone, &after), [true; 2]);
}

#[test]
fn a_store_that_was_opened_again_or_does_not_open_calls_every_reading_outdated() {
    let services = Services::new();
    let folder = Folder::new("kept_from_another_opening");
    let phone = WholePhone::new(&folder, &services);
    let watch = phone.device.roadmaps().0.unwrap().into_parts().1;
    assert!(!phone.device.is_roadmap_outdated(&watch).0);
    drop(phone);

    let opened = WholePhone::new(&folder, &services);
    assert!(opened.device.is_roadmap_outdated(&watch).0);
    drop(opened);

    fs::write(
        folder.path().join("stores/roadmap/roadmap.db"),
        "Original entity ".repeat(100),
    )
    .unwrap();
    let shut = WholePhone::new(&folder, &services);
    assert!(shut.device.is_roadmap_outdated(&watch).0);
}
