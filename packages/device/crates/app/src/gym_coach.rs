use std::convert::Infallible;
use std::sync::atomic::Ordering;

use device_account::phone_file::PhoneFile;
use device_coach::asked::ChatDraft;
use device_gym::acts::GymAct;
use device_gym::coach::records::act::CoachAct;
use device_gym::coach::records::bring_forward::BringForward;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::delete_conversation::DeleteConversation;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::recover_turn::RecoverTurn;
use device_gym::coach::room::conversation::RoomConversation;
use device_gym::coach::room::conversation_list::ConversationList;
use device_gym::coach::room::typed::{ChatField, ChosenPicture};
use device_gym::errors::{Refused, Unreadable};
use device_gym::gym::Gym;
use device_gym::proposals::board::ProposalBoard;
use device_gym::proposals::decision::ProposalName;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::picture_row::PictureBytes;
use product_gym::ids::ThreadId;
use product_gym::proposal::Verdict;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::Performs;
use crate::report::CallName;
use crate::turn::{Answer, End, Turn};

// An act on Coach's own records, which no rule of the gym's refuses.
struct OnRecords<A>(A);

impl<A: CoachAct> Performs<OnRecords<A>> for Gym
where
    A::Made: Clone,
{
    type Made = A::Made;
    type Refused = Infallible;

    fn perform(
        &self,
        plan: WritePlan,
        act: OnRecords<A>,
    ) -> Result<Acted<Infallible, Unreadable, A::Made>, StoreError> {
        self.coach_act(plan, act.0)
    }
}

// The picture beside the words of a question that is typed.
pub enum TypedPicture {
    // The one that the field was opened with, or that was kept since, by its id.
    Kept(String),
    Chosen(ChosenPicture),
}

// Coach in the gym, but for a turn: nothing here sends a question.
impl Device {
    // One conversation, in which nothing is said where it is gone. None where it could not be read.
    pub fn gym_conversation(&self, thread: ThreadId) -> (Option<Held<RoomConversation>>, Turn) {
        let now = self.now();
        let (conversation, turn) = self.gym.read(CallName::new("gym.conversation"), |gym| {
            Ok(gym.conversation(&thread, now)?.into_parts().0.ok())
        });

        self.with_coach_begun(conversation, turn)
    }

    // Every conversation, the last one spoken in first.
    pub fn gym_conversations(&self) -> (Option<Held<ConversationList>>, Turn) {
        let now = self.now();
        let (list, turn) = self.gym.read(CallName::new("gym.conversations"), |gym| {
            Ok(gym.conversations(now)?.into_parts().0.ok())
        });

        self.with_coach_begun(list, turn)
    }

    // What Coach proposed in it stays.
    pub fn delete_gym_conversation(
        &self,
        list: &Held<ConversationList>,
        thread: ThreadId,
    ) -> Answer<Infallible> {
        self.gym.act(
            CallName::new("gym.delete_conversation"),
            self.gym_plan(list),
            || Ok(OnRecords(DeleteConversation::new(thread))),
        )
    }

    // What stands in the field of a chat, as it is opened. What waits for a field that is free comes to stand there first, and where that cannot be written it waits for the next opening.
    pub fn gym_question(&self, chat: Chat) -> (Option<Held<ChatField>>, Turn) {
        let read = || {
            self.gym.read(CallName::new("gym.question"), |gym| {
                Ok(gym.typed(chat.clone())?.into_parts().0.ok())
            })
        };
        let (field, turn) = read();
        let (field, turn) = self.with_coach_begun(field, turn);
        let Some(free) = field.as_ref().filter(|field| field.shown().is_due()) else {
            return (field, turn);
        };

        let brought = self.gym.act(
            CallName::new("gym.bring_forward"),
            self.gym_plan(free),
            || Ok(OnRecords(BringForward::new(chat.clone()))),
        );
        let (field, reread) = read();
        let reports = brought.turn().reports().iter().chain(reread.reports()).cloned();
        let turn = reports.fold(turn, Turn::with_report);
        (field, turn)
    }

    // What is typed and chosen by now, until it is sent. It goes to the person whose field it was opened as, and to nobody else.
    pub fn keep_gym_question(
        &self,
        field: &Held<ChatField>,
        text: String,
        picture: Option<TypedPicture>,
    ) -> Answer<Infallible> {
        self.gym.act(
            CallName::new("gym.keep_question"),
            self.gym_plan(field),
            || {
                let (picture, files) = match picture {
                    Some(TypedPicture::Kept(id)) => (Some(id), None),
                    Some(TypedPicture::Chosen(chosen)) => {
                        (Some(chosen.id().to_owned()), Some(chosen.into_files()))
                    }
                    None => (None, None),
                };

                let draft = ChatDraft::new(text, picture);
                Ok(OnRecords(KeepChatDraft::new(
                    field.shown().chat().clone(),
                    draft,
                    files,
                )))
            },
        )
    }

    // A picture of a message, as the person chose it. None within on every phone but the one that sent it.
    pub fn gym_sent_picture(&self, picture: &str) -> (Option<Option<PictureBytes>>, Turn) {
        self.gym.read(CallName::new("gym.sent_picture"), |gym| {
            Ok(gym.sent_picture(picture)?.into_parts().0.ok())
        })
    }

    // Whether Coach speaks first, in a gym that nobody has used yet. Where the phone cannot say that it was answered before, it does not.
    pub fn gym_setup(&self) -> (Option<Held<bool>>, Turn) {
        let (setup, turn) = self.gym.read(CallName::new("gym.setup"), |gym| {
            Ok(gym.setup()?.into_parts().0.ok())
        });
        let Some(setup) = setup else {
            return (None, turn);
        };

        let binding = setup.binding().cloned();
        let seat = binding.as_ref().map(|binding| binding.handle().as_str());
        let Some(seat) = seat.filter(|_| setup.shown().offers_setup(false)) else {
            return (Some(Held::new(binding, false)), turn);
        };

        let call = CallName::new("phone.coach_setup");
        let (is_answered, asked) =
            self.phone.ask(call, |phone| phone.is_coach_setup_answered(seat));
        let is_offered = setup.shown().offers_setup(is_answered.unwrap_or(true));
        (
            Some(Held::new(binding, is_offered)),
            turn.followed_by(asked),
        )
    }

    // The person answered Coach's first words, or sent them away.
    pub fn keep_gym_setup_answered(&self, setup: &Held<bool>) -> Turn {
        let Some(binding) = setup.binding() else {
            return Turn::default();
        };

        let call = CallName::new("phone.keep_coach_setup_answered");
        let seat = binding.handle().as_str();
        self.phone
            .ask(call, |phone: &PhoneFile| {
                phone.keep_coach_setup_answered(seat)
            })
            .1
    }

    // What Coach and the person's agents asked to change, each beside what it would change.
    pub fn gym_proposals(&self) -> (Option<Held<ProposalBoard>>, Turn) {
        let now = self.now();

        self.gym.read(CallName::new("gym.proposals"), |gym| {
            Ok(gym.proposals(now)?.into_parts().0.ok())
        })
    }

    pub fn decide_gym_proposal(
        &self,
        proposals: &Held<ProposalBoard>,
        proposal: ProposalName,
        verdict: Verdict,
    ) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.decide_proposal"),
            self.gym_plan(proposals),
            || Ok(GymAct::DecideProposal(proposal, verdict)),
        )
    }

    // The first reading of Coach's room in a process lets go of what an earlier one left of a round, which no reading shows. Nobody asked for it, so only what went wrong is told, and the next reading tries again.
    fn with_coach_begun<S>(&self, read: Option<Held<S>>, turn: Turn) -> (Option<Held<S>>, Turn) {
        let Some(held) = &read else {
            return (read, turn);
        };
        if self.has_gym_coach_begun.load(Ordering::Acquire) {
            return (read, turn);
        }

        let recovered = self.gym.act(
            CallName::new("gym.recover_turn"),
            self.gym_plan(held),
            || Ok(OnRecords(RecoverTurn)),
        );
        match recovered.end() {
            End::Done(_) => self.has_gym_coach_begun.store(true, Ordering::Release),
            End::Refused(never) => match *never {},
            End::NotWritten | End::NotKnown => {}
        }

        let reports = recovered.turn().reports().iter().cloned();
        let turn = reports.fold(turn, Turn::with_report);
        (read, turn)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_gym::coach::records::act::Decision;
    use device_gym::coach::room::conversation::{AnswerStanding, RoomMessage};
    use device_gym::coach::room::conversation_list::ComesTo;
    use device_gym::errors::ReadError;
    use device_kit::draft::{Draft, RecordWrite};
    use device_kit::store::DataPlace;
    use product_gym::errors::RecordRef;
    use product_gym::ids::{MovementId, RoutineProposalId};
    use product_gym::plan::{PlanEntry, Targets};
    use sync_core::id::RecordId;
    use sync_core::json::Json;
    use sync_replica::instance::presence::Presence;
    use sync_replica_sqlite::function::WritingDesk;

    use super::*;
    use crate::device::DeviceStart;
    use crate::gym::TypedRoutine;
    use crate::turn::Lane;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_coach_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();
            let device = Phone::open(&root);

            Phone { root, device }
        }

        fn open(root: &Path) -> Device {
            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            Device::new(&DataPlace::new(root, root), &start)
        }

        // The next process over the same files.
        fn restart(&mut self) {
            self.device = Phone::open(&self.root);
        }

        fn act<A: CoachAct>(&self, act: A) -> A::Made
        where
            A::Made: Clone,
        {
            let plan = self.device.gym_plan(&read(self.device.notes()));
            let answer =
                self.device.gym.act(CallName::new("gym.test"), plan, || Ok(OnRecords(act)));
            match answer.end() {
                End::Done(made) => made.clone(),
                End::Refused(never) => match *never {},
                End::NotWritten | End::NotKnown => panic!("{:?}", answer.turn()),
            }
        }

        // A question and an answer that is cut off, as another device of the account left them.
        fn conversation(&self, thread: &str) {
            let text = |text: &str| Json::String(text.into());
            let message = |id: &str, role: &str, at: u64, said: &str| {
                let id = RecordId::named(&format!("{thread}-{id}"));
                RecordWrite::create("message", id)
                    .with_value("threadId", text(thread))
                    .with_value("role", text(role))
                    .with_value("at", Json::parse(at.to_string().as_bytes()).unwrap())
                    .with_value("text", text(said))
            };
            let begun = RecordWrite::create("thread", RecordId::named(thread));
            let answer = message("answer", "coach", 2000, "Big answer");

            self.act(Planted(
                Draft::new()
                    .with(begun.with_value("title", text("Big talk")))
                    .with(message("question", "lifter", 1000, "Big task?"))
                    .with(answer.with_value("state", text("stopped"))),
            ));
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    // What nothing here writes yet: a turn's records, and the rows a turn leaves.
    #[derive(Clone)]
    struct Planted(Draft);

    impl CoachAct for Planted {
        type Made = ();

        fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
            Ok(Decision::new((), self.0))
        }
    }

    fn read<A>((answer, turn): (Option<A>, Turn)) -> A {
        assert_eq!(turn, Turn::default());
        answer.unwrap()
    }

    fn written<R>() -> Answer<R> {
        Answer::new(End::Done(()), Turn::written(Lane::Gym))
    }

    fn unchanged<R>() -> Answer<R> {
        Answer::new(End::Done(()), Turn::default())
    }

    fn thread(id: &str) -> ThreadId {
        ThreadId::new(id).unwrap()
    }

    // The words of a field, its picture's id and the bytes of that.
    fn typed(field: &Held<ChatField>) -> Option<(String, Option<String>, Option<Vec<u8>>)> {
        let typed = field.shown().typed()?;
        let picture = typed.draft().picture().map(str::to_owned);
        let bytes = typed.picture().map(|picture| picture.bytes().to_vec());

        Some((typed.draft().text().to_owned(), picture, bytes))
    }

    #[test]
    fn what_is_typed_is_there_for_the_next_process_with_its_picture_until_it_is_emptied() {
        let mut phone = Phone::new("typed");
        let id = "picture-of-the-big-task";
        let field = read(phone.device.gym_question(Chat::New));
        assert_eq!(typed(&field), None);

        let chosen = ChosenPicture::new(id, "image/png", vec![1, 2, 3], vec![4, 5]).unwrap();
        let picture = Some(TypedPicture::Chosen(chosen));
        let kept = phone.device.keep_gym_question(&field, "Big".to_owned(), picture);
        assert_eq!(kept, written());
        let picture = Some(TypedPicture::Kept(id.to_owned()));
        let kept = phone.device.keep_gym_question(&field, "Big task?".to_owned(), picture);
        assert_eq!(kept, written());

        phone.restart();
        let field = read(phone.device.gym_question(Chat::New));
        let expected = (
            "Big task?".to_owned(),
            Some(id.to_owned()),
            Some(vec![1, 2, 3]),
        );
        assert_eq!(typed(&field), Some(expected));
        let sent = read(phone.device.gym_sent_picture(id));
        assert_eq!(sent.unwrap().bytes(), [1, 2, 3]);
        let list = read(phone.device.gym_conversations());
        assert_eq!(list.shown().unsent().unwrap().text(), "Big task?");

        let emptied = phone.device.keep_gym_question(&field, String::new(), None);
        assert_eq!(emptied, written());
        assert_eq!(typed(&read(phone.device.gym_question(Chat::New))), None);
        assert!(read(phone.device.gym_sent_picture(id)).is_none());
    }

    #[test]
    fn what_waits_for_a_field_stands_in_it_the_next_time_it_is_opened_free() {
        let phone = Phone::new("waiting");
        let row = br#"{"text":"Big task?","waiting":[{"text":"Small task?"}]}"#;
        let row = Some(Json::parse(row).unwrap());
        phone.act(Planted(Draft::new().with_device_row("chatDrafts:new", row)));

        let words = |field: &Held<ChatField>| typed(field).map(|(text, _, _)| text);
        let field = read(phone.device.gym_question(Chat::New));
        assert_eq!(words(&field).as_deref(), Some("Big task?"));

        let keep = |text: &str| phone.device.keep_gym_question(&field, text.to_owned(), None);
        assert_eq!(keep(""), written());
        assert_eq!(keep("Next task?"), written());
        assert_eq!(keep(""), written());
        let list = read(phone.device.gym_conversations());
        assert_eq!(list.shown().unsent().unwrap().text(), "Small task?");

        let field = read(phone.device.gym_question(Chat::New));
        assert_eq!(words(&field).as_deref(), Some("Small task?"));
        assert!(!field.shown().is_due());
    }

    #[test]
    fn a_picture_that_could_not_be_sent_is_none() {
        let is_one = |id: &str, media_type: &str, original: &[u8], model: &[u8]| {
            ChosenPicture::new(id, media_type, original.to_vec(), model.to_vec()).is_some()
        };
        let id = "picture-of-the-big-task";

        assert!(is_one(id, "image/png", &[1], &[1]));
        assert!(!is_one("picture-too-short", "image/png", &[1], &[1]));
        assert!(!is_one(id, "", &[1], &[1]));
        assert!(!is_one(id, "image/png", &[], &[1]));
        assert!(!is_one(id, "image/png", &[1], &[]));
    }

    #[test]
    fn a_conversation_is_read_and_deleted_with_what_was_typed_in_it() {
        let phone = Phone::new("conversation");
        phone.conversation("big-talk");

        let talk = read(phone.device.gym_conversation(thread("big-talk")));
        let shown = talk.shown().window(1, 5).unwrap();
        let [RoomMessage::Answer(answer)] = shown.as_slice() else {
            panic!("the question was said first");
        };
        assert_eq!(answer.message().message().text(), "Big answer");
        assert_eq!(answer.standing(), AnswerStanding::Stopped);

        let field = read(phone.device.gym_question(Chat::In(thread("big-talk"))));
        let keep = |text: &str| phone.device.keep_gym_question(&field, text.to_owned(), None);
        assert_eq!(keep("Small task?"), written());

        let list = read(phone.device.gym_conversations());
        let rows = list.shown().window(0, 5).unwrap();
        let rows = rows.iter().map(|row| (row.thread().title(), row.comes_to().clone()));
        let rows: Vec<(&str, ComesTo)> = rows.collect();
        assert_eq!(rows, [("Big talk", ComesTo::Stopped)]);

        let delete = || phone.device.delete_gym_conversation(&list, thread("big-talk"));
        assert_eq!(delete(), written());
        assert_eq!(delete(), unchanged());
        assert_eq!(keep("Last task?"), unchanged());
        let gone = read(phone.device.gym_conversation(thread("big-talk")));
        assert_eq!((gone.shown().thread(), gone.shown().count()), (None, 0));
        let field = read(phone.device.gym_question(Chat::In(thread("big-talk"))));
        assert_eq!(typed(&field), None);
    }

    #[test]
    fn the_first_reading_of_a_process_lets_go_of_the_round_an_earlier_one_left() {
        let stray = || {
            let round =
                br#"{"message":"gone-message","callId":"AAAAAAAAAAAAAAAAAAAAAA","bytesBefore":0}"#;
            let round = Some(Json::parse(round).unwrap());
            Planted(Draft::new().with_device_row("runningRound", round))
        };
        // Asking lets go of it too, so it is asked once for each that was left.
        let is_left = |phone: &Phone| phone.act(RecoverTurn).mark().has_stray_round();
        let mut phone = Phone::new("recovered");

        phone.act(stray());
        assert!(is_left(&phone));

        let readings: [fn(&Device); 3] = [
            |device| drop(read(device.gym_conversations())),
            |device| drop(read(device.gym_conversation(thread("big-talk")))),
            |device| drop(read(device.gym_question(Chat::New))),
        ];
        for reading in readings {
            phone.restart();
            phone.act(stray());
            reading(&phone.device);
            assert!(!is_left(&phone));

            // What a turn of this process leaves is its own to clear.
            phone.act(stray());
            reading(&phone.device);
            assert!(is_left(&phone));
        }
    }

    #[test]
    fn an_earlier_turn_that_cannot_be_read_is_told_by_each_reading_and_hides_none() {
        let phone = Phone::new("unreadable");
        let nameless = RecordWrite::create("message", RecordId::named("broken-message"));
        let mark = Json::String("broken-message".into());
        phone.act(Planted(
            Draft::new().with(nameless).with_device_row("runningTurn", Some(mark)),
        ));

        for _ in 0..2 {
            let (field, turn) = phone.device.gym_question(Chat::New);
            let reports: Vec<CallName> =
                turn.reports().iter().map(|report| report.call()).collect();
            assert!(field.is_some());
            assert_eq!(reports, [CallName::new("gym.recover_turn")]);
        }
    }

    #[test]
    fn coach_speaks_first_until_it_was_answered_on_this_phone() {
        let mut phone = Phone::new("setup");
        let setup = read(phone.device.gym_setup());
        assert!(setup.shown());

        assert_eq!(
            phone.device.keep_gym_setup_answered(&setup),
            Turn::default()
        );
        assert!(!read(phone.device.gym_setup()).shown());
        phone.restart();
        assert!(!read(phone.device.gym_setup()).shown());

        let used = Phone::new("setup_used");
        used.conversation("big-talk");
        // Nothing is asked of the phone's own store about a gym that is used, so one that is broken is not told of.
        let place = DataPlace::new(&used.root, &used.root);
        fs::write(place.made_store("phone").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();
        assert!(!read(used.device.gym_setup()).shown());

        // A phone that cannot say whether it was answered is not asked again and again.
        let shut = Phone::new("setup_shut");
        let place = DataPlace::new(&shut.root, &shut.root);
        fs::write(place.made_store("phone").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();
        let (setup, turn) = shut.device.gym_setup();
        assert_eq!((*setup.unwrap().shown(), turn.reports().len()), (false, 1));
    }

    #[test]
    fn a_proposal_is_decided_once_and_the_other_word_after_it_is_refused() {
        let phone = Phone::new("proposal");
        let gym = read(phone.device.gym_picture());
        let routine = read(phone.device.mint_routine_id(&gym));
        let squats = PlanEntry::new(MovementId::new("back-squat").unwrap(), Targets::default());
        let big_day = TypedRoutine::new(routine.clone(), "Big day".to_owned(), vec![squats]);
        assert_eq!(phone.device.save_routine(&gym, big_day), written());

        let text = |text: &str| Json::String(text.into());
        let proposal = RecordWrite::create("proposal", RecordId::named("big-proposal"));
        phone.act(Planted(
            Draft::new().with(
                proposal
                    .with_value("routineId", text(routine.as_str()))
                    .with_value("intent", text("remove"))
                    .with_value("proposedName", text("Big day"))
                    .with_value("summary", text("Fewer days"))
                    .with_value("changes", Json::Array([].into()))
                    .with_value("door", text("ask")),
            ),
        ));

        let named = |id: &str| ProposalName::Routine(RoutineProposalId::new(id).unwrap());
        let board = read(phone.device.gym_proposals());
        assert_eq!(board.shown().all().len(), 1);
        let decide = |id: &str, verdict: Verdict| {
            phone.device.decide_gym_proposal(&board, named(id), verdict)
        };
        let refused = |refused: Refused| Answer::new(End::Refused(refused), Turn::default());

        let gone = RecordRef::RoutineProposal(RoutineProposalId::new("gone-proposal").unwrap());
        assert_eq!(
            decide("gone-proposal", Verdict::Apply),
            refused(Refused::Gone(gone))
        );
        assert_eq!(decide("big-proposal", Verdict::Apply), written());
        assert_eq!(decide("big-proposal", Verdict::Apply), unchanged());
        assert_eq!(
            decide("big-proposal", Verdict::Dismiss),
            refused(Refused::ProposalSettled(Verdict::Apply))
        );

        let gym = read(phone.device.gym_picture());
        assert_eq!(gym.shown().program().routines().all(), []);
    }

    #[test]
    fn a_gym_that_does_not_open_shows_nothing_of_coach_and_says_so_once() {
        let phone = Phone::new("shut");
        let place = DataPlace::new(&phone.root, &phone.root);
        fs::write(place.made_store("gym").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let (list, turn) = phone.device.gym_conversations();
        assert_eq!((list.is_none(), turn.reports().len()), (true, 1));
        let (setup, turn) = phone.device.gym_setup();
        assert_eq!((setup.is_none(), turn.reports().len()), (true, 1));
    }
}
