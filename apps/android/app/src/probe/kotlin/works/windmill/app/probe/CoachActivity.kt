package works.windmill.app.probe

import android.app.Application
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.WindmillApplication
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.coach.Ability
import works.windmill.gym.coach.AskedPicture
import works.windmill.gym.coach.Coach
import works.windmill.gym.coach.CoachRecords
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.coach.ComesTo
import works.windmill.gym.coach.Conversation
import works.windmill.gym.coach.ConversationRow
import works.windmill.gym.coach.Conversations
import works.windmill.gym.coach.Ended
import works.windmill.gym.coach.GymPart
import works.windmill.gym.coach.GymTalks
import works.windmill.gym.coach.Message
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ReadLine
import works.windmill.gym.coach.ReadStep
import works.windmill.gym.coach.SentPicture
import works.windmill.gym.coach.Standing
import works.windmill.gym.coach.TalkStore
import works.windmill.gym.coach.TalkWork
import works.windmill.gym.coach.Verdict
import works.windmill.gym.coach.field.QuestionField

// The gym with Coach in it, and there one conversation of two hundred messages, which its History opens. What the cable
// asks for while it is open: one more answer that arrives word by word, as `arrives`.
class CoachActivity : ComponentActivity() {
    private val held: Held by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            WindmillTheme(Palette.Gym) {
                GymRoom(menu = { IconButton(R.drawable.exercise, "Gym", {}) }, held.gym)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.getBooleanExtra("arrives", false)) held.answer()
    }

    class Held(application: Application) : AndroidViewModel(application), TalkStore {
        private val kept = (application as WindmillApplication).gym
        private val began = Instant.now().minus(Duration.ofDays(1))
        private val work = TalkWork(this, viewModelScope)
        private val coachWork = CoachWork(NothingElse, viewModelScope)
        private var talk by mutableStateOf(Long(earlier()))
        private var isAnswering = false

        val gym: Gym? get() = kept.gym?.let { Gym(it.program, it.work, coach = Coach(OneTalk(talk), work, coachWork)) }

        init {
            kept.look()
        }

        private fun earlier(): List<Message<GymPart>> = (0 until MESSAGES).map { at ->
            val said = began.plus(Duration.ofMinutes(at.toLong()))

            if (at % 2 == 0) {
                Message.Question("big question $at", "Big question $at", said, pictures = emptyList())
            } else {
                Message.Answer("big answer $at", WORDS, said, Standing.Whole, ReadLine.MovementHistory, parts = emptyList(), needsAccount = false)
            }
        }

        // About as fast as a model writes.
        fun answer() {
            if (isAnswering) return

            isAnswering = true
            viewModelScope.launch {
                val before = talk.messages
                val id = "late answer ${before.size}"
                val said = Instant.now()

                for (end in WORDS.indices.filter { WORDS[it] == ' ' }) {
                    val standing = Standing.Working(Ability.ListNotes)
                    talk = Long(before + Message.Answer(id, WORDS.take(end + 1), said, standing, read = null, parts = emptyList(), needsAccount = false))
                    delay(BETWEEN_WORDS)
                }
                talk = Long(before + Message.Answer(id, WORDS, said, Standing.Whole, ReadLine.MovementHistory, parts = emptyList(), needsAccount = false))
                isAnswering = false
            }
        }

        override suspend fun delete(conversation: String) = false

        override suspend fun question(conversation: String?) = object : QuestionField {
            override val text = ""
            override val picture = null

            override suspend fun keep(text: String, picture: AskedPicture?) = true
        }

        override val questionBytes = 8_000

        override suspend fun readAgain() = Unit
    }

    // Coach proposes nothing here, and there are no notes.
    private object NothingElse : CoachRecords {
        override suspend fun decide(proposal: ProposalId, verdict: Verdict) = Ended.NotWritten

        override suspend fun newNoteId() = null

        override suspend fun keep(note: NoteDraft) = Ended.NotWritten

        override suspend fun move(note: String, below: String?) = Ended.NotWritten

        override suspend fun deleteNote(note: String) = Ended.NotWritten

        override fun length(note: String) = NoteLength(note.length, most = 500, fits = true)

        override suspend fun offersSetup() = false

        override suspend fun keepSetupAnswered() = Unit
    }

    private class Long(val messages: List<Message<GymPart>>) : Conversation<GymPart> {
        override val isWhole = true
        override val title = "Long talk"
        override val count = messages.size

        override fun window(first: Int, size: Int) = messages.drop(first).take(size)

        override fun place(message: String) = messages.indexOfFirst { it.id == message }.takeIf { it >= 0 }

        override suspend fun steps(answer: String) = emptyList<ReadStep>()
    }

    private class OneTalk(private val talk: Long) : GymTalks {
        override val today: LocalDate = LocalDate.now()

        override suspend fun conversation(id: String) = talk

        override suspend fun conversations() = object : Conversations {
            override val isWhole = true
            override val count = 1
            override val hasUnsent = false

            override fun window(first: Int, size: Int) =
                listOf(ConversationRow("long", talk.title, talk.messages.last().at, ComesTo.Words)).drop(first).take(size)

            override fun place(conversation: String) = 0
        }

        override suspend fun proposals() = null

        override suspend fun notes() = null

        override suspend fun sentPicture(id: String) = SentPicture.Elsewhere
    }

    private companion object {
        const val MESSAGES = 200
        const val BETWEEN_WORDS = 50L

        val WORDS = """
            ## Big plan

            Your **small steps** add up. Start with what went well last time, and add a little where it was easy.

            - Big lifts first, while you are fresh
            - Small lifts after them
              - Rest as long as you need
            - Stop with two reps left

            | Day | Lift | Load |
            | --- | --- | ---: |
            | Mon | Back Squat | 100 |
            | Wed | Dumbbell Press | 30 |
            | Fri | Leg Curl | 40 |

            1. Warm up with an empty bar.
            2. Add load in *even* steps.
            3. Write down how it felt.

            > Slow weeks count too.

            See how the first week goes, and then we look at the second one together.
        """.trimIndent()
    }
}
