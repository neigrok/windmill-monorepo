use std::collections::{BTreeMap, BTreeSet};

use domain::coach::{Held, MessageRegister};
use domain::intent::{Guard, Intent, Maker, Origin, ServerField, Write, Written};
use domain::proposal::{RoutineProposal, WorkoutProposal};
use sync_core::id::RecordKey;
use sync_core::json::Json;
use sync_core::row::Row;
use sync_server::errors::RuleError;
use sync_server::ports::product::{Change, IntentDelta, IntentView, Origin as SentFrom, Source};

use crate::coach_shapes::CoachShape;
use crate::declarations::{Declarations, GymLink, GymType};
use crate::errors::WireRefusals;
use crate::records::{GymRecord, StoredRecord};
use crate::stored_rows::StoredRows;
use crate::wire::WireValue;

// An intent as the rules judge it: the records it wrote, and what its own deltas and guards say that no row does.
pub struct IntentWrites<'i> {
    declarations: &'i Declarations,
    refusals: &'i WireRefusals,
    intent: &'i IntentView<'i>,
    joined: &'i [Change],
}

impl<'i> IntentWrites<'i> {
    pub fn new(
        declarations: &'i Declarations,
        refusals: &'i WireRefusals,
        intent: &'i IntentView<'i>,
        joined: &'i [Change],
    ) -> Self {
        Self {
            declarations,
            refusals,
            intent,
            joined,
        }
    }

    // The subject of each new proposal and the workout of each logged set; one that names none is refused as it is read.
    pub fn subjects(&self) -> Result<BTreeMap<GymType, BTreeSet<&'i str>>, RuleError> {
        let mut subjects: BTreeMap<GymType, BTreeSet<&str>> = BTreeMap::new();
        for change in self.joined {
            let after = change.after();
            if self.stored_row(change).is_some() || !after.record().is_alive() {
                continue;
            }

            let link = match self.declarations.gym_type(after.type_decl()) {
                GymType::RoutineProposal => GymLink::RoutineProposalRoutine,
                GymType::WorkoutProposal => GymLink::WorkoutProposalWorkout,
                GymType::Set => match self.maker(change) {
                    Maker::Delta => GymLink::SetWorkout,
                    Maker::Command | Maker::DeltaAndCommand => continue,
                },
                GymType::Routine
                | GymType::RoutineCreation
                | GymType::Movement
                | GymType::MovementOverride
                | GymType::Workout
                | GymType::Note
                | GymType::WeighIn
                | GymType::Preferences
                | GymType::Thread
                | GymType::Message => continue,
            };

            let record = StoredRecord::new(self.declarations, self.intent.scope(), after);
            if let Some(subject) = record.optional(link.field(), WireValue::text)? {
                subjects.entry(link.target()).or_default().insert(subject);
            }
        }
        Ok(subjects)
    }

    // `rows` hold the subjects as stored; a proposal's says by its stamps whether the intent guarded it.
    pub fn intent(&self, rows: &StoredRows) -> Result<Intent, RuleError> {
        let origin = match self.intent.origin() {
            SentFrom::Replica { .. } => Origin::Replica,
            SentFrom::Server { .. } => Origin::Server,
        };

        let mut writes = Vec::new();
        for change in self.joined {
            writes.extend(self.written(change, rows)?);
        }
        Ok(Intent::new(origin, self.server_fields(), writes))
    }

    // Of a creation's snapshot not even an empty write is anyone's but the server's.
    pub fn server_fields(&self) -> Vec<ServerField> {
        let mut written = Vec::new();
        for field in ServerField::all() {
            let deltas = self.intent.deltas().iter();
            let mut of_type = deltas.filter(|delta| delta.type_decl().name() == field.record());
            let is_written = of_type.any(|delta| {
                field == ServerField::RoutineCreation || self.writes(delta, field.register())
            });
            if is_written {
                written.push(field);
            }
        }
        written
    }

    pub fn written(
        &self,
        change: &Change,
        rows: &StoredRows,
    ) -> Result<Option<Written>, RuleError> {
        let after = change.after();
        let written = match self.declarations.gym_type(after.type_decl()) {
            GymType::Routine => self.write(change)?.map(|write| Written::Routine {
                write,
                is_renamed: self.is_rewritten(change, "name"),
            }),
            GymType::Movement => self.write(change)?.map(|write| Written::Movement {
                write,
                is_renamed: self.is_rewritten(change, "name"),
            }),
            GymType::MovementOverride => self.write(change)?.map(|write| Written::Override {
                write,
                is_renamed: self.is_rewritten(change, "name"),
            }),
            GymType::Workout => self.write(change)?.map(|write| Written::Workout {
                write,
                maker: self.maker(change),
                plan_guard: self.is_written(change, "plan").then(|| self.own_guard(change, "plan")),
            }),
            GymType::Set => self.write(change)?.map(|write| Written::Set {
                write,
                maker: self.maker(change),
                is_redated: self.is_written(change, "completedAt"),
            }),
            GymType::RoutineProposal => {
                self.write::<RoutineProposal>(change)?.map(|write| Written::RoutineProposal {
                    guard: match &write {
                        Write::Created(made) => {
                            let routine = made.routine().as_str();
                            self.subject_guard(
                                GymType::Routine,
                                routine,
                                &["entries", "name"],
                                rows,
                            )
                        }
                        Write::Changed { .. } | Write::Ended(_) => Guard::Missing,
                    },
                    write,
                })
            }
            GymType::WorkoutProposal => {
                self.write::<WorkoutProposal>(change)?.map(|write| Written::WorkoutProposal {
                    guard: match &write {
                        Write::Created(made) => {
                            let workout = made.workout().as_str();
                            self.subject_guard(GymType::Workout, workout, &["plan"], rows)
                        }
                        Write::Changed { .. } | Write::Ended(_) => Guard::Missing,
                    },
                    write,
                })
            }
            GymType::Thread => self.write(change)?.map(Written::Thread),
            GymType::Message => {
                let sent = self.sent_registers(change)?;
                self.write(change)?.map(|write| Written::Message { write, sent })
            }
            GymType::Note => self.write(change)?.map(|write| Written::Note {
                write,
                is_retitled: self.is_rewritten(change, "title"),
            }),
            GymType::WeighIn => self.write(change)?.map(Written::WeighIn),
            GymType::Preferences | GymType::RoutineCreation => None,
        };
        Ok(written)
    }

    // None where the record was dead and stays so.
    pub fn write<R: GymRecord>(&self, change: &Change) -> Result<Option<Write<R>>, RuleError> {
        let scope = self.intent.scope();
        let stored = match self.stored_row(change) {
            Some(row) => Some(R::decode(&StoredRecord::new(
                self.declarations,
                scope,
                row,
            ))?),
            None => None,
        };
        if !change.after().record().is_alive() {
            return Ok(stored.map(Write::Ended));
        }

        let record = StoredRecord::new(self.declarations, scope, change.after());
        let joined = R::decode(&record).map_err(|error| self.refusals.written(error))?;
        match stored {
            Some(stored) => Ok(Some(Write::Changed { stored, joined })),
            None => Ok(Some(Write::Created(joined))),
        }
    }

    // The row a record had while it stood; one that died and is back is a new record.
    pub fn stored_row(&self, change: &'i Change) -> Option<&'i Row> {
        change.before().filter(|row| row.record().is_alive())
    }

    pub fn maker(&self, change: &Change) -> Maker {
        let sources = change.created_by();
        if !sources.contains(&Source::Command) {
            return Maker::Delta;
        }
        if sources.len() > 1 {
            return Maker::DeltaAndCommand;
        }
        Maker::Command
    }

    // Whether a register came out of the join otherwise than it was stored, if only at a later stamp.
    pub fn is_rewritten(&self, change: &Change, register: &'static str) -> bool {
        let after = change.after();
        let field =
            self.declarations.field(self.declarations.gym_type(after.type_decl()), register);
        let before = change.before().and_then(|row| row.record().lattices().register(field));
        before != after.record().lattices().register(field)
    }

    // Whether the intent itself writes the register, not its command. What already stands is no write, so an intent sent again meets no rule about it.
    pub fn is_written(&self, change: &Change, register: &'static str) -> bool {
        self.own_deltas(change.after()).any(|delta| self.writes(delta, register))
            && self.is_rewritten(change, register)
    }

    pub fn writes(&self, delta: &IntentDelta, register: &'static str) -> bool {
        let gym_type = self.declarations.gym_type(delta.type_decl());
        delta.register_stamp(self.declarations.field(gym_type, register)).is_some()
    }

    pub fn own_deltas(&self, row: &Row) -> impl Iterator<Item = &'i IntentDelta> {
        let type_id = row.type_decl().id();
        let id = row.id().clone();
        self.intent
            .deltas()
            .iter()
            .filter(move |delta| delta.type_decl().id() == type_id && *delta.id() == id)
    }

    // What a message's own deltas say anew, by the shapes its calls and its receipt take.
    pub fn sent_registers(&self, change: &Change) -> Result<Vec<MessageRegister>, RuleError> {
        let is_sent = |delta: &IntentDelta, register| {
            delta.sends_anew(
                self.declarations.field(GymType::Message, register),
                change.before(),
            )
        };

        let mut sent = Vec::new();
        for delta in self.own_deltas(change.after()) {
            for (register, bare) in [
                ("replica", MessageRegister::Replica),
                ("state", MessageRegister::State),
                ("truncated", MessageRegister::Truncated),
                ("text", MessageRegister::Text),
            ] {
                if is_sent(delta, register) {
                    sent.push(bare);
                }
            }

            let calls = self.sent_value(delta, "calls").filter(|_| is_sent(delta, "calls"));
            if let Some(calls) = calls {
                let calls = Held::new(CoachShape::new("calls", calls).calls());
                sent.push(MessageRegister::Calls(calls));
            }
            let receipt = self.sent_value(delta, "receipt").filter(|_| is_sent(delta, "receipt"));
            if let Some(receipt) = receipt {
                let receipt = Held::new(CoachShape::new("receipt", receipt).receipt());
                sent.push(MessageRegister::Receipt(receipt));
            }
        }
        Ok(sent)
    }

    pub fn sent_value(&self, delta: &'i IntentDelta, register: &'static str) -> Option<&'i Json> {
        let gym_type = self.declarations.gym_type(delta.type_decl());
        let field = self.declarations.field(gym_type, register);
        match delta {
            IntentDelta::Replica { delta, .. } => {
                delta.lattices().register(field).map(|register| register.value())
            }
            IntentDelta::Server(delta) => {
                delta.registers().get(&field.id()).map(|register| register.value())
            }
        }
    }

    // A proposal is guarded over its subject as the intent leaves it, which it may itself have written: each register at the stamp it holds then, or unset where it is.
    pub fn subject_guard(
        &self,
        gym_type: GymType,
        id: &str,
        registers: &[&'static str],
        rows: &StoredRows,
    ) -> Guard {
        let key = self.declarations.key(gym_type, id);
        let mut written = self
            .joined
            .iter()
            .map(Change::after)
            .filter(|row| row.type_decl().id() == key.type_id() && row.id() == key.id());

        let held = written.next().or_else(|| rows.row(gym_type, id));
        for register in registers {
            let field = self.declarations.field(gym_type, register);
            let held = held.and_then(|row| row.record().lattices().register(field));
            let stamp = held.map(|register| register.stamp());

            let is_guarded = self.intent.guards().iter().any(|guard| {
                *guard.key() == key
                    && guard.field() == field.id()
                    && guard.stamp().copied() == stamp
            });
            if !is_guarded {
                return Guard::Missing;
            }
        }
        Guard::Held
    }

    // Whether the intent guards a register of the record it writes. Admission has seen by then that the guard holds.
    pub fn own_guard(&self, change: &Change, register: &'static str) -> Guard {
        let after = change.after();
        let key = RecordKey::new(after.type_decl().id(), after.id().clone());
        let field =
            self.declarations.field(self.declarations.gym_type(after.type_decl()), register);
        let is_guarded = self
            .intent
            .guards()
            .iter()
            .any(|guard| *guard.key() == key && guard.field() == field.id());

        match is_guarded {
            true => Guard::Held,
            false => Guard::Missing,
        }
    }
}
