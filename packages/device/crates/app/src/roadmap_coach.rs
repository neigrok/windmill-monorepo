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
    use sync_core::id::RecordId;
    use sync_core::json::Json;
    use sync_replica::instance::presence::Presence;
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
        let list = phone.device.roadmaps().0.unwrap().into_parts().0;
        let id = match phone.device.mint_roadmap_id(&list).end() {
            End::Done(id) => *id,
            End::Refused(_) | End::NotWritten | End::NotKnown => panic!("an id is minted"),
        };
        let plan = ReadPlan::new("# Original roadmap\n\n- Big task\n");
        let made = phone.device.create_roadmap(&list, id, &plan, "", None);
        assert_eq!(made.end(), &End::Done(id));

        let propose = |proposal: &str| {
            let changes = br#"[{"op":"rename","nodeId":"gone","label":"Bigger task"}]"#;
            let proposed = RecordWrite::create("coachProposal", RecordId::named(proposal))
                .with_value("treeId", text(&id.text()))
                .with_value("threadId", text("big-talk"))
                .with_value("messageId", text("big-answer"))
                .with_value("base", Json::Array([].into()))
                .with_value("changes", Json::parse(changes).unwrap())
                .with_value("state", text("pending"));
            phone.made(Planted(Draft::new().with(proposed)));
        };
        let thread = RecordWrite::create("coachThread", RecordId::named("big-talk"));
        let thread = thread.with_value("title", text("Big talk"));
        phone.made(Planted(Draft::new().with(thread)));
        propose("earlier-proposal");
        propose("later-proposal");

        let named = |id: &str| ProposalId::new(id).unwrap();
        let open = |id: &str| {
            let (open, turn) = phone.device.open_proposal(&list, named(id));
            assert_eq!(turn.reports(), []);
            open.unwrap().unwrap()
        };
        let earlier = open("earlier-proposal");
        assert_eq!(earlier.shown().state(), ProposalState::Replaced);
        let later = open("later-proposal");
        assert_eq!(later.shown().state(), ProposalState::Stale);
        let applied = |open| phone.device.apply_proposal(open).into_parts().0;
        assert_eq!(applied(&earlier), End::Done(ProposalState::Replaced));
        assert_eq!(applied(&later), End::Done(ProposalState::Stale));

        propose("last-proposal");
        let rejected = phone.device.reject_proposal(&list, named("last-proposal"));
        assert_eq!(rejected, written(ProposalState::Rejected));
        assert!(phone.device.open_proposal(&list, named("gone-proposal")).0.unwrap().is_none());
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
