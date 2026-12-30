use std::time::Instant;

use device_kit::acts::Held;
use device_roadmap::coach::ability::ReadAbility;
use device_roadmap::coach::readings::{AnswerRead, AnsweredRead};
use device_roadmap::coach::standing_reading::{Extent, StandingReading};
use sync_core::jcs::Canonical;

use crate::phone::{Folder, Phone, parsed};

impl Phone {
    // The answer of a read, or its refusal, and what that took of the store.
    fn answer(&self, ability: ReadAbility, input: &str, extent: Extent) -> String {
        let reading = StandingReading::new(extent).with_stamps();
        let read = AnswerRead::new(ability, parsed(input), Some(Phone::tree()), reading);
        let read: Held<AnsweredRead> =
            self.roadmaps.store().read(read).unwrap().into_parts().0.unwrap();

        match read.shown().answer() {
            Ok(answer) => Canonical::new(answer).as_str().to_owned(),
            Err(refusal) => format!("refused: {}", refusal.code().name()),
        }
    }

    // A roadmap whose every step but its first follows the one before it.
    pub fn grow(&self, tree: &str, title: &str, steps: usize) {
        let listed = format!(r#"[{{"op":"create","t":"tree","id":"{tree}"}}]"#);
        self.write(1000, "self/roadmap", &listed);

        let named = format!(
            r#"{{"op":"write","t":"meta","id":"meta","f":{{"title":"{title}","guide":"Its guide"}}}}"#
        );
        let made = (0..steps).map(|step| {
            format!(
                r#"{{"op":"create","t":"node","id":"step{step:04}","f":{{"label":"Task {step}","description":"Words about task {step}"}}}}"#
            )
        });
        let linked = (1..steps).map(|step| {
            let before = step - 1;
            format!(
                r#"{{"op":"put","t":"edge","id":["step{before:04}","step{step:04}"],"present":true}}"#
            )
        });
        let writes: Vec<String> = [named].into_iter().chain(made).chain(linked).collect();
        for chunk in writes.chunks(100) {
            self.write(
                1000,
                &format!("tree/{tree}"),
                &format!("[{}]", chunk.join(",")),
            );
        }
    }

    fn point(&self, tree: &str, step: &str, opens: &str) {
        let pointed = format!(
            r#"[{{"op":"put","t":"pointer","id":"{step}","present":true,"f":{{"opens":"{opens}"}}}}]"#
        );

        self.write(1000, &format!("self/overlay/{tree}"), &pointed);
    }
}

fn asked() -> Vec<(ReadAbility, &'static str)> {
    let inputs = [
        ("list_trees", "{}"),
        ("get_tree", r#"{"treeId":"t_000000000000000a"}"#),
        (
            "get_nodes",
            r#"{"treeId":"t_000000000000000a","nodeIds":["step0000","step0002","step0003"]}"#,
        ),
        (
            "find_nodes",
            r#"{"treeId":"t_000000000000000a","query":"task"}"#,
        ),
        ("get_progress", r#"{"treeId":"t_000000000000000a"}"#),
        ("get_diagnostics", r#"{"treeId":"t_000000000000000a"}"#),
    ];

    let named = |name: &str| ReadAbility::all().into_iter().find(|read| read.name() == name);
    let asked = inputs.into_iter().map(|(name, input)| (named(name).unwrap(), input));
    let asked: Vec<_> = asked.collect();
    assert_eq!(asked.len(), ReadAbility::all().len());
    asked
}

#[test]
fn a_read_of_one_roadmap_is_answered_from_what_is_around_it_as_from_all_there_is() {
    let folder = Folder::new("extents");
    let phone = Phone::new(folder.path());
    let opened = "t_000000000000000b";
    let next = "t_000000000000000c";
    let apart = "t_000000000000000d";
    phone.grow(Phone::TREE, "Original roadmap", 4);
    phone.grow(opened, "The one it opens", 3);
    phone.grow(next, "The one that opens", 2);
    phone.grow(apart, "One apart", 1);
    phone.point(Phone::TREE, "step0001", opened);
    phone.point(opened, "step0002", next);
    phone.point(next, "step0000", Phone::TREE);

    let mut differ = Vec::new();
    for (ability, input) in asked() {
        let whole = phone.answer(ability, input, Extent::Whole);
        let around = phone.answer(ability, input, Extent::Around(Phone::tree()));
        assert!(
            !around.starts_with("refused"),
            "{}: {around}",
            ability.name()
        );
        if whole != around {
            differ.push(ability.name());
        }
    }
    assert_eq!(differ, ["list_trees"]);
}

#[test]
#[ignore = "it measures, in a release build"]
fn what_each_read_costs_of_five_thousand_steps() {
    let folder = Folder::new("costs");
    let phone = Phone::new(folder.path());
    phone.grow(Phone::TREE, "Original roadmap", 5000);

    for (ability, input) in asked() {
        let extent = match ability {
            ReadAbility::ListTrees => Extent::Whole,
            ReadAbility::GetTree
            | ReadAbility::GetNodes
            | ReadAbility::FindNodes
            | ReadAbility::GetProgress
            | ReadAbility::GetDiagnostics => Extent::Around(Phone::tree()),
        };
        let mut took: Vec<u128> = (0..9)
            .map(|_| {
                let started = Instant::now();
                phone.answer(ability, input, extent.clone());
                started.elapsed().as_micros()
            })
            .collect();
        took.sort_unstable();
        println!("{}: {} us, at most {} us", ability.name(), took[4], took[8]);
    }
}

#[test]
fn the_guide_of_the_folder_a_roadmap_is_in_is_read_before_its_own_until_the_folder_goes() {
    let folder = Folder::new("folder_guide");
    let phone = Phone::new(folder.path());
    phone.grow(Phone::TREE, "Original roadmap", 1);
    let listed = |change: &str| phone.write(1000, "self/roadmap", &format!("[{change}]"));
    listed(
        r#"{"op":"create","t":"folder","id":"f_0000000000000001","f":{"name":"Work","guide":"Small steps"}}"#,
    );

    // A turn beside no roadmap reads them all, and is told the same.
    let guides = || {
        let [around, whole] = [Extent::Around(Phone::tree()), Extent::Whole].map(|extent| {
            let (get_tree, input) =
                asked().into_iter().find(|(read, _)| read.name() == "get_tree").unwrap();
            let answer = phone.answer(get_tree, input, extent);
            Canonical::new(parsed(&answer).get("guides").unwrap()).as_str().to_owned()
        });
        assert_eq!(whole, around);
        around
    };
    let own = r#"{"text":"Its guide","title":"Original roadmap","treeId":"t_000000000000000a","yours":true}"#;
    let filed =
        r#"{"folderId":"f_0000000000000001","text":"Small steps","title":"Work","yours":true}"#;
    assert_eq!(guides(), format!("[{own}]"));

    listed(&format!(
        r#"{{"op":"update","t":"tree","id":"{}","f":{{"folder":"f_0000000000000001"}}}}"#,
        Phone::TREE
    ));
    assert_eq!(guides(), format!("[{filed},{own}]"));

    listed(r#"{"op":"delete","t":"folder","id":"f_0000000000000001"}"#);
    assert_eq!(guides(), format!("[{own}]"));
}
