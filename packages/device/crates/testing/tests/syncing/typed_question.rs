use device_coach::asked::ChatDraft;
use device_gym::coach::records::act::CoachAct;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::open_turn::OpenTurn;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::picture_row::PictureFiles;
use device_kit::store::DataPlace;
use product_gym::ids::ThreadId;
use product_gym::time::EpochMillis;
use rusqlite::Connection;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::pages::Folder;

// What it made, or none where the phone did not take it.
fn acts<A: CoachAct>(gym: &Gym, plan: WritePlan, act: A) -> Option<A::Made>
where
    A::Made: Clone,
{
    match gym.coach_act(plan, act).ok()?.outcome() {
        Outcome::Done(made) => Some(made),
        Outcome::NotTaken(_) | Outcome::Unreadable(_) => None,
        Outcome::Refused(never) => match never {},
    }
}

fn plan(gym: &Gym) -> WritePlan {
    let whose = gym.notes().unwrap().into_parts().0.unwrap().binding().cloned();

    WritePlan::new(whose, ClockReading::new(5000, 1000, "first boot"))
}

fn types(chat: &Chat, words: &str, picture: Option<&str>) -> KeepChatDraft {
    let files = picture.map(|_| PictureFiles::new("image/jpeg", vec![1, 2, 3], vec![4, 5]));
    let draft = ChatDraft::new(words.to_owned(), picture.map(str::to_owned));

    KeepChatDraft::new(chat.clone(), draft, files)
}

// How many of the messages a letter reads: each that keeps it from being taken while it is torn. A gym that met a torn one answers no more, so each is met by a new one, which has drawn the conversation before.
fn messages_read(folder: &Folder, thread: &ThreadId, letter: &KeepChatDraft) -> (usize, usize) {
    let place = DataPlace::new(folder.path(), folder.path());
    let store = Connection::open(place.store("gym")).unwrap();
    let write = |place: &[u8], value: &[u8]| {
        let written = "UPDATE body SET value = ?2 WHERE place = ?1";
        assert_eq!(store.execute(written, (place, value)).unwrap(), 1);
    };

    let kept = "SELECT place, value FROM body WHERE instr(value, CAST(?1 AS BLOB)) > 0";
    let mut kept = store.prepare(kept).unwrap();
    let messages = kept.query_map([r#""t":"message""#], |row| Ok((row.get(0)?, row.get(1)?)));
    let messages: Vec<(Vec<u8>, Vec<u8>)> = messages.unwrap().map(Result::unwrap).collect();

    let read = messages.iter().filter(|(place_of, value)| {
        let gym = Gym::new(&place, Presence::new(true)).unwrap();
        let drawn = gym.conversation(thread, EpochMillis::new(5000));
        assert!(drawn.unwrap().into_parts().0.is_ok());
        let plan = plan(&gym);

        write(place_of, b"Dear diary");
        let is_taken = acts(&gym, plan, letter.clone()).is_some();
        write(place_of, value);
        !is_taken
    });
    (read.count(), messages.len())
}

#[test]
fn a_letter_typed_to_coach_reads_no_message_unless_a_picture_leaves_its_question() {
    let folder = Folder::new("typed_question");
    let place = DataPlace::new(folder.path(), folder.path());
    let gym = Gym::new(&place, Presence::new(true)).unwrap();
    let threads = ["First question", "Second question"].map(|words| {
        acts(&gym, plan(&gym), types(&Chat::New, words, None)).unwrap();
        let opened = acts(&gym, plan(&gym), OpenTurn::new(Chat::New)).unwrap().unwrap();
        opened.ids().thread().clone()
    });
    let chat = Chat::In(threads[0].clone());
    let read = |letter: KeepChatDraft| messages_read(&folder, &threads[0], &letter);

    let first_letter = read(types(&chat, "B", None));
    let next_letter = read(types(&chat, "Bi", None));
    let picture_chosen = read(types(&chat, "Bi", Some("big-picture")));
    let letter_beside_it = read(types(&chat, "Big", Some("big-picture")));
    assert_eq!(
        [first_letter, next_letter, picture_chosen, letter_beside_it],
        [(0, 2); 4]
    );

    let picture_taken_out = read(types(&chat, "Big", None));
    assert_eq!(picture_taken_out, (2, 2));
}
