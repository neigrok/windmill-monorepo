use product_gym::coach::{
    Call, CallOutcome, CallRead, Created, CreatedKind, Round, Tally, TurnReceipt, WeekInstant,
};
use product_gym::coach_calls::CallsRoom;
use product_gym::ids::{SetId, WorkoutId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// The calls of a turn and what its answer rests on, in the form Coach's message keeps them in.
pub struct CallRegister;

impl CallRegister {
    const MAX_CALLS_BYTES: usize = 32_768;
    const MAX_RECEIPT_BYTES: usize = 16_384;

    // None of what this build cannot read, as another device's app may have written it.
    pub fn calls(calls: &Json) -> Option<Vec<Call>> {
        calls.as_array()?.iter().map(CallRegister::call).collect()
    }

    // One refused by a code this build does not know is refused all the same.
    fn call(call: &Json) -> Option<Call> {
        let text = |member: &str| call.get(member).and_then(Json::as_str).map(str::to_owned);
        let outcome = text("outcome")?;
        let outcome = CallOutcome::all().into_iter().find(|known| known.name() == outcome);

        let read = call.get("read")?;
        let is_counted = call.get("readTruncated").and_then(Json::as_bool).unwrap_or(false);
        let read = match is_counted {
            true => CallRead::Counted(CallRegister::tally(read)?),
            false => CallRegister::served(read)?,
        };
        let round = match call.get("round") {
            Some(round) => Some(Round::new(round.as_str()?).ok()?),
            None => None,
        };

        Some(Call::new(
            text("callId")?,
            text("name")?,
            call.get("input").map(|input| Canonical::new(input).into_string()),
            outcome.unwrap_or(CallOutcome::Refused),
            CallRegister::created(call.get("created")?)?,
            read,
            round,
        ))
    }

    pub fn receipt(receipt: &Json) -> Option<TurnReceipt> {
        Some(TurnReceipt::new(
            CallRegister::tally(receipt.get("read")?)?,
            CallRegister::created(receipt.get("results")?)?,
            receipt.get("truncated").and_then(Json::as_bool).unwrap_or(false),
        ))
    }

    fn served(read: &Json) -> Option<CallRead> {
        let listed = |member: &str| read.get(member).and_then(Json::as_array);
        let workouts = listed("sessions")?.iter().map(|id| WorkoutId::new(id.as_str()?).ok());
        let sets = listed("sets")?.iter().map(|id| SetId::new(id.as_str()?).ok());
        let weeks = listed("weeks")?.iter();
        let weeks =
            weeks.map(|week| WeekInstant::new(week.as_number().and_then(Number::safe_count)?).ok());

        Some(CallRead::Served {
            workouts: workouts.collect::<Option<Vec<WorkoutId>>>()?,
            sets: sets.collect::<Option<Vec<SetId>>>()?,
            weeks: weeks.collect::<Option<Vec<WeekInstant>>>()?,
        })
    }

    fn tally(tally: &Json) -> Option<Tally> {
        let count = |member: &str| tally.get(member).and_then(Json::as_number)?.safe_integer();

        Tally::sent(count("sets")?, count("sessions")?, count("weeks")?).ok()
    }

    fn created(created: &Json) -> Option<Vec<Created>> {
        let created = created.as_array()?.iter().map(|record| {
            let kind = record.get("t")?.as_str()?;
            let kind = CreatedKind::all().into_iter().find(|known| known.name() == kind)?;
            Created::new(kind, record.get("id")?.as_str()?).ok()
        });

        created.collect()
    }

    pub fn written(calls: &[Call]) -> Json {
        Json::Array(calls.iter().map(CallRegister::written_call).collect())
    }

    fn written_call(call: &Call) -> Json {
        let written = ObjectBuilder::new()
            .str("callId", call.id())
            .str("name", call.name())
            .json("created", CallRegister::written_created(call.created()));
        let written = written.str("outcome", call.outcome().name());
        let written = match call.round() {
            Some(round) => written.str("round", round.as_str()),
            None => written,
        };
        let input = call.input().and_then(|input| Json::parse(input.as_bytes()).ok());
        let written = match input {
            Some(input) => written.json("input", input),
            None => written,
        };

        match call.read() {
            CallRead::Counted(tally) => {
                let counted = written.json("read", CallRegister::written_tally(*tally));
                counted.bool("readTruncated", true).object()
            }
            CallRead::Served {
                workouts,
                sets,
                weeks,
            } => {
                let workouts = workouts.iter().map(|id| Json::String(id.as_str().into()));
                let sets = sets.iter().map(|id| Json::String(id.as_str().into()));
                let weeks = weeks.iter().map(|week| Json::Number(Number::count(week.millis())));
                let read = ObjectBuilder::new()
                    .json("sessions", Json::Array(workouts.collect()))
                    .json("sets", Json::Array(sets.collect()))
                    .json("weeks", Json::Array(weeks.collect()));
                written.json("read", read.object()).object()
            }
        }
    }

    // Its length in place of one that is longer than a message keeps.
    pub fn written_receipt(receipt: &TurnReceipt) -> Result<Json, usize> {
        let written = ObjectBuilder::new()
            .json("read", CallRegister::written_tally(receipt.read()))
            .json("results", CallRegister::written_created(receipt.results()));
        let written = match receipt.is_truncated() {
            true => written.bool("truncated", true).object(),
            false => written.object(),
        };

        let bytes = Canonical::new(&written).as_str().len();
        match bytes > CallRegister::MAX_RECEIPT_BYTES {
            true => Err(bytes),
            false => Ok(written),
        }
    }

    fn written_tally(tally: Tally) -> Json {
        ObjectBuilder::new()
            .count("sets", u64::from(tally.sets()))
            .count("sessions", u64::from(tally.workouts()))
            .count("weeks", u64::from(tally.weeks()))
            .object()
    }

    fn written_created(created: &[Created]) -> Json {
        let created = created.iter().map(|record| {
            ObjectBuilder::new().str("t", record.kind().name()).str("id", record.id()).object()
        });

        Json::Array(created.collect())
    }
}

impl CallsRoom for CallRegister {
    fn holds(&self, calls: &[Call]) -> bool {
        let written = Canonical::new(&CallRegister::written(calls));

        written.as_str().len() <= CallRegister::MAX_CALLS_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_is_kept_to_its_last_byte_and_refused_one_byte_past_it() {
        // Each record told of takes 21 bytes beside its id, and the last of them 20. The rest of the receipt takes 55.
        let receipt = |last: usize| {
            let made = (0..196).map(|_| "a".repeat(62)).chain(["a".repeat(last)]);
            let made = made.map(|id| Created::new(CreatedKind::Note, &id).unwrap());
            let receipt = TurnReceipt::new(Tally::default(), made.collect(), false);
            CallRegister::written_receipt(&receipt)
                .map(|written| Canonical::new(&written).as_str().len())
        };

        assert_eq!(receipt(41), Ok(16_384));
        assert_eq!(receipt(42), Err(16_385));
    }

    #[test]
    fn a_call_is_read_back_as_it_was_written_and_one_nobody_knows_is_not() {
        let call = r#"[{"callId":"call-1","name":"save_note","outcome":"ok","created":[{"t":"note","id":"note-0001"}],"read":{"sessions":["workout-1"],"sets":["set-00001"],"weeks":[1000]},"round":"round00000000000000001","input":{"title":"Big task"}}]"#;
        let kept = Json::parse(call.as_bytes()).unwrap();
        let calls = CallRegister::calls(&kept).unwrap();
        assert_eq!(CallRegister::written(&calls), kept);

        let unknown = [
            ("note-0001", "an id"),
            (r#""t":"note""#, r#""t":"task""#),
            ("round00000000000000001", "round"),
            ("workout-1", ""),
            ("1000", "0"),
            (r#""name":"save_note","#, ""),
        ];
        for (known, unknown) in unknown {
            let call = call.replacen(known, unknown, 1);
            let call = Json::parse(call.as_bytes()).unwrap();
            assert_eq!(CallRegister::calls(&call), None, "{unknown}");
        }
    }
}
