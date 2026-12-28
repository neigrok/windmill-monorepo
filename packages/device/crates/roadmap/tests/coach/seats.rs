use std::collections::BTreeMap;

use device_coach::asked::ChatDraft;
use device_kit::own_rows::OwnRows;
use device_roadmap::acts::keep_draft::KeepDraft;
use device_roadmap::coach::records::bring_forward::BringForward;
use device_roadmap::coach::records::keep_chat_draft::KeepChatDraft;
use device_roadmap::own_rows::RoadmapRows;
use device_roadmap::step::draft::{StepDraft, Typed};
use product_roadmap::ids::StepId;
use sync_core::id::{AccountId, RecordId};
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::hooks::answered_push::{KeptRow, RenamedRecord};
use sync_replica::hooks::questions::RowValues;
use sync_replica::model::references::RecordName;
use sync_replica::outcome::DecidedAnswer;
use sync_replica_sqlite::asked::AskedRequest;

use crate::phone::{Folder, Phone, parsed};

fn sign_in(phone: &Phone, account: &str) {
    let sign_in = || AskedRequest::SignIn {
        account: AccountId::new(account).unwrap(),
        holds_records: Default::default(),
        answers: Default::default(),
        asks: false,
    };

    phone.roadmaps.store().change_account(sign_in).unwrap();
}

fn type_name(phone: &Phone, at: u64, text: &str) {
    let step = StepId::new("first").unwrap();
    let name = Typed::new(text.to_owned(), "Big task".to_owned());
    let draft = StepDraft::default().with_name(Some(name));

    phone.act(at, KeepDraft::new(Phone::tree(), step, draft));
}

#[test]
fn words_nobody_saved_are_all_there_when_an_account_comes_back_and_those_an_apply_replaced_are_not()
{
    let folder = Folder::new("seats");
    let phone = Phone::new(folder.path());
    sign_in(&phone, "John Doe");
    phone.ask("Big task?");
    type_name(&phone, 3000, "Biggest task");
    let replaced = "replaced:proposal-one";
    phone.write_row(3000, replaced, r#"{"kinds":[],"steps":[]}"#);

    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    let settled = phone.roadmaps.store().change_account(sign_out).unwrap();
    let Some(DecidedAnswer::SignedOut(left)) = settled.decided().answer() else {
        panic!("nobody signed out");
    };
    let counted = left.work().counted().names().iter();
    let counted = counted.map(|name| name.rsplit_once(':').unwrap().0);
    assert_eq!(
        counted.collect::<Vec<&str>>(),
        [
            "device:roadmap:chatDrafts:t_000000000000000a",
            "device:roadmap:stepDrafts:t_000000000000000a",
        ]
    );

    let typed = ChatDraft::new("Small task?".to_owned(), None);
    phone.act(4000, KeepChatDraft::new(Phone::chat(), typed, None));
    type_name(&phone, 4000, "Smallest task");
    sign_in(&phone, "John Doe");
    let chats = r#"[{"picture":"picture-of-the-big-task","text":"Big task?","waiting":[{"text":"Small task?"}]}]"#;
    let steps = r#"{"first":{"name":{"over":"Big task","text":"Biggest task"},"waiting":[{"kind":"subtask","over":"","text":"Smallest task"}]}}"#;
    let row = |kind: &str| phone.row(&format!("{kind}:{}", Phone::TREE));
    assert_eq!(row("chatDrafts").as_deref(), Some(chats));
    assert_eq!(row("stepDrafts").as_deref(), Some(steps));
    assert_eq!(phone.row(replaced), None);

    let nothing = ChatDraft::new(String::new(), None);
    phone.act(5000, KeepChatDraft::new(Phone::chat(), nothing, None));
    let emptied = r#"[{"text":"","waiting":[{"text":"Small task?"}]}]"#;
    assert_eq!(row("chatDrafts").as_deref(), Some(emptied));
    phone.act(6000, BringForward::new(Phone::chat()));
    let brought = r#"[{"text":"Small task?"}]"#;
    assert_eq!(row("chatDrafts").as_deref(), Some(brought));
}

#[test]
fn what_the_phone_keeps_about_a_roadmap_follows_it_to_the_one_made_elsewhere() {
    let tree = |id: &str| RecordName::new("tree", RecordId::named(id));
    let rows = RowValues::new(BTreeMap::new());
    let (here, there) = ("t_000000000000000a", "t_000000000000000b");
    let joined = RenamedRecord::new(tree(here), tree(there), rows);
    let becomes = |kind: &str, row: &str| {
        RoadmapRows.renamed(&joined, &format!("{kind}:{here}"), &parsed(row))
    };
    let moved = |kind: &str, row: &str| KeptRow::new(Some(&format!("{kind}:{there}")), parsed(row));

    let chats = r#"[{"text":"Big task?"}]"#;
    let steps = r#"{"first":{"name":{"over":"","text":"Big task"}}}"#;
    let note = r#"{"edges":[],"names":[],"nodes":["first"],"revived":[]}"#;
    assert_eq!(becomes("chatDrafts", chats), moved("chatDrafts", chats));
    assert_eq!(becomes("stepDrafts", steps), moved("stepDrafts", steps));
    assert_eq!(becomes("landing", note), moved("landing", note));

    // This phone made the one that is no more, and what it has left to write of it goes to the other.
    assert_eq!(becomes("made", "{}"), KeptRow::new(None, parsed("{}")));
    let left = r#"{"made":true,"left":[{"changes":[],"retire":[],"scope":"steps"}]}"#;
    let there_left = r#"{"made":false,"left":[{"changes":[],"retire":[],"scope":"steps"}]}"#;
    assert_eq!(becomes("made", left), moved("made", there_left));

    let elsewhere = format!("chatDrafts:{there}");
    let stays = RoadmapRows.renamed(&joined, &elsewhere, &parsed(chats));
    assert_eq!(stays, KeptRow::new(Some(&elsewhere), parsed(chats)));

    let met = RoadmapRows.met(
        &format!("landing:{there}"),
        &parsed(note),
        &parsed(r#"{"edges":[],"names":[],"nodes":["first","next"],"revived":["last"]}"#),
    );
    let expected = r#"{"edges":[],"names":[],"nodes":["first","next"],"revived":["last"]}"#;
    assert_eq!(met, parsed(expected));
}
