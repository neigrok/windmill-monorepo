package works.windmill.coach

import java.time.LocalDate

// What only the network and an account can give Coach. An act that is none has no button.
class CoachCalls(
    val stands: CoachStands = CoachStands.Open,
    val isSignedIn: Boolean = false,

    // The account asks for a new sign-in. Until then nothing goes on for it, an answer that was on its way included.
    val isPaused: Boolean = false,

    // The answer that this phone waits for, in whichever conversation.
    val awaited: AwaitedAnswer? = null,

    // Why the last question was not taken, for as long as that is so.
    val refusal: CoachRefusal? = null,

    // Asks what is kept in a field, in a conversation or in one that it begins where none is named. It answers with the
    // conversation that the question stands in now, or none where it is still in its field.
    val onSend: (suspend (field: FieldKey, conversation: String?) -> String?)? = null,
    val onStop: (() -> Unit)? = null,
    val onSignIn: (() -> Unit)? = null,
    val onWindmillOne: (() -> Unit)? = null,
    val onUpdate: (() -> Unit)? = null,

    // Tells Windmill about an answer, and says why that did not come through, or nothing where it did.
    val onReport: (suspend (AnswerReport) -> ReportTrouble?)? = null,
)

// While the account changes a question waits in its field. A Windmill may have no Coach at all.
enum class CoachStands { Open, AccountChanges, Absent }

// Its conversation is none until the question stands there, and of one that an earlier process of the app asked for.
// Each time its words were written, `textWrites` is another.
class AwaitedAnswer(val conversation: String?, val isStopping: Boolean, val textWrites: Int = 0)

// Why a question was not taken, and the day on which that is over, where it is known.
data class CoachRefusal(val why: Why, val until: LocalDate? = null) {
    enum class Why {
        AllowanceUsed,
        AllowanceLacksRoom,
        CapacityUsed,
        Busy,
        SignIn,
        Update,
        Offline,

        // What Coach would read has not all come to this phone.
        StillArriving,

        // The phone has one line to Coach, and an answer in that product holds it.
        AnsweringInGym,
        AnsweringInRoadmap,
        DidNotAnswer,
    }
}

// An answer that a person reports, and what they add.
data class AnswerReport(val conversation: String, val answer: String, val words: String)

enum class ReportTrouble { NoConnection, NotTaken }
