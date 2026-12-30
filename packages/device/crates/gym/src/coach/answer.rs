use device_kit::draft::Draft;
use product_gym::coach::{Created, CreatedKind};
use product_gym::reads::receipt::ReadReceipt;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::refusal::CoachRefusal;

// What a call answers: what the model reads, the rows of the log it was handed, and what the call writes beside its own record.
#[derive(Debug)]
pub struct CoachAnswer {
    told: Json,
    read: ReadReceipt,
    // None where the call reads or changes what there is, or where what it would make stands already.
    created: Option<Created>,
    write: Option<Draft>,
}

impl CoachAnswer {
    // What a turn can send the model of one call.
    pub const MOST_BYTES: usize = 16_384;

    pub fn new(told: Json) -> CoachAnswer {
        CoachAnswer {
            told,
            read: ReadReceipt::default(),
            created: None,
            write: None,
        }
    }

    pub fn with_read(self, read: ReadReceipt) -> CoachAnswer {
        CoachAnswer { read, ..self }
    }

    pub fn with_made(self, kind: CreatedKind, id: &str, draft: Draft) -> CoachAnswer {
        let Ok(created) = Created::new(kind, id) else {
            unreachable!("a record's id is no longer than the id of what a call made");
        };

        CoachAnswer {
            created: Some(created),
            ..self.with_change(draft)
        }
    }

    // A change to a record there is, of which the call's own record tells nothing.
    pub fn with_change(self, draft: Draft) -> CoachAnswer {
        CoachAnswer {
            write: Some(draft),
            ..self
        }
    }

    pub fn read(&self) -> &ReadReceipt {
        &self.read
    }

    pub fn created(&self) -> Option<&Created> {
        self.created.as_ref()
    }

    pub fn into_write(self) -> Option<Draft> {
        self.write
    }

    // The result as the model reads it, with how much of the log it was handed. One the turn cannot send is refused before anything is written.
    pub fn result(&self) -> Result<Canonical, CoachRefusal> {
        let told = match self.read == ReadReceipt::default() {
            true => self.told.clone(),
            false => {
                let tally = self.read.tally();
                let tally = ObjectBuilder::new()
                    .count("sets", u64::from(tally.sets()))
                    .count("sessions", u64::from(tally.workouts()))
                    .count("weeks", u64::from(tally.weeks()));
                let members = self.told.as_object().map(|told| told.members()).unwrap_or_default();
                let told = members.iter().fold(ObjectBuilder::new(), |told, (name, value)| {
                    told.json(name, value.clone())
                });
                told.json("read", tally.object()).object()
            }
        };

        let result = Canonical::new(&told);
        match result.as_str().len() > CoachAnswer::MOST_BYTES {
            true => Err(CoachRefusal::ResultTooLarge),
            false => Ok(result),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_sent_to_its_last_byte_and_refused_one_byte_past_it() {
        let told = |bytes: usize| CoachAnswer::new(Json::String("a".repeat(bytes - 2).into()));

        let whole = told(16_384).result().unwrap();
        assert_eq!(whole.as_str().len(), 16_384);
        assert_eq!(
            told(16_385).result().unwrap_err(),
            CoachRefusal::ResultTooLarge
        );
    }
}
