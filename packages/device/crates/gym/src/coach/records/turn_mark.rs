use device_ai::ids::CallId;
use device_coach::product::RoundMark;
use device_kit::draft::Draft;
use product_gym::coach::HeldAnswer;
use product_gym::ids::MessageId;
use sync_core::json::{Json, ObjectBuilder};

// The phone's own rows of the one turn it runs: Coach's message, and beside it the round in flight. A round counts only while it names the same message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnMark {
    message: Option<MessageId>,
    round: Option<RoundMark>,
    has_stray_round: bool,
}

impl TurnMark {
    pub const TURN: &'static str = "runningTurn";
    pub const ROUND: &'static str = "runningRound";

    pub fn new(turn: Option<&Json>, round: Option<&Json>) -> TurnMark {
        let message = turn.and_then(Json::as_str).and_then(|id| MessageId::new(id).ok());
        let of_turn = message.as_ref().zip(round);
        let of_turn = of_turn.and_then(|(message, row)| TurnMark::round_in(message, row));

        TurnMark {
            message,
            has_stray_round: round.is_some() && of_turn.is_none(),
            round: of_turn,
        }
    }

    pub fn message(&self) -> Option<&MessageId> {
        self.message.as_ref()
    }

    pub fn round(&self) -> Option<&RoundMark> {
        self.round.as_ref()
    }

    // Whether the phone holds the row of a round that is of no turn it runs.
    pub fn has_stray_round(&self) -> bool {
        self.has_stray_round
    }

    pub fn names(&self, message: &MessageId) -> bool {
        self.message.as_ref() == Some(message)
    }

    pub fn round_row(message: &MessageId, round: &RoundMark) -> Json {
        let bytes = u64::try_from(round.bytes_before()).unwrap_or(u64::MAX);

        ObjectBuilder::new()
            .str("message", message.as_str())
            .str("callId", round.call().as_str())
            .count("bytesBefore", bytes)
            .object()
    }

    // The two rows go together.
    pub fn cleared(draft: Draft) -> Draft {
        draft.with_device_row(TurnMark::TURN, None).with_device_row(TurnMark::ROUND, None)
    }

    // The end of a turn lets go of its mark, and of no other turn's.
    pub fn released(&self, message: &MessageId, draft: Draft) -> Draft {
        match self.message.is_none() || self.names(message) {
            true => TurnMark::cleared(draft),
            false => draft,
        }
    }

    fn round_in(message: &MessageId, row: &Json) -> Option<RoundMark> {
        let named = row.get("message").and_then(Json::as_str)?;
        let call = CallId::new(row.get("callId").and_then(Json::as_str)?)?;
        let bytes = row.get("bytesBefore").and_then(Json::as_number)?.safe_count()?;
        let bytes = usize::try_from(bytes).ok()?;

        let counts = named == message.as_str() && bytes <= HeldAnswer::MAX_BYTES;
        counts.then(|| RoundMark::new(call, bytes))
    }
}
