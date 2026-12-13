use crate::branches::Branches;
use crate::changes::{Change, Changes};
use crate::coach::CoachMessage;
use crate::errors::{Refusal, RootWrite};
use crate::ids::{AccountId, StepId, TreeId};
use crate::intent::{
    MessageRegister, MetaRegister, Origin, OverlayRecord, RoadmapWrites, TreeRegister, Write,
    WrittenLife,
};
use crate::records::{Life, Meta, Tree};
use crate::roadmap::Roadmap;

pub fn refuse_deletion(
    branches: &Branches,
    origin: Origin,
    stored: Option<&Tree>,
    after: &Tree,
    written: &Write<Tree>,
) -> Result<(), Refusal> {
    let died = stored.is_some_and(Tree::present) && !after.present();
    if origin == Origin::Server || !died || written.life() != Some(WrittenLife::Dead) {
        return Ok(());
    }

    branches.refuse_subtree(stored.unwrap_or(after), RootWrite::Deletion)
}

pub fn refuse_folder(
    branches: &Branches,
    stored: Option<&Tree>,
    after: &Tree,
    written: &Write<Tree>,
) -> Result<(), Refusal> {
    let files = written.writes(TreeRegister::Folder) && written.record().folder().is_some();
    if !files {
        return Ok(());
    }

    branches.refuse_subtree(stored.unwrap_or(after), RootWrite::Folder)
}

pub fn refuse_visibility(
    branches: &Branches,
    tree: TreeId,
    written: &Write<Meta>,
) -> Result<(), Refusal> {
    if !written.writes(MetaRegister::Visibility) {
        return Ok(());
    }

    let Some(tree) = branches.tree(tree) else {
        return Ok(());
    };

    branches.refuse_subtree(tree, RootWrite::Visibility)
}

pub fn own_guide(
    tree: TreeId,
    stored: Option<&Meta>,
    after: &Meta,
    written: &Write<Meta>,
) -> Changes {
    let said_inherited = written.writes(MetaRegister::GuideInherited);
    if !after.guide_inherited() || said_inherited || !after.guide_written_since(stored) {
        return Changes::default();
    }

    Changes::new(vec![Change::GuideOwned { tree }])
}

pub fn revive(after: &Roadmap, written: &RoadmapWrites) -> Changes {
    let tree = after.tree();

    let revived_steps = written
        .steps()
        .writes()
        .into_iter()
        .filter(|write| write.life() == Some(WrittenLife::Alive))
        .filter(|write| after.step(write.record().id()).is_some_and(|step| !step.present()))
        .map(|write| Change::StepRevived {
            tree,
            step: write.record().id().clone(),
        });
    let revived_kinds = written
        .kinds()
        .writes()
        .into_iter()
        .filter(|write| write.life() == Some(WrittenLife::Alive))
        .filter(|write| after.kind(write.record().id()).is_some_and(|kind| !kind.present()))
        .map(|write| Change::KindRevived {
            tree,
            kind: write.record().id().clone(),
        });

    Changes::new(revived_steps.chain(revived_kinds).collect())
}

pub fn subtree_depth(holder: &Roadmap, step: &StepId) -> Result<usize, Refusal> {
    if let Some(pointer) = holder.pointer(step).filter(|pointer| pointer.present()) {
        return Err(Refusal::StepOpensATree {
            tree: holder.tree(),
            step: step.clone(),
            opens: pointer.opens(),
        });
    }

    let depth = holder.meta().map_or(0, Meta::depth) + 1;
    if depth > Branches::MAX_DEPTH {
        return Err(Refusal::DepthLimit {
            holder: holder.tree(),
            depth,
            limit: Branches::MAX_DEPTH,
        });
    }

    Ok(depth)
}

pub fn refuse_reader_write(
    tree: TreeId,
    owner: &AccountId,
    writer: &AccountId,
    written: OverlayRecord,
) -> Result<(), Refusal> {
    if writer == owner || !OverlayRecord::owners_only().contains(&written) {
        return Ok(());
    }

    Err(Refusal::Forbidden {
        tree,
        record: written,
        owner: owner.clone(),
        writer: writer.clone(),
    })
}

pub fn refuse_final_turn(
    stored: Option<&CoachMessage>,
    after: &CoachMessage,
    written: &[MessageRegister],
) -> Result<(), Refusal> {
    let Some(ended) = stored.filter(|message| message.present() && message.turn_ended()) else {
        return Ok(());
    };

    if !after.present() {
        return Ok(());
    }

    let final_registers = MessageRegister::final_once_the_turn_ended();
    let Some(&register) = written.iter().find(|register| final_registers.contains(register)) else {
        return Ok(());
    };

    Err(Refusal::TurnFinal {
        message: ended.id().clone(),
        state: ended.state(),
        register,
    })
}

#[cfg(test)]
mod tests {
    use crate::coach::MessageState;
    use crate::ids::{FracKey, KindId, MessageId, ThreadId};
    use crate::intent::{KindRegister, StepRegister};
    use crate::records::{Kind, Parent, Pointer, Step};
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    fn trees() -> Vec<Tree> {
        let id = |number: u64| TreeId::new(&format!("t_{number:016x}")).unwrap();
        let place =
            |holder: u64, step: &str| Some(Parent::new(id(holder), StepId::new(step).unwrap()));

        vec![
            Tree::new(id(1), None),
            Tree::new(id(2), place(1, "Big task")),
            Tree::new(id(3), place(2, "Small task")),
        ]
    }

    #[test]
    fn only_a_root_is_deleted_by_a_person_and_a_subtree_already_dead_is_admitted() {
        let trees = trees();
        let branches = Branches::new(trees.iter().collect());
        let root = &trees[0];
        let subtree = &trees[2];
        let dead = subtree.clone().with_present(false);
        let death =
            |tree: &Tree| Write::new(tree.clone().with_present(false), &[TreeRegister::Life]);
        let parent_only = Write::new(dead.clone(), &[TreeRegister::Parent]);

        let admitted = [
            refuse_deletion(
                &branches,
                Origin::Replica,
                Some(root),
                &root.clone().with_present(false),
                &death(root),
            ),
            refuse_deletion(
                &branches,
                Origin::Server,
                Some(subtree),
                &dead,
                &death(subtree),
            ),
            refuse_deletion(
                &branches,
                Origin::Replica,
                Some(&dead),
                &dead,
                &death(&dead),
            ),
            refuse_deletion(
                &branches,
                Origin::Replica,
                Some(subtree),
                &dead,
                &parent_only,
            ),
        ];
        let refused = refuse_deletion(
            &branches,
            Origin::Replica,
            Some(subtree),
            &dead,
            &death(subtree),
        );

        assert_eq!(admitted, [Ok(()), Ok(()), Ok(()), Ok(())]);
        assert_eq!(
            refused.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "not-a-root",
                r#"t_0000000000000003 hangs from the step "Small task" of t_0000000000000002 under the root t_0000000000000001, and only a root is deleted by a person"#.to_owned()
            ))
        );
    }

    #[test]
    fn only_a_root_has_a_visibility() {
        let trees = trees();
        let branches = Branches::new(trees.iter().collect());
        let root = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let written =
            |register: MetaRegister| Write::new(Meta::new("Original".to_owned()), &[register]);

        let admitted = [
            refuse_visibility(&branches, root, &written(MetaRegister::Visibility)),
            refuse_visibility(&branches, subtree, &written(MetaRegister::Title)),
        ];
        let refused = refuse_visibility(&branches, subtree, &written(MetaRegister::Visibility));

        assert_eq!(admitted, [Ok(()), Ok(())]);
        assert_eq!(
            refused.map_err(|refusal| refusal.to_string()),
            Err(r#"t_0000000000000002 hangs from the step "Big task" of t_0000000000000001 under the root t_0000000000000001, and only a root has a visibility"#.to_owned())
        );
    }

    #[test]
    fn the_owners_guide_replaces_an_inherited_one_unless_the_intent_says_it_is_inherited() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let inherited = Meta::new("Original".to_owned())
            .with_guide("The source's guide.".to_owned())
            .with_guide_inherited(true)
            .with_guide_set_at(Some(Stamp::new(1000, 0, "r_aaaaaaaaaaaa")));
        let rewritten = inherited
            .clone()
            .with_guide("My own guide.".to_owned())
            .with_guide_set_at(Some(Stamp::new(2000, 0, "r_aaaaaaaaaaaa")));
        let retitled = Meta::new("Renamed".to_owned())
            .with_guide("The source's guide.".to_owned())
            .with_guide_inherited(true)
            .with_guide_set_at(Some(Stamp::new(1000, 0, "r_aaaaaaaaaaaa")));

        let guide_written = Write::new(rewritten.clone(), &[MetaRegister::Guide]);
        let said_inherited_written = Write::new(
            rewritten.clone(),
            &[MetaRegister::Guide, MetaRegister::GuideInherited],
        );
        let title_written = Write::new(retitled.clone(), &[MetaRegister::Title]);

        let owned = own_guide(tree, Some(&inherited), &rewritten, &guide_written);
        let said_inherited = own_guide(tree, Some(&inherited), &rewritten, &said_inherited_written);
        let untouched = own_guide(tree, Some(&inherited), &retitled, &title_written);

        assert_eq!(owned.changes(), [Change::GuideOwned { tree }]);
        assert_eq!(said_inherited, Changes::default());
        assert_eq!(untouched, Changes::default());
    }

    #[test]
    fn a_write_of_a_life_alive_revives_a_step_or_kind_still_dead_and_a_death_or_a_field_revives_nothing()
     {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let build = KindId::new("build").unwrap();
        let roadmap = Roadmap::new(
            tree,
            None,
            vec![
                Step::new(step("Big task"), RecordStamp::Unstamped, FracKey::new("a0"))
                    .with_present(false),
                Step::new(
                    step("Small task"),
                    RecordStamp::Unstamped,
                    FracKey::new("a1"),
                ),
                Step::new(
                    step("Gone task"),
                    RecordStamp::Unstamped,
                    FracKey::new("a2"),
                )
                .with_present(false),
                Step::new(step("Old task"), RecordStamp::Unstamped, FracKey::new("a3"))
                    .with_present(false),
            ],
            vec![],
            vec![
                Kind::new(build.clone(), RecordStamp::Unstamped, FracKey::new("a0"))
                    .with_present(false),
            ],
            vec![],
            vec![],
        )
        .unwrap();
        let written_step = |id: &str, present: bool, registers: &[StepRegister]| {
            let step = Step::new(step(id), RecordStamp::Unstamped, FracKey::new("a0"))
                .with_present(present);
            Write::new(step, registers)
        };
        let mut written = RoadmapWrites::default();
        written.add_kind(Write::new(
            Kind::new(build.clone(), RecordStamp::Unstamped, FracKey::new("a0")),
            &[KindRegister::Life],
        ));
        written.add_step(written_step("Big task", true, &[StepRegister::Life]));
        written.add_step(written_step("Small task", true, &[StepRegister::Life]));
        written.add_step(written_step("Gone task", false, &[StepRegister::Life]));
        written.add_step(written_step("Old task", true, &[StepRegister::Label]));

        let changes = revive(&roadmap, &written);

        assert_eq!(
            changes.changes(),
            [
                Change::StepRevived {
                    tree,
                    step: step("Big task"),
                },
                Change::KindRevived { tree, kind: build },
            ]
        );
    }

    #[test]
    fn a_step_that_opens_a_tree_takes_no_subtree() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let step = StepId::new("Big task").unwrap();
        let holder = Roadmap::new(
            tree,
            Some(Meta::new("Original".to_owned())),
            vec![Step::new(
                step.clone(),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )],
            vec![],
            vec![],
            vec![],
            vec![Pointer::new(step.clone(), opened, RecordStamp::Unstamped)],
        )
        .unwrap();

        let planted = subtree_depth(&holder, &step);

        assert_eq!(
            planted.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "step-opens-a-tree",
                r#"the step "Big task" of t_0000000000000001 opens t_0000000000000002, so it takes no subtree"#.to_owned()
            ))
        );
    }

    #[test]
    fn a_subtree_sits_at_most_eight_deep() {
        let step = StepId::new("Big task").unwrap();
        let holder = |depth: usize| {
            let meta = Meta::new(String::new()).with_depth(depth);
            let steps = vec![Step::new(
                step.clone(),
                RecordStamp::Unstamped,
                FracKey::new("a0"),
            )];
            let tree = TreeId::new("t_0000000000000001").unwrap();
            Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap()
        };

        let deepest = subtree_depth(&holder(7), &step);
        let too_deep = subtree_depth(&holder(8), &step);

        assert_eq!(deepest, Ok(8));
        assert_eq!(
            too_deep.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "depth-limit",
                "a subtree under t_0000000000000001 would sit 9 deep, and none sits deeper than 8"
                    .to_owned()
            ))
        );
    }

    #[test]
    fn only_the_owner_writes_pointers_and_the_workspace_while_a_reader_marks() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let owner = AccountId::new("John Doe");
        let reader = AccountId::new("Jane Roe");
        let records = [
            OverlayRecord::Progress,
            OverlayRecord::Pointer,
            OverlayRecord::Subtask,
            OverlayRecord::StepLink,
            OverlayRecord::StepNote,
        ];

        let owners = records.map(|record| refuse_reader_write(tree, &owner, &owner, record));
        let readers = records.map(|record| {
            refuse_reader_write(tree, &owner, &reader, record)
                .map_err(|refusal| refusal.to_string())
        });

        assert_eq!(owners, [Ok(()), Ok(()), Ok(()), Ok(()), Ok(())]);
        assert_eq!(
            readers,
            [
                Ok(()),
                Err(r#"a pointer on t_0000000000000001 is written by its owner "John Doe" alone, and "Jane Roe" is a reader of it"#.to_owned()),
                Err(r#"a subtask on t_0000000000000001 is written by its owner "John Doe" alone, and "Jane Roe" is a reader of it"#.to_owned()),
                Err(r#"a step link on t_0000000000000001 is written by its owner "John Doe" alone, and "Jane Roe" is a reader of it"#.to_owned()),
                Err(r#"a step note on t_0000000000000001 is written by its owner "John Doe" alone, and "Jane Roe" is a reader of it"#.to_owned()),
            ]
        );
    }

    #[test]
    fn a_messages_state_text_calls_and_receipts_are_final_once_its_writer_ended_the_turn() {
        let thread = ThreadId::new("only-thread").unwrap();
        let id = MessageId::new("only-message").unwrap();
        let completed = CoachMessage::new(id.clone(), thread.clone(), MessageState::Completed);
        let running = CoachMessage::new(id, thread, MessageState::Running);
        let deleted = completed.clone().with_present(false);

        let rewritten = refuse_final_turn(Some(&completed), &completed, &[MessageRegister::Text]);
        let admitted = [
            refuse_final_turn(Some(&completed), &completed, &[MessageRegister::Truncated]),
            refuse_final_turn(Some(&running), &completed, &[MessageRegister::Text]),
            refuse_final_turn(Some(&completed), &deleted, &[MessageRegister::Receipts]),
            refuse_final_turn(None, &completed, &[MessageRegister::Text]),
        ];

        assert_eq!(
            rewritten.map_err(|refusal| (refusal.code(), refusal.to_string())),
            Err((
                "turn-final",
                r#"the message "only-message" ended its turn completed, so its text is final"#
                    .to_owned()
            ))
        );
        assert_eq!(admitted, [Ok(()), Ok(()), Ok(()), Ok(())]);
    }
}
