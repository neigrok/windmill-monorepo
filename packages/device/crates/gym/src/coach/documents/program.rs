use product_gym::commands::save_note::Saved;
use product_gym::movement::{Equipment, Movement};
use product_gym::note::Note;
use product_gym::plan::PlanEntry;
use product_gym::reads::program::ProgramDay;
use product_gym::routine::Routine;
use product_gym::values::Revision;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::documents::proposals::ProposalDocument;
use crate::records::{AliasList, Instant, Kilograms, PlanLines};

// The program, the movements and the notes as the model reads them.
pub struct ProgramDocument;

impl ProgramDocument {
    // A revision the account has not counted yet reads as the first.
    pub fn routine(routine: &Routine) -> ObjectBuilder {
        let revision = routine.revision().unwrap_or(Revision::FIRST);

        ObjectBuilder::new()
            .str("id", routine.id().as_str())
            .str("name", routine.name().as_str())
            .count("position", u64::from(routine.position()))
            .count("revision", u64::from(revision.count()))
            .json("entries", ProgramDocument::lines(routine.entries()))
    }

    pub fn day(day: &ProgramDay) -> Json {
        let mut told = ProgramDocument::routine(day.routine());
        if let Some(at) = day.last_trained_at() {
            told = told.json("lastTrainedAt", Instant::written(at));
        }
        if let Some(pending) = day.pending() {
            let head = ProposalDocument::routine_head(pending, Some(day.routine()));
            told = told.json("pendingProposal", head.object());
        }

        told.object()
    }

    pub fn movement(movement: &Movement) -> Json {
        let mut told = ObjectBuilder::new()
            .str("id", movement.id().as_str())
            .str("name", movement.name().as_str())
            .str("pattern", movement.pattern().name())
            .str("equipment", movement.equipment().name())
            .json("stepKg", Kilograms::written(movement.step().kg()))
            .bool("custom", movement.is_own());
        if movement.equipment() == Equipment::Dumbbell
            && let Some(count) = movement.dumbbells()
        {
            told = told.count("loadCount", u64::from(count.count()));
        }
        if !movement.aliases().names().is_empty() {
            told = told.json("aliases", AliasList::written(movement.aliases()));
        }

        told.object()
    }

    // A note's place is counted from none, the first being what Coach heeds first.
    pub fn note(note: &Note, position: usize) -> ObjectBuilder {
        ObjectBuilder::new()
            .count("position", position as u64)
            .str("title", note.title().as_str())
            .str("body", note.body())
    }

    pub fn saved(saved: &Saved) -> Json {
        let note = ProgramDocument::note(saved.note(), saved.position());
        let note = note.str("id", saved.note().id().as_str());

        ObjectBuilder::new().bool("saved", true).json("note", note.object()).object()
    }

    // The lines in their order, which the model counts from one.
    fn lines(lines: &[PlanEntry]) -> Json {
        let lines = (1..).zip(lines).map(|(position, line)| {
            let told = ObjectBuilder::new()
                .count("position", position)
                .str("exerciseId", line.movement().as_str());
            PlanLines::with_targets(told, line.targets()).object()
        });

        Json::Array(lines.collect())
    }
}
