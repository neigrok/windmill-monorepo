use device_coach::asked::{ChatDraft, ChatField};
use device_coach::picture::{PictureBytes, TypedPicture};
use device_kit::acts::Held;
use device_roadmap::coach::proposals::apply_proposal::ApplyProposal;
use device_roadmap::coach::proposals::held_proposal::ProposalRefusal;
use device_roadmap::coach::proposals::readings::{OpenProposal, ReadProposal};
use device_roadmap::coach::proposals::reject_proposal::RejectProposal;
use device_roadmap::coach::proposals::review_proposal::ReviewProposal;
use device_roadmap::coach::records::bring_forward::BringForward;
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::coach::records::delete_conversation::DeleteConversation;
use device_roadmap::coach::records::interrupt_stale_turn::ReadRunningAnswers;
use device_roadmap::coach::records::keep_chat_draft::KeepChatDraft;
use device_roadmap::coach::room::answer_reading::{ReadAnswerRows, ReadRow};
use device_roadmap::coach::room::conversation::{ReadConversation, RoomConversation};
use device_roadmap::coach::room::conversation_list::{ConversationList, ReadConversations};
use device_roadmap::coach::room::typed::{ReadSentPicture, ReadTyped};
use device_roadmap::errors::Refusal;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{MessageId, ProposalId, ThreadId, TreeId};

use crate::device::Device;
use crate::report::CallName;
use crate::turn::{Answer, End, Turn};

// Coach's room in the roadmaps, and what the person says to a proposal. What sends a question stands beside it.
impl Device {
    // One conversation, in which nothing is said where it is gone. None where it could not be read.
    pub fn roadmap_conversation(&self, thread: ThreadId) -> (Option<Held<RoomConversation>>, Turn) {
        self.roadmap.read(CallName::new("roadmap.conversation"), |roadmaps| {
            let read = roadmaps.store().read(ReadConversation::new(thread))?;
            Ok(read.into_parts().0.ok())
        })
    }

    // Every conversation, or those about one roadmap: first those about the roadmap that is open, and each part from the last one spoken in.
    pub fn roadmap_conversations(
        &self,
        current: Option<TreeId>,
        only: Option<TreeId>,
    ) -> (Option<Held<ConversationList>>, Turn) {
        self.roadmap.read(CallName::new("roadmap.conversations"), |roadmaps| {
            let read = ReadConversations::new(current).with_only(only);
            Ok(roadmaps.store().read(read)?.into_parts().0.ok())
        })
    }

    // It goes with what Coach proposed in it. One that is gone already is deleted.
    pub fn delete_roadmap_conversation(
        &self,
        list: &Held<ConversationList>,
        thread: ThreadId,
    ) -> Answer<Refusal> {
        let deleted = self.roadmap.act(
            CallName::new("roadmap.delete_conversation"),
            self.roadmap_plan(list),
            || Ok(DeleteConversation::new(thread)),
        );

        let (end, turn) = deleted.into_parts();
        let end = match end {
            End::Done(Ok(()) | Err(_)) => End::Done(()),
            End::Refused(refusal) => End::Refused(refusal),
            End::NotWritten => End::NotWritten,
            End::NotKnown => End::NotKnown,
        };
        Answer::new(end, turn)
    }

    // What stands in the field of a chat, as it is opened. What waits for a field that is free comes to stand there first, and where that cannot be written it waits for the next opening.
    pub fn roadmap_question(&self, chat: Chat) -> (Option<Held<ChatField<Chat>>>, Turn) {
        let read = || {
            self.roadmap.read(CallName::new("roadmap.question"), |roadmaps| {
                let read = roadmaps.store().read(ReadTyped::new(chat.clone()))?;
                Ok(read.into_parts().0.ok())
            })
        };
        let (field, turn) = read();
        let Some(free) = field.as_ref().filter(|field| field.shown().is_due()) else {
            return (field, turn);
        };

        let brought = self.roadmap.act(
            CallName::new("roadmap.bring_forward"),
            self.roadmap_plan(free),
            || Ok(BringForward::new(chat.clone())),
        );
        let (field, reread) = read();
        let reports = brought.turn().reports().iter().chain(reread.reports()).cloned();
        let turn = reports.fold(turn, Turn::with_report);
        (field, turn)
    }

    // What is typed and chosen by now, until it is sent. It goes to the person whose field it was opened as, and to nobody else.
    pub fn keep_roadmap_question(
        &self,
        field: &Held<ChatField<Chat>>,
        text: String,
        picture: Option<TypedPicture>,
    ) -> Answer<Refusal> {
        self.roadmap.act(
            CallName::new("roadmap.keep_question"),
            self.roadmap_plan(field),
            || {
                let (picture, files) = picture.map(TypedPicture::into_parts).unzip();

                let draft = ChatDraft::new(text, picture);
                Ok(KeepChatDraft::new(
                    field.shown().chat().clone(),
                    draft,
                    files.flatten(),
                ))
            },
        )
    }

    // Ends each answer that nobody has written to for half an hour by the server's clock, whichever phone was writing it. Nobody asked for it, so only what changed and what went wrong is told.
    pub(crate) fn end_abandoned_roadmap_turns(&self) -> Turn {
        let call = CallName::new("roadmap.end_abandoned");
        let (running, turn) = self.roadmap.read(call, |roadmaps| {
            let read = ReadRunningAnswers::new(self.clock.now());
            Ok(roadmaps.store().read(read)?.into_parts().0.ok())
        });
        let Some(running) = running else {
            return turn;
        };

        running.shown().iter().fold(turn, |turn, end| {
            let ended = self.roadmap.act(call, self.roadmap_plan(&running), || Ok(end.clone()));
            turn.followed_by(ended.into_parts().1)
        })
    }

    // A picture of a message, as the person chose it. None within on every phone but the one that sent it.
    pub fn roadmap_sent_picture(&self, picture: &str) -> (Option<Option<PictureBytes>>, Turn) {
        self.roadmap.read(CallName::new("roadmap.sent_picture"), |roadmaps| {
            let read = roadmaps.store().read(ReadSentPicture::new(picture))?;
            Ok(read.into_parts().0.ok())
        })
    }

    // What an answer read, a row for each thing. None within where the answer is gone.
    pub fn roadmap_answer_rows(&self, answer: MessageId) -> (Option<Option<Vec<ReadRow>>>, Turn) {
        self.roadmap.read(CallName::new("roadmap.answer_rows"), |roadmaps| {
            let read = roadmaps.store().read(ReadAnswerRows::new(answer))?;
            Ok(read.into_parts().0.ok())
        })
    }

    // A proposal beside its roadmap as that is now, or none within where it is gone. One that the roadmap does not take any more is out of date from then on.
    pub fn open_proposal<T>(
        &self,
        shown: &Held<T>,
        proposal: ProposalId,
    ) -> (Option<Option<Held<OpenProposal>>>, Turn) {
        let finished = self.finish_roadmaps();
        let reviewed = self.roadmap.act(
            CallName::new("roadmap.review_proposal"),
            self.roadmap_plan(shown),
            || Ok(ReviewProposal::new(proposal.clone())),
        );

        let (open, turn) = self.roadmap.read(CallName::new("roadmap.proposal"), |roadmaps| {
            let read = roadmaps.store().read(ReadProposal::new(proposal))?;
            Ok(read.into_parts().0.ok())
        });
        let turn = finished.followed_by(reviewed.into_parts().1).followed_by(turn);
        (open, turn)
    }

    // By the person's word over the review they read, and by nobody else's. What earlier acts left is written first, for a proposal is judged over all of its roadmap, and what this one leaves is written after it.
    pub fn apply_proposal(
        &self,
        open: &Held<OpenProposal>,
    ) -> Answer<ProposalRefusal, ProposalState> {
        let finished = self.finish_roadmaps();
        let applied = Device::settled(self.roadmap.act(
            CallName::new("roadmap.apply_proposal"),
            self.roadmap_plan(open),
            || Ok(ApplyProposal::new(open.shown().id().clone())),
        ));

        let (end, turn) = applied.into_parts();
        let turn = finished.followed_by(turn).followed_by(self.finish_roadmaps());
        Answer::new(end, turn)
    }

    pub fn reject_proposal<T>(
        &self,
        shown: &Held<T>,
        proposal: ProposalId,
    ) -> Answer<ProposalRefusal, ProposalState> {
        Device::settled(self.roadmap.act(
            CallName::new("roadmap.reject_proposal"),
            self.roadmap_plan(shown),
            || Ok(RejectProposal::new(proposal)),
        ))
    }

    // A decision is refused by the proposal. The rules of a roadmap are asked by none of them, so one that they refused all the same wrote nothing.
    fn settled<M>(
        answer: Answer<Refusal, Result<M, ProposalRefusal>>,
    ) -> Answer<ProposalRefusal, M> {
        let (end, turn) = answer.into_parts();
        let end = match end {
            End::Done(Ok(made)) => End::Done(made),
            End::Done(Err(refusal)) => End::Refused(refusal),
            End::Refused(_) | End::NotWritten => End::NotWritten,
            End::NotKnown => End::NotKnown,
        };

        Answer::new(end, turn)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_coach::picture::ChosenPicture;
    use device_kit::draft::{Draft, RecordWrite};
    use device_kit::store::DataPlace;
    use device_roadmap::acts::act::{Decision, RoadmapAct};
    use device_roadmap::drawn::RoadmapScope;
    use device_roadmap::errors::ActError;
    use device_roadmap::read_plan::ReadPlan;
    use device_roadmap::reading::ReadUnfinished;
    use device_roadmap::roadmaps::Roadmaps;
    use sync_core::id::AccountId;
    use sync_core::id::RecordId;
    use sync_core::json::Json;
    use sync_replica::instance::presence::Presence;
    use sync_replica_sqlite::asked::AskedRequest;
    use sync_replica_sqlite::function::WritingDesk;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::Lane;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_roadmap_coach_{test}_{}", process::id()));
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

        fn made<A: RoadmapAct>(&self, act: A) -> A::Made
        where
            A::Made: Clone,
        {
            let list = self.device.roadmaps().0.unwrap().into_parts().0;
            let plan = self.device.roadmap_plan(&list);
            let answer = self.device.roadmap.act(CallName::new("roadmap.test"), plan, || Ok(act));
            match answer.end() {
                End::Done(made) => made.clone(),
                End::Refused(_) | End::NotWritten | End::NotKnown => panic!("{:?}", answer.turn()),
            }
        }

        // With a conversation about it, in which nothing is said yet.
        fn plants_roadmap(&self) -> TreeId {
            let list = self.device.roadmaps().0.unwrap().into_parts().0;
            let id = match self.device.mint_roadmap_id(&list).end() {
                End::Done(id) => *id,
                End::Refused(_) | End::NotWritten | End::NotKnown => panic!("an id is minted"),
            };
            let plan = ReadPlan::new("# Original roadmap\n\n- Big task\n");
            let made = self.device.create_roadmap(&list, id, &plan, "", None);
            assert_eq!(made.end(), &End::Done(id));

            let thread = RecordWrite::create("coachThread", RecordId::named("big-talk"));
            let thread = thread.with_value("title", text("Big talk"));
            self.made(Planted(Draft::new().with(thread)));
            id
        }

        fn proposes(&self, tree: TreeId, proposal: &str, changes: &str) {
            let proposed = RecordWrite::create("coachProposal", RecordId::named(proposal))
                .with_value("treeId", text(&tree.text()))
                .with_value("threadId", text("big-talk"))
                .with_value("messageId", text("big-answer"))
                .with_value("base", Json::Array([].into()))
                .with_value("changes", Json::parse(changes.as_bytes()).unwrap())
                .with_value("state", text("pending"));
            self.made(Planted(Draft::new().with(proposed)));
        }

        // The roadmaps' store alone, to which nothing of the account's has come yet.
        fn signs_in(&self) {
            let place = DataPlace::new(&self.root, &self.root);
            let roadmaps = Roadmaps::new(&place, Presence::new(true)).unwrap();
            let sign_in = || AskedRequest::SignIn {
                account: AccountId::new("John Doe").unwrap(),
                holds_records: Default::default(),
                answers: Default::default(),
                asks: false,
            };

            roadmaps.store().change_account(sign_in).unwrap();
        }

        fn field(&self, chat: &Chat) -> Held<ChatField<Chat>> {
            read(self.device.roadmap_question(chat.clone()))
        }

        // The words of a field, its picture's id and the bytes of that.
        fn typed(&self, chat: &Chat) -> Option<(String, Option<String>, Option<Vec<u8>>)> {
            let field = self.field(chat);
            let typed = field.shown().typed()?;
            let picture = typed.draft().picture().map(str::to_owned);
            let bytes = typed.picture().map(|picture| picture.bytes().to_vec());

            Some((typed.draft().text().to_owned(), picture, bytes))
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    // Records and rows as another device of the account, or an earlier version, left them.
    #[derive(Clone)]
    struct Planted(Draft);

    impl RoadmapAct for Planted {
        type Made = ();

        fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
            Ok(Decision::new((), Some((RoadmapScope::Account, self.0))))
        }
    }

    fn read<A>((answer, turn): (Option<A>, Turn)) -> A {
        assert_eq!(turn, Turn::default());
        answer.unwrap()
    }

    fn text(text: &str) -> Json {
        Json::String(text.into())
    }

    fn written<R, M>(made: M) -> Answer<R, M> {
        Answer::new(End::Done(made), Turn::written(Lane::Roadmap))
    }

    #[test]
    fn what_is_typed_in_a_chat_is_there_for_the_next_process_and_what_waits_for_it_comes_after() {
        let mut phone = Phone::new("typed");
        let every = Chat::new(None, None);
        let about = Chat::new(TreeId::new("t_000000000000000a").ok(), None);
        let row = br#"[{"text":"Big task?","waiting":[{"text":"Small task?"}]}]"#;
        let row = Some(Json::parse(row).unwrap());
        phone.made(Planted(Draft::new().with_device_row("chatDrafts:all", row)));

        let id = "picture-of-the-big-task";
        let chosen = ChosenPicture::new(id, "image/png", vec![1, 2, 3], vec![4, 5]).unwrap();
        let picture = Some(TypedPicture::Chosen(chosen));
        let field = phone.field(&about);
        let kept = phone.device.keep_roadmap_question(&field, "Next task?".to_owned(), picture);
        assert_eq!(kept, written(()));

        phone.restart();
        let expected = (
            "Next task?".to_owned(),
            Some(id.to_owned()),
            Some(vec![1, 2, 3]),
        );
        assert_eq!(phone.typed(&about), Some(expected));
        let sent = read(phone.device.roadmap_sent_picture(id));
        assert_eq!(sent.unwrap().bytes(), [1, 2, 3]);
        let emptied = phone.device.keep_roadmap_question(&field, String::new(), None);
        assert_eq!(emptied, written(()));
        assert_eq!(phone.typed(&about), None);
        assert!(read(phone.device.roadmap_sent_picture(id)).is_none());

        let field = phone.field(&every);
        assert_eq!(field.shown().typed().unwrap().draft().text(), "Big task?");
        let emptied = phone.device.keep_roadmap_question(&field, String::new(), None);
        assert_eq!(emptied, written(()));
        let waited = Some(("Small task?".to_owned(), None, None));
        assert_eq!(phone.typed(&every), waited);
        assert!(!phone.field(&every).shown().is_due());
    }

    #[test]
    fn a_proposal_that_another_took_the_place_of_or_its_roadmap_does_not_take_is_applied_by_nobody()
    {
        let phone = Phone::new("too_old");
        let id = phone.plants_roadmap();
        let of_a_gone_step = r#"[{"op":"rename","nodeId":"gone","label":"Bigger task"}]"#;
        phone.proposes(id, "earlier-proposal", of_a_gone_step);
        phone.proposes(id, "later-proposal", of_a_gone_step);
        let list = phone.device.roadmaps().0.unwrap().into_parts().0;

        let named = |id: &str| ProposalId::new(id).unwrap();
        let open = |id: &str| {
            let (open, turn) = phone.device.open_proposal(&list, named(id));
            (open.unwrap().unwrap(), turn)
        };
        // Whoever opens one first writes down how it stands, for every page that shows it.
        let (earlier, turn) = open("earlier-proposal");
        assert_eq!(earlier.shown().state(), ProposalState::Replaced);
        assert_eq!(turn, Turn::written(Lane::Roadmap));
        assert_eq!(open("earlier-proposal").1.changed(), []);

        let (later, turn) = open("later-proposal");
        assert_eq!(later.shown().state(), ProposalState::Stale);
        assert_eq!(turn, Turn::written(Lane::Roadmap));

        let applied = |open| phone.device.apply_proposal(open).into_parts().0;
        assert_eq!(applied(&earlier), End::Done(ProposalState::Replaced));
        assert_eq!(applied(&later), End::Done(ProposalState::Stale));

        phone.proposes(id, "last-proposal", of_a_gone_step);
        let rejected = phone.device.reject_proposal(&list, named("last-proposal"));
        assert_eq!(rejected, written(ProposalState::Rejected));
        assert!(phone.device.open_proposal(&list, named("gone-proposal")).0.unwrap().is_none());
    }

    // The act writes the step, and leaves what was done of it to be written by itself.
    #[test]
    fn a_proposal_of_several_parts_is_written_whole_before_anything_is_read_again() {
        let changes = r#"[{"op":"add_step","nodeId":"small","label":"Small task"},{"op":"set_progress","nodeId":"small","status":"complete"}]"#;
        let proposal = ProposalId::new("big-proposal").unwrap();
        let left = |phone: &Phone| {
            read(
                phone.device.roadmap.ask(CallName::new("roadmap.test"), |roadmaps| {
                    let unfinished = roadmaps.store().read(ReadUnfinished)?.into_parts().0;
                    Ok(unfinished.unwrap().shown().notes().len())
                }),
            )
        };

        let by_the_act = Phone::new("applied_by_the_act");
        let id = by_the_act.plants_roadmap();
        by_the_act.proposes(id, "big-proposal", changes);
        let applied = by_the_act.made(ApplyProposal::new(proposal.clone()));
        assert_eq!(applied, Ok(ProposalState::Applied));
        assert_eq!(left(&by_the_act), 1);

        let phone = Phone::new("applied_whole");
        let id = phone.plants_roadmap();
        phone.proposes(id, "big-proposal", changes);
        let list = phone.device.roadmaps().0.unwrap().into_parts().0;
        let open = phone.device.open_proposal(&list, proposal).0.unwrap().unwrap();
        let applied = phone.device.apply_proposal(&open);
        assert_eq!(applied, written(ProposalState::Applied));
        assert_eq!(left(&phone), 0);
    }

    #[test]
    fn what_was_shown_before_a_sign_in_decides_and_writes_nothing_after_it() {
        let phone = Phone::new("other_person");
        let id = phone.plants_roadmap();
        let changes = r#"[{"op":"add_step","nodeId":"small","label":"Small task"}]"#;
        phone.proposes(id, "big-proposal", changes);
        let list = phone.device.roadmaps().0.unwrap().into_parts().0;
        let proposal = ProposalId::new("big-proposal").unwrap();
        let open = phone.device.open_proposal(&list, proposal.clone()).0.unwrap().unwrap();
        assert_eq!(open.shown().state(), ProposalState::Pending);
        let field = phone.field(&Chat::new(None, None));
        let conversations = read(phone.device.roadmap_conversations(None, None));

        phone.signs_in();
        let applied = phone.device.apply_proposal(&open).into_parts().0;
        assert_eq!(applied, End::NotWritten);
        let rejected = phone.device.reject_proposal(&list, proposal.clone()).into_parts().0;
        assert_eq!(rejected, End::NotWritten);
        let kept = phone.device.keep_roadmap_question(&field, "Big task?".to_owned(), None);
        assert_eq!(kept.into_parts().0, End::NotWritten);
        let thread = ThreadId::new("big-talk").unwrap();
        let deleted = phone.device.delete_roadmap_conversation(&conversations, thread);
        assert_eq!(deleted.into_parts().0, End::NotWritten);

        let shown = read(phone.device.roadmap_conversations(None, None));
        assert_eq!(
            (shown.shown().count(), shown.shown().is_whole()),
            (1, false)
        );
        let open = phone.device.open_proposal(&shown, proposal).0.unwrap().unwrap();
        assert_eq!(open.shown().state(), ProposalState::Pending);
        assert_eq!(phone.typed(&Chat::new(None, None)), None);
    }

    #[test]
    fn roadmaps_that_do_not_open_show_nothing_of_coach_and_say_so_once() {
        let phone = Phone::new("shut");
        let place = DataPlace::new(&phone.root, &phone.root);
        fs::write(place.made_store("roadmap").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let (list, turn) = phone.device.roadmap_conversations(None, None);
        assert_eq!((list.is_none(), turn.reports().len()), (true, 1));
        let (field, turn) = phone.device.roadmap_question(Chat::new(None, None));
        assert_eq!((field.is_none(), turn.reports().len()), (true, 1));
    }
}
