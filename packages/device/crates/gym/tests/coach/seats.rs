use std::collections::BTreeMap;

use device_coach::asked::ChatDraft;
use device_gym::coach::records::bring_forward::BringForward;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::own_rows::GymRows;
use device_kit::own_rows::OwnRows;
use device_kit::picture_row::PictureFiles;
use sync_core::id::{AccountId, RecordId};
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::hooks::answered_push::{KeptRow, RenamedRecord};
use sync_replica::hooks::questions::{Hook, RowValues};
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

    phone.gym.store().change_account(sign_in).unwrap();
}

// What it counted of the gym, and whether the account left.
fn sign_out(phone: &Phone, choice: Option<SignOutChoice>) -> (usize, bool) {
    let sign_out = || AskedRequest::SignOut {
        choice: choice.clone(),
        cleanup: None,
    };
    let settled = phone.gym.store().change_account(sign_out).unwrap();

    let Some(DecidedAnswer::SignedOut(left)) = settled.decided().answer() else {
        panic!("nobody signed out");
    };
    (left.work().counted().names().len(), left.is_complete())
}

#[test]
fn a_question_typed_signed_out_waits_behind_the_one_the_account_left_each_with_its_picture() {
    let folder = Folder::new("seats");
    let phone = Phone::new(folder.path());
    sign_in(&phone, "John Doe");
    phone.ask("Big task?");
    assert_eq!(sign_out(&phone, None), (1, false));
    assert_eq!(sign_out(&phone, Some(SignOutChoice::Keep)), (1, true));

    // The one who types next sees none of it.
    assert_eq!(
        phone.held().draft.map(|draft| draft.text().to_owned()),
        None
    );
    assert_eq!(phone.held().pictures, [""; 0]);
    let picture = PictureFiles::new("image/png", vec![1, 2, 3], vec![4, 5, 6]);
    let typed = ChatDraft::new("Small task?".to_owned(), Some("small-picture".to_owned()));
    let keep = KeepChatDraft::new(Chat::New, typed, Some(picture));
    phone.act(3000, keep);

    sign_in(&phone, "John Doe");
    let both = r#"{"picture":"picture-of-the-big-task","text":"Big task?","waiting":[{"picture":"small-picture","text":"Small task?"}]}"#;
    assert_eq!(phone.row("chatDrafts:new").as_deref(), Some(both));
    let mut pictures = phone.held().pictures;
    pictures.sort();
    assert_eq!(pictures, ["picture-of-the-big-task", "small-picture"]);

    // The field is emptied and typed in again: what waits is neither shown there nor written over.
    let nothing = ChatDraft::new(String::new(), None);
    phone.act(4000, KeepChatDraft::new(Chat::New, nothing.clone(), None));
    assert_eq!(phone.held().pictures, ["small-picture"]);
    assert_eq!(
        phone.held().draft.map(|draft| draft.text().to_owned()),
        None
    );
    let next = ChatDraft::new("Next task?".to_owned(), None);
    phone.act(5000, KeepChatDraft::new(Chat::New, next, None));
    phone.act(6000, BringForward::new(Chat::New));
    assert_eq!(phone.held().draft.unwrap().text(), "Next task?");

    phone.act(7000, KeepChatDraft::new(Chat::New, nothing, None));
    phone.act(8000, BringForward::new(Chat::New));
    let brought = r#"{"picture":"small-picture","text":"Small task?"}"#;
    assert_eq!(phone.row("chatDrafts:new").as_deref(), Some(brought));
}

#[test]
fn a_third_draft_loses_none_of_three_and_what_waits_behind_an_emptied_field_is_still_unsent_work() {
    let folder = Folder::new("three_seats");
    let phone = Phone::new(folder.path());
    let files = PictureFiles::new("image/png", vec![1, 2, 3], vec![4, 5, 6]);
    let type_new = |at: u64, text: &str, picture: &str| {
        let typed = ChatDraft::new(text.to_owned(), Some(picture.to_owned()));
        phone.act(
            at,
            KeepChatDraft::new(Chat::New, typed, Some(files.clone())),
        );
    };
    let empty_the_field = |at: u64| {
        let nothing = ChatDraft::new(String::new(), None);
        phone.act(at, KeepChatDraft::new(Chat::New, nothing, None));
    };
    let pictures = || {
        let mut pictures = phone.held().pictures;
        pictures.sort();
        pictures
    };

    sign_in(&phone, "John Doe");
    type_new(2000, "Big task?", "big-picture");
    assert_eq!(sign_out(&phone, Some(SignOutChoice::Keep)), (1, true));
    type_new(3000, "Small task?", "small-picture");
    sign_in(&phone, "John Doe");
    assert_eq!(sign_out(&phone, Some(SignOutChoice::Keep)), (1, true));
    type_new(4000, "Last task?", "last-picture");
    sign_in(&phone, "John Doe");

    let three = r#"{"picture":"big-picture","text":"Big task?","waiting":[{"picture":"small-picture","text":"Small task?"},{"picture":"last-picture","text":"Last task?"}]}"#;
    assert_eq!(phone.row("chatDrafts:new").as_deref(), Some(three));
    assert_eq!(pictures(), ["big-picture", "last-picture", "small-picture"]);

    // Each comes once the one before it was emptied, and until it does a sign-out asks about it.
    empty_the_field(5000);
    assert_eq!(sign_out(&phone, None), (1, false));
    phone.act(5000, BringForward::new(Chat::New));
    assert_eq!(phone.held().draft.unwrap().text(), "Small task?");
    assert_eq!(pictures(), ["last-picture", "small-picture"]);

    empty_the_field(6000);
    assert_eq!(sign_out(&phone, None), (1, false));
    phone.act(6000, BringForward::new(Chat::New));
    assert_eq!(phone.held().draft.unwrap().text(), "Last task?");
    assert_eq!(pictures(), ["last-picture"]);

    empty_the_field(7000);
    assert_eq!(sign_out(&phone, None), (0, false));
}

#[test]
fn an_account_that_discards_its_unsent_question_takes_the_picture_with_it() {
    let folder = Folder::new("discarded_seat");
    let phone = Phone::new(folder.path());
    sign_in(&phone, "John Doe");
    phone.ask("Big task?");
    let discard = SignOutChoice::Discard(None);
    assert_eq!(sign_out(&phone, Some(discard)), (1, true));

    sign_in(&phone, "John Doe");
    assert_eq!(phone.row("chatDrafts:new"), None);
    assert_eq!(phone.held().pictures, [""; 0]);
}

#[test]
fn the_way_through_a_workout_follows_it_to_the_name_the_service_has_for_it() {
    let session = |id: &str| RecordName::new("session", RecordId::named(id));
    let rows = RowValues::new(BTreeMap::new());
    let joined = RenamedRecord::new(session("workout-one"), session("workout-two"), rows);
    let walk = parsed(r#"{"order":["back-squat"]}"#);
    let becomes = |row_key: &str| GymRows.renamed(&joined, row_key, &walk);

    assert_eq!(GymRows.kinds(Hook::RenamedRows), ["rack"]);
    let kept = |row_key: &str| KeptRow::new(Some(row_key), walk.clone());
    assert_eq!(becomes("rack:workout-one"), kept("rack:workout-two"));
    assert_eq!(becomes("rack:workout-six"), kept("rack:workout-six"));
    assert_eq!(becomes("rack:catalogue"), kept("rack:catalogue"));
}
