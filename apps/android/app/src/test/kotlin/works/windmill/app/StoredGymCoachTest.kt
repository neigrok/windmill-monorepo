package works.windmill.app

import java.time.Instant
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.coach.AskedPicture
import works.windmill.coach.ComesTo
import works.windmill.coach.ConversationRow
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.SentPicture
import works.windmill.coach.Standing
import works.windmill.core.GymAbility
import works.windmill.core.GymAnswerStanding
import works.windmill.core.GymChange
import works.windmill.core.GymChangeKind
import works.windmill.core.GymChangedValue
import works.windmill.core.GymComesTo
import works.windmill.core.GymConversationRow
import works.windmill.core.GymMade
import works.windmill.core.GymMessage
import works.windmill.core.GymNotApplied
import works.windmill.core.GymOutdatedBy
import works.windmill.core.GymProposal
import works.windmill.core.GymProposalName
import works.windmill.core.GymProposalStanding
import works.windmill.core.GymProposalTarget
import works.windmill.core.GymReadLine
import works.windmill.core.GymReadStep
import works.windmill.core.GymRefusal
import works.windmill.core.GymSentDecision
import works.windmill.core.GymSides
import works.windmill.core.GymStepDetail
import works.windmill.core.GymVerdict
import works.windmill.core.HeldGymConversation
import works.windmill.core.LaneName
import works.windmill.core.NoHandle
import works.windmill.core.PlanSet
import works.windmill.gym.coach.Ability
import works.windmill.gym.coach.Author
import works.windmill.gym.coach.CameTo
import works.windmill.gym.coach.Change
import works.windmill.gym.coach.ChangeKind
import works.windmill.gym.coach.ChangedValue
import works.windmill.gym.coach.DecisionRefusal
import works.windmill.gym.coach.GymPart
import works.windmill.gym.coach.GymStep
import works.windmill.gym.coach.Made
import works.windmill.gym.coach.NotApplied
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.coach.NoteRefusal
import works.windmill.gym.coach.OutdatedBy
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.ReadLine
import works.windmill.gym.coach.Sides
import works.windmill.gym.coach.StepDetail
import works.windmill.gym.coach.Verdict
import works.windmill.gym.routines.SetTarget

// Over the library and a store of its own, as in the app. Nothing here can begin a conversation, so what one is made of is
// given as the library would give it.
class StoredGymCoachTest {
    @get:Rule
    val phone = TemporaryFolder()

    private fun opened(): GymCoachStore = StoredGymCoach(phoneDevice(phone.root))

    private suspend fun GymCoachStore.field() = checkNotNull(question(FieldKey()))

    @Test
    fun `a question is there when the app is opened again, with its picture, until it is emptied`() = runBlocking {
        val id = "picture-of-the-big-task"
        val field = opened().field()
        assertEquals("", field.text)
        assertNull(field.picture)
        val chosen = AskedPicture.Chosen(id, "image/png", original = byteArrayOf(1, 2, 3), model = byteArrayOf(4))
        assertEquals(QuestionEnd.Kept, field.keep("Big", chosen))
        assertEquals(QuestionEnd.Kept, field.keep("Big task\uD83D", AskedPicture.Kept(id)))

        val coach = opened()
        val kept = coach.field()
        assertEquals("Big task\uFFFD", kept.text)
        assertEquals(id, kept.picture?.id)
        assertArrayEquals(byteArrayOf(1, 2, 3), kept.picture?.bytes)
        assertArrayEquals(byteArrayOf(1, 2, 3), (coach.sentPicture(id) as SentPicture.Here).bytes)

        assertEquals(QuestionEnd.Kept, kept.keep("", picture = null))
        assertEquals("", coach.field().text)
        assertEquals(SentPicture.Elsewhere, coach.sentPicture(id))
    }

    @Test
    fun `a note is written as one text, and is moved and deleted among the others`() = runBlocking {
        val coach = opened()
        suspend fun notes() = checkNotNull(coach.notes())
        suspend fun titles() = notes().all.map { it.title }
        suspend fun add(text: String): String {
            val id = checkNotNull(notes().newId())
            assertEquals(GymEnd.Done, notes().save(id, isNew = true, text))
            return id
        }

        val big = add("Big goal\nSmall steps")
        val small = add("Small goal")
        assertEquals(listOf("Big goal", "Small goal"), titles())
        assertEquals(GymEnd.Done, notes().move(small, below = null))
        assertEquals(listOf("Small goal", "Big goal"), titles())
        assertEquals(GymEnd.Done, notes().move(small, below = big))
        assertEquals(listOf("Big goal", "Small goal"), titles())

        val opened = notes()
        assertEquals(GymEnd.Done, opened.save(big, isNew = false, "Bigger goal\nSmall steps"))
        assertEquals(GymEnd.Refused(NoteRefusal.ChangedElsewhere), opened.save(big, isNew = false, "Other goal\nSmall steps"))
        assertEquals(GymEnd.Refused(NoteRefusal.Blank), notes().save(big, isNew = false, " \n"))
        val tooLong = "a".repeat(coach.length("").most + 1)
        assertEquals(GymEnd.Refused(NoteRefusal.TooLong), notes().save(big, isNew = false, tooLong))
        assertEquals(NoteLength(bytes = 501, most = 500, fits = false), coach.length(tooLong))

        assertEquals(GymEnd.Done, notes().delete(small))
        assertEquals(GymEnd.Refused(NoteRefusal.Gone), notes().save(small, isNew = false, "Last goal"))
        assertEquals(listOf("Bigger goal\nSmall steps"), checkNotNull(opened().notes()).all.map { it.text })
    }

    @Test
    fun `Coach speaks first until it is answered, and says nothing of a conversation or a proposal that is gone`() = runBlocking {
        val coach = opened()
        val setup = checkNotNull(coach.setup())
        assertEquals(true, setup.isOffered)
        setup.keepAnswered()
        assertEquals(false, opened().setup()?.isOffered)

        val conversations = checkNotNull(coach.conversations())
        assertEquals(listOf(0, emptyList<ConversationRow>(), null), conversations.run { listOf(count, window(0, 5), place("gone-talk")) })
        assertEquals(GymEnd.Done, conversations.delete("gone-talk"))
        val gone = checkNotNull(coach.conversation("gone-talk"))
        assertEquals(listOf(null, 0, emptyList<Message<GymPart>>(), null), gone.run { listOf(title, count, window(0, 5), place("gone-message")) })
        assertNull(gone.steps("gone-message"))

        val proposals = checkNotNull(coach.proposals())
        val whole = listOf(conversations.isWhole, gone.isWhole, proposals.isWhole, coach.notes()?.isWhole)
        assertEquals(listOf<Boolean?>(true, true, true, true), whole)
        assertEquals(listOf(0, emptyList<Proposal>()), proposals.run { listOf(count, window(0, 5)) })
        val name = ProposalId.OfWorkout("gone-proposal")
        assertNull(proposals.find(name))
        assertNull(proposals.waitingOn("gone-routine"))
        assertEquals(GymEnd.Refused(DecisionRefusal.Gone), proposals.decide(name, Verdict.Dismiss))
    }

    @Test
    fun `a window of a conversation is asked of the library by where it begins and how long it is`() = runBlocking {
        val held = object : HeldGymConversation(NoHandle) {
            override fun isWhole() = false

            override fun title() = "Big talk"

            override fun count() = 3u

            override fun place(message: String) = 2u

            override fun window(first: UInt, count: UInt): List<GymMessage> =
                listOf(GymMessage.Question("message $first of $count", "Big task?", listOf("big-picture"), atMs = 1000))

            override fun steps(answer: String) = listOf(GymReadStep(GymAbility.LIST_NOTES, GymStepDetail.Notes(2u)))
        }
        val conversation = StoredConversation(held, phoneDevice(phone.root).lane(LaneName.GYM))

        assertEquals(listOf(false, "Big talk", 3, 2), conversation.run { listOf(isWhole, title, count, place("big-message")) })
        val question = Message.Question("message 1 of 5", "Big task?", Instant.ofEpochSecond(1), listOf("big-picture"))
        assertEquals(listOf(question), conversation.window(1, 5))
        assertEquals(listOf(GymStep(Ability.ListNotes, StepDetail.Notes(2))), conversation.steps("big-message"))
    }

    @Test
    fun `an answer is shown with where it stands, what it read and what it made`() {
        fun answer(standing: GymAnswerStanding, read: GymReadLine? = null, made: List<GymMade> = emptyList()) =
            shownMessage(GymMessage.Answer("big-answer", "Big answer", 1000, standing, read, made, needsAccount = true)) as Message.Answer<GymPart>

        val whole = answer(GymAnswerStanding.Whole, GymReadLine.Workouts(3u, 2u), listOf(GymMade.GoneProposal))
        val expected = Message.Answer(
            "big-answer",
            "Big answer",
            Instant.ofEpochSecond(1),
            Standing.Whole,
            ReadLine.Workouts(3, 2),
            listOf(GymPart.GoneProposals(1)),
            needsAccount = true,
        )
        assertEquals(expected, whole)

        val standings = listOf(
            GymAnswerStanding.Working(GymAbility.SAVE_NOTE),
            GymAnswerStanding.Working(null),
            GymAnswerStanding.WorkingElsewhere,
            GymAnswerStanding.CutShort,
            GymAnswerStanding.Declined,
            GymAnswerStanding.Failed,
            GymAnswerStanding.Stopped,
            GymAnswerStanding.Interrupted,
        )
        assertEquals(
            listOf(
                Standing.Working(Ability.SaveNote),
                Standing.Working(null),
                Standing.WorkingElsewhere,
                Standing.CutShort,
                Standing.Declined,
                Standing.Failed,
                Standing.Stopped,
                Standing.Interrupted,
            ),
            standings.map { answer(it).standing },
        )
        assertEquals(Ability.entries, GymAbility.entries.map { (answer(GymAnswerStanding.Working(it)).standing as Standing.Working).latest })
    }

    @Test
    fun `what was read is dated by the first and the last workout that are still there`() {
        fun detail(first: Long?, last: Long?) =
            shownStep(GymReadStep(GymAbility.GET_SESSIONS, GymStepDetail.Workouts(3u, 2u, first, last)))

        val began = Instant.ofEpochSecond(1)..Instant.ofEpochSecond(2)
        assertEquals(GymStep(Ability.ReadWorkouts, StepDetail.Workouts(3, 2, began)), detail(1000, 2000))
        assertEquals(GymStep(Ability.ReadWorkouts, StepDetail.Workouts(3, 2, null)), detail(null, null))
    }

    @Test
    fun `a conversation's row says what it came to`() {
        val held = GymConversationRow("big-talk", "Big talk", lastSaidAtMs = null, GymComesTo.Routines(2u))

        assertEquals(ConversationRow("big-talk", "Big talk", null, ComesTo.Made(CameTo.Routines(2))), shownRow(held))
        val said = shownRow(held.copy(lastSaidAtMs = 1000, comesTo = GymComesTo.Proposal(proposal(emptyList()))))
        assertEquals(Instant.ofEpochSecond(1), said.lastSaidAt)
        assertEquals(ComesTo.Made(CameTo.OfProposal(shownProposal(proposal(emptyList())))), said.comesTo)
    }

    @Test
    fun `a proposal is shown with both sides of each change, also where a side leaves the target open`() {
        val values = listOf(
            GymChangedValue.Name(GymSides.CHANGED, "Big day", "Small day"),
            GymChangedValue.Place(GymSides.CHANGED, 0u, 2u),
            GymChangedValue.SetCount(GymSides.SAME, 3u, 3u),
            GymChangedValue.Reps(GymSides.CHANGED, 5u, null),
            GymChangedValue.LoadKg(GymSides.NEW, null, null),
            GymChangedValue.Target(GymSides.GONE, listOf(PlanSet(5u, 80.0)), null),
            GymChangedValue.Set(1u, GymSides.NEW, null, PlanSet(3u, null)),
            GymChangedValue.RestSeconds(GymSides.CHANGED, null, 90u),
        )

        val expected = Proposal(
            id = ProposalId.OfRoutine("big-proposal"),
            target = ProposalTarget.OfRoutine("big-routine", "Big day", isRemoval = false),
            standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged),
            notApplied = NotApplied.Outdated(OutdatedBy.RoutineChanged),
            isUnanswered = false,
            loggedSince = "back-squat",
            summary = "Fewer sets",
            author = Author.Agent("Big agent"),
            conversation = null,
            madeAt = Instant.ofEpochSecond(2),
            settledAt = Instant.ofEpochSecond(1),
            lastDoneAt = Instant.ofEpochSecond(3),
            countOfChanges = 8,
            changes = listOf(
                Change(
                    ChangeKind.Retargeted,
                    "back-squat",
                    listOf(
                        ChangedValue.Name(Sides.Changed("Big day", "Small day")),
                        ChangedValue.Place(Sides.Changed(0, 2)),
                        ChangedValue.CountOfSets(Sides.Same(3)),
                        ChangedValue.Reps(Sides.Changed(5, null)),
                        ChangedValue.Load(Sides.New(null)),
                        ChangedValue.Target(Sides.Gone(listOf(SetTarget(5, 80.0)))),
                        ChangedValue.OfSet(1, Sides.New(SetTarget(3, null))),
                        ChangedValue.Rest(Sides.Changed(null, 90)),
                    ),
                ),
            ),
            unchanged = 4,
        )
        assertEquals(expected, shownProposal(proposal(values)))

        val unanswered = shownProposal(proposal(emptyList()).copy(sent = GymSentDecision.Unanswered(GymVerdict.APPLY)))
        assertEquals(null to true, unanswered.notApplied to unanswered.isUnanswered)
    }

    @Test
    fun `a decision reaches the library as the person said it`() {
        val said = listOf(Verdict.Apply, Verdict.Dismiss)

        assertEquals(listOf(GymVerdict.APPLY, GymVerdict.DISMISS), said.map(::storedVerdict))
    }

    @Test
    fun `a decision that comes too late says what stands instead`() {
        assertEquals(DecisionRefusal.Settled(Verdict.Apply), decisionRefusal(GymRefusal.ProposalSettled(GymVerdict.APPLY)))
        val outdated = decisionRefusal(GymRefusal.ProposalOutdated(GymOutdatedBy.WORKOUT_MOVED))
        assertEquals(DecisionRefusal.Outdated(OutdatedBy.WorkoutMoved), outdated)
    }

    private fun proposal(values: List<GymChangedValue>) = GymProposal(
        name = GymProposalName.Routine("big-proposal"),
        target = GymProposalTarget.Routine("big-routine", "Big day", isRemoval = false),
        standing = GymProposalStanding.Outdated(GymOutdatedBy.ROUTINE_CHANGED),
        sent = GymSentDecision.NotApplied(GymNotApplied.Outdated(GymOutdatedBy.ROUTINE_CHANGED)),
        loggedSince = "back-squat",
        summary = "Fewer sets",
        isCoachS = false,
        agent = "Big agent",
        thread = null,
        madeAtMs = 2000,
        settledAtMs = 1000,
        lastDoneAtMs = 3000,
        changeCount = 8u,
        changes = listOf(GymChange(GymChangeKind.RETARGETED, "back-squat", values)),
        unchanged = 4u,
    )
}
