package works.windmill.app

import java.time.Instant
import works.windmill.coach.AnswerReport
import works.windmill.coach.AskedPicture
import works.windmill.coach.ComesTo
import works.windmill.coach.Conversation
import works.windmill.coach.ConversationRow
import works.windmill.coach.FieldKey
import works.windmill.coach.KeptPicture
import works.windmill.coach.Message
import works.windmill.coach.SentPicture
import works.windmill.coach.Standing
import works.windmill.core.BegunCoach
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.core.DoorCall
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
import works.windmill.core.HeldGymConversations
import works.windmill.core.HeldGymProposals
import works.windmill.core.HeldGymQuestion
import works.windmill.core.HeldGymSetup
import works.windmill.core.HeldNote
import works.windmill.core.HeldNotes
import works.windmill.core.LaneName
import works.windmill.core.QuestionPicture
import works.windmill.core.SentPicture as StoredPicture
import works.windmill.core.TypedNote
import works.windmill.core.maxQuestionBytes
import works.windmill.core.noteLength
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
import works.windmill.gym.coach.Note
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
import works.windmill.journal.wellFormed

// Coach's room in the phone's store. Its calls stand in the gym's one lane, and what is read stays in the library, which a
// window is taken from.
class StoredGymCoach(private val phone: PhoneDevice) : GymCoachStore {
    private val lane = phone.lane(LaneName.GYM)
    private val writes = GymWrites(phone, lane)

    override suspend fun conversation(id: String): Conversation<GymPart>? {
        val read = lane.ask { it.gymConversation(id) }
        phone.tell(read.turn)

        return read.conversation?.let { held -> lane.ask { StoredConversation(held, lane) } }
    }

    override suspend fun conversations(): ConversationsMoment? {
        val read = lane.ask { it.gymConversations() }
        phone.tell(read.turn)

        return read.conversations?.let { held -> lane.ask { ReadConversations(held) } }
    }

    override suspend fun report(report: AnswerReport): DoorCall? {
        val read = lane.ask { it.gymConversation(report.conversation) }
        phone.tell(read.turn)

        return read.conversation?.let { held -> lane.ask { held.report(report.answer, wellFormed(report.words)) } }
    }

    override suspend fun question(field: FieldKey): QuestionMoment? {
        val read = lane.ask { it.gymQuestion(field.of) }
        phone.tell(read.turn)

        return read.question?.let { held -> lane.ask { ReadQuestion(held) } }
    }

    override suspend fun sentPicture(id: String): SentPicture {
        val read = lane.ask { it.gymSentPicture(id) }
        phone.tell(read.turn)

        return when (val picture = read.picture) {
            is StoredPicture.Here -> SentPicture.Here(picture.bytes)
            StoredPicture.Elsewhere -> SentPicture.Elsewhere
            StoredPicture.NotRead -> SentPicture.Unread
        }
    }

    override suspend fun setup(): CoachSetup? {
        val read = lane.ask { it.gymSetup() }
        phone.tell(read.turn)

        return read.setup?.let { held -> lane.ask { ReadSetup(held) } }
    }

    override suspend fun proposals(): ProposalsMoment? {
        val read = lane.ask { it.gymProposals() }
        phone.tell(read.turn)

        return read.proposals?.let { held -> lane.ask { ReadProposals(held) } }
    }

    override suspend fun notes(): NotesMoment? {
        val read = lane.ask { it.notes() }
        phone.tell(read.turn)

        return read.notes?.let { held -> lane.ask { ReadNotes(held) } }
    }

    override fun length(note: String): NoteLength {
        val length = noteLength(wellFormed(note))

        return NoteLength(length.bytes.toInt(), length.most.toInt(), length.fits)
    }

    override val questionBytes by lazy { maxQuestionBytes().toInt() }

    // What an earlier process left running, asked for once for each person.
    fun takeUp(device: Device, account: String?): CoachTurn? = begun(device.takeUpGymCoach(account))

    private fun begun(begun: BegunCoach): CoachTurn? {
        phone.tell(begun.turn)

        return begun.coach
    }

    private inner class ReadConversations(private val held: HeldGymConversations) : ConversationsMoment {
        override val isWhole = held.isWhole()
        override val count = held.count().toInt()
        override val current = count

        override fun window(first: Int, size: Int) = held.window(first.toUInt(), size.toUInt())?.map(::shownRow)

        override fun place(conversation: String) = held.place(conversation)?.toInt()

        override suspend fun delete(conversation: String) =
            writes.write({ it.deleteGymConversation(held, conversation) }, ::neverRefused)
    }

    private inner class ReadQuestion(private val held: HeldGymQuestion) : QuestionMoment {
        override val text = held.text()
        override val picture = held.picture()?.let { KeptPicture(it.id, it.bytes) }

        override suspend fun keep(text: String, picture: AskedPicture?): QuestionEnd {
            val stored = when (picture) {
                is AskedPicture.Kept -> QuestionPicture.Kept(picture.id)
                is AskedPicture.Chosen -> QuestionPicture.Chosen(picture.id, picture.mediaType, picture.original, picture.model)
                null -> null
            }

            return when (writes.write({ it.keepGymQuestion(held, wellFormed(text), stored) }, ::neverRefused)) {
                GymEnd.Done -> QuestionEnd.Kept
                is GymEnd.Refused, GymEnd.NotWritten -> QuestionEnd.NotWritten
                GymEnd.NotKnown -> QuestionEnd.NotKnown
            }
        }

        // The field of a conversation asks in that one.
        override fun begin(device: Device, conversation: String?, account: String?): CoachTurn? = begun(device.askGymCoach(held, account))
    }

    private inner class ReadSetup(private val held: HeldGymSetup) : CoachSetup {
        override val isOffered = held.isOffered()

        override suspend fun keepAnswered() = phone.tell(lane.ask { it.keepGymSetupAnswered(held) })
    }

    private inner class ReadProposals(private val held: HeldGymProposals) : ProposalsMoment {
        override val isWhole = held.isWhole()
        override val count = held.count().toInt()

        override fun window(first: Int, size: Int) = held.window(first.toUInt(), size.toUInt()).map(::shownProposal)

        override fun find(proposal: ProposalId) = held.find(storedName(proposal))?.let(::shownProposal)

        override fun waitingOn(routine: String) = held.waitingOn(routine)?.let(::shownProposal)

        override suspend fun decide(proposal: ProposalId, verdict: Verdict) =
            writes.write({ it.decideGymProposal(held, storedName(proposal), storedVerdict(verdict)) }, ::decisionRefusal)
    }

    private inner class ReadNotes(private val held: HeldNotes) : NotesMoment {
        override val isWhole = held.isWhole()
        override val all = held.all().map(::shownNote)
        override val most = held.most().toInt()
        override val hasRoom = held.hasRoom()

        override suspend fun newId(): String? {
            val minted = lane.ask { it.mintNoteId(held) }
            phone.tell(minted.turn)

            return minted.id
        }

        override suspend fun save(id: String, isNew: Boolean, text: String) =
            writes.write({ it.saveNote(held, TypedNote(id, isNew, wellFormed(text))) }, ::noteRefusal)

        override suspend fun move(id: String, below: String?) =
            writes.write({ it.moveNote(held, id, below) }, ::noteRefusal)

        override suspend fun delete(id: String) = writes.write({ it.deleteNote(held, id) }, ::noteRefusal)
    }
}

internal class StoredConversation(private val held: HeldGymConversation, private val lane: PhoneDevice.Lane) : Conversation<GymPart> {
    override val isWhole = held.isWhole()
    override val title = held.title()
    override val count = held.count().toInt()

    override fun window(first: Int, size: Int) = held.window(first.toUInt(), size.toUInt())?.map(::shownMessage)

    override fun place(message: String) = held.place(message)?.toInt()

    override suspend fun steps(answer: String) = lane.ask { held.steps(answer)?.map(::shownStep) }
}

private fun neverRefused(refusal: GymRefusal): Nothing = error("no rule refuses this, and ${refusal::class.simpleName} did")

internal fun shownMessage(held: GymMessage): Message<GymPart> = when (held) {
    is GymMessage.Question -> Message.Question(held.id, held.text, Instant.ofEpochMilli(held.atMs), held.pictures)
    is GymMessage.Answer -> Message.Answer(
        held.id,
        held.text,
        Instant.ofEpochMilli(held.atMs),
        shownStanding(held.standing),
        held.read?.let(::shownLine),
        GymPart.all(held.made.map(::shownMade)),
        held.needsAccount,
    )
}

private fun shownStanding(held: GymAnswerStanding): Standing = when (held) {
    is GymAnswerStanding.Working -> Standing.Working(held.latest?.let(::shownAbility))
    GymAnswerStanding.WorkingElsewhere -> Standing.WorkingElsewhere
    GymAnswerStanding.Whole -> Standing.Whole
    GymAnswerStanding.CutShort -> Standing.CutShort
    GymAnswerStanding.Declined -> Standing.Declined
    GymAnswerStanding.Failed -> Standing.Failed
    GymAnswerStanding.Stopped -> Standing.Stopped
    GymAnswerStanding.Interrupted -> Standing.Interrupted
}

private fun shownAbility(held: GymAbility): Ability = when (held) {
    GymAbility.LIST_ROUTINES -> Ability.ListRoutines
    GymAbility.LIST_EXERCISES -> Ability.ListMovements
    GymAbility.LIST_SESSIONS -> Ability.ListWorkouts
    GymAbility.GET_SESSION -> Ability.ReadWorkout
    GymAbility.GET_SESSIONS -> Ability.ReadWorkouts
    GymAbility.LAST_TIME -> Ability.LastTime
    GymAbility.GET_LAST_TIMES -> Ability.LastTimes
    GymAbility.GET_STATS -> Ability.ReadRecords
    GymAbility.LIST_NOTES -> Ability.ListNotes
    GymAbility.LIST_BODYWEIGHT -> Ability.ListWeighIns
    GymAbility.CREATE_ROUTINE -> Ability.MakeRoutine
    GymAbility.CREATE_EXERCISE -> Ability.MakeMovement
    GymAbility.SAVE_NOTE -> Ability.SaveNote
    GymAbility.EDIT_NOTE -> Ability.EditNote
    GymAbility.DELETE_NOTE -> Ability.DeleteNote
    GymAbility.PROPOSE_ROUTINE_CHANGE -> Ability.ProposeRoutineChange
    GymAbility.PROPOSE_ROUTINE_REMOVAL -> Ability.ProposeRoutineRemoval
    GymAbility.PROPOSE_WORKOUT_CHANGE -> Ability.ProposeWorkoutChange
    GymAbility.SHARE_SESSION -> Ability.ShareWorkout
    GymAbility.REVOKE_SHARE -> Ability.EndWorkoutLink
}

private fun shownLine(held: GymReadLine): ReadLine = when (held) {
    is GymReadLine.Workouts -> ReadLine.Workouts(held.count.toInt(), held.weeks.toInt())
    GymReadLine.MovementHistory -> ReadLine.MovementHistory
    GymReadLine.Nothing -> ReadLine.Nothing
}

private fun shownMade(held: GymMade): Made = when (held) {
    is GymMade.Routine -> Made.OfRoutine(shownRoutine(held.routine))
    is GymMade.Movement -> Made.OfMovement(shownMovement(held.movement))
    is GymMade.Note -> Made.OfNote(shownNote(held.note))
    is GymMade.Proposal -> Made.OfProposal(shownProposal(held.proposal))
    GymMade.GoneProposal -> Made.GoneProposal
}

internal fun shownStep(held: GymReadStep) = GymStep(shownAbility(held.ability), shownDetail(held.detail))

private fun shownDetail(held: GymStepDetail): StepDetail = when (held) {
    is GymStepDetail.Workouts -> {
        val first = held.firstBeganMs?.let(Instant::ofEpochMilli)
        val last = held.lastBeganMs?.let(Instant::ofEpochMilli)
        StepDetail.Workouts(held.count.toInt(), held.weeks.toInt(), if (first != null && last != null) first..last else null)
    }
    is GymStepDetail.Notes -> StepDetail.Notes(held.count.toInt())
    is GymStepDetail.Routines -> StepDetail.Routines(held.names)
    is GymStepDetail.Made -> StepDetail.OfMade(held.made.map(::shownMade))
    GymStepDetail.Nothing -> StepDetail.Nothing
}

internal fun shownRow(held: GymConversationRow) =
    ConversationRow(held.thread, held.title, held.lastSaidAtMs?.let(Instant::ofEpochMilli), shownComesTo(held.comesTo))

private fun shownComesTo(held: GymComesTo): ComesTo = when (held) {
    GymComesTo.Answering -> ComesTo.Answering
    GymComesTo.Interrupted -> ComesTo.Interrupted
    GymComesTo.Stopped -> ComesTo.Stopped
    GymComesTo.Draft -> ComesTo.Draft
    is GymComesTo.Proposal -> ComesTo.Made(CameTo.OfProposal(shownProposal(held.proposal)))
    is GymComesTo.Routines -> ComesTo.Made(CameTo.Routines(held.count.toInt()))
    GymComesTo.Words -> ComesTo.Words
}

private fun shownNote(held: HeldNote) = Note(held.id, held.title, held.body, held.text)

internal fun shownProposal(held: GymProposal) = Proposal(
    id = when (val name = held.name) {
        is GymProposalName.Routine -> ProposalId.OfRoutine(name.id)
        is GymProposalName.Workout -> ProposalId.OfWorkout(name.id)
    },
    target = when (val target = held.target) {
        is GymProposalTarget.Routine -> ProposalTarget.OfRoutine(target.id, target.name, target.isRemoval)
        is GymProposalTarget.Workout -> ProposalTarget.OfWorkout(target.id)
    },
    standing = when (val standing = held.standing) {
        GymProposalStanding.Waiting -> ProposalStanding.Waiting
        is GymProposalStanding.Decided -> ProposalStanding.Decided(shownVerdict(standing.verdict))
        is GymProposalStanding.Outdated -> ProposalStanding.Outdated(shownOutdated(standing.why))
    },
    notApplied = held.sent?.let(::shownNotApplied),
    loggedSince = held.loggedSince,
    summary = held.summary,
    author = if (held.isCoachS) Author.Coach else Author.Agent(held.agent),
    conversation = held.thread,
    madeAt = held.madeAtMs?.let(Instant::ofEpochMilli),
    settledAt = held.settledAtMs?.let(Instant::ofEpochMilli),
    lastDoneAt = held.lastDoneAtMs?.let(Instant::ofEpochMilli),
    countOfChanges = held.changeCount?.toInt(),
    changes = held.changes.map(::shownChange),
    unchanged = held.unchanged.toInt(),
)

private fun storedName(proposal: ProposalId): GymProposalName = when (proposal) {
    is ProposalId.OfRoutine -> GymProposalName.Routine(proposal.id)
    is ProposalId.OfWorkout -> GymProposalName.Workout(proposal.id)
}

internal fun storedVerdict(verdict: Verdict): GymVerdict = when (verdict) {
    Verdict.Apply -> GymVerdict.APPLY
    Verdict.Dismiss -> GymVerdict.DISMISS
}

private fun shownVerdict(held: GymVerdict): Verdict = when (held) {
    GymVerdict.APPLY -> Verdict.Apply
    GymVerdict.DISMISS -> Verdict.Dismiss
}

// A decision that the account has not answered is done here already, so nothing is said of it.
private fun shownNotApplied(held: GymSentDecision): NotApplied? = when (held) {
    is GymSentDecision.Unanswered -> null
    is GymSentDecision.NotApplied -> when (val why = held.why) {
        is GymNotApplied.Outdated -> NotApplied.Outdated(shownOutdated(why.by))
        GymNotApplied.Settled -> NotApplied.Settled
        GymNotApplied.RoutineGone -> NotApplied.RoutineGone
        GymNotApplied.Other -> NotApplied.Other
    }
}

private fun shownOutdated(held: GymOutdatedBy): OutdatedBy = when (held) {
    GymOutdatedBy.REPLACED -> OutdatedBy.Replaced
    GymOutdatedBy.ROUTINE_CHANGED -> OutdatedBy.RoutineChanged
    GymOutdatedBy.SUPERSEDED -> OutdatedBy.Superseded
    GymOutdatedBy.WORKOUT_FINISHED -> OutdatedBy.WorkoutFinished
    GymOutdatedBy.WORKOUT_CHANGED -> OutdatedBy.WorkoutChanged
    GymOutdatedBy.WORKOUT_MOVED -> OutdatedBy.WorkoutMoved
}

private fun shownChange(held: GymChange) = Change(
    kind = when (held.kind) {
        GymChangeKind.RENAMED -> ChangeKind.Renamed
        GymChangeKind.MOVED -> ChangeKind.Moved
        GymChangeKind.RETARGETED -> ChangeKind.Retargeted
        GymChangeKind.REMOVED -> ChangeKind.Removed
        GymChangeKind.ADDED -> ChangeKind.Added
    },
    movement = held.movement,
    values = held.values.map(::shownValue),
)

private fun shownValue(held: GymChangedValue): ChangedValue = when (held) {
    is GymChangedValue.Name -> ChangedValue.Name(there(held.sides, held.before, held.after))
    is GymChangedValue.Place -> ChangedValue.Place(there(held.sides, held.before?.toInt(), held.after?.toInt()))
    is GymChangedValue.SetCount -> ChangedValue.CountOfSets(there(held.sides, held.before?.toInt(), held.after?.toInt()))
    is GymChangedValue.Reps -> ChangedValue.Reps(sides(held.sides, held.before?.toInt(), held.after?.toInt()))
    is GymChangedValue.LoadKg -> ChangedValue.Load(sides(held.sides, held.before, held.after))
    is GymChangedValue.Target ->
        ChangedValue.Target(there(held.sides, held.before?.map(::shownTarget), held.after?.map(::shownTarget)))
    is GymChangedValue.Set ->
        ChangedValue.OfSet(held.number.toInt(), there(held.sides, held.before?.let(::shownTarget), held.after?.let(::shownTarget)))
    is GymChangedValue.RestSeconds -> ChangedValue.Rest(sides(held.sides, held.before?.toInt(), held.after?.toInt()))
}

// Of values that are never none: each side that is there has one.
private fun <T : Any> there(sides: GymSides, before: T?, after: T?): Sides<T> = when (sides) {
    GymSides.CHANGED -> Sides.Changed(checkNotNull(before), checkNotNull(after))
    GymSides.SAME -> Sides.Same(checkNotNull(after))
    GymSides.NEW -> Sides.New(checkNotNull(after))
    GymSides.GONE -> Sides.Gone(checkNotNull(before))
}

private fun <T> sides(sides: GymSides, before: T, after: T): Sides<T> = when (sides) {
    GymSides.CHANGED -> Sides.Changed(before, after)
    GymSides.SAME -> Sides.Same(after)
    GymSides.NEW -> Sides.New(after)
    GymSides.GONE -> Sides.Gone(before)
}

internal fun decisionRefusal(refusal: GymRefusal): DecisionRefusal = when (refusal) {
    is GymRefusal.ProposalSettled -> DecisionRefusal.Settled(shownVerdict(refusal.verdict))
    is GymRefusal.ProposalOutdated -> DecisionRefusal.Outdated(shownOutdated(refusal.why))
    is GymRefusal.Gone -> DecisionRefusal.Gone
    is GymRefusal.SetCount, is GymRefusal.LoadBound, is GymRefusal.LoadFloor, GymRefusal.LineCount -> DecisionRefusal.Targets
    GymRefusal.NameBlank, GymRefusal.NameTooLong, GymRefusal.OtherRoutines, is GymRefusal.Taken, is GymRefusal.Stale,
    is GymRefusal.WorkoutOpen, is GymRefusal.WorkoutFinished, GymRefusal.WorkoutUndated, is GymRefusal.MovementUnknown,
    GymRefusal.Reps, GymRefusal.NoteTooLong, GymRefusal.SetLoadBound, GymRefusal.SetLoadFloor, GymRefusal.SetsSpent,
    GymRefusal.BodyWeight, GymRefusal.WeighInAhead, is GymRefusal.OtherSet, GymRefusal.PlanAbsent,
    is GymRefusal.MovementAbsent, is GymRefusal.MovementLogged, GymRefusal.MovementRepeated,
    GymRefusal.NoteBlank, GymRefusal.CoachNoteTooLong, GymRefusal.NotesFull -> DecisionRefusal.Other
}

internal fun noteRefusal(refusal: GymRefusal): NoteRefusal = when (refusal) {
    GymRefusal.NoteBlank -> NoteRefusal.Blank
    GymRefusal.CoachNoteTooLong -> NoteRefusal.TooLong
    GymRefusal.NotesFull -> NoteRefusal.Full
    is GymRefusal.Stale -> NoteRefusal.ChangedElsewhere
    is GymRefusal.Gone -> NoteRefusal.Gone
    GymRefusal.NameBlank, GymRefusal.NameTooLong, GymRefusal.LineCount, is GymRefusal.SetCount, is GymRefusal.LoadBound,
    is GymRefusal.LoadFloor, GymRefusal.OtherRoutines, is GymRefusal.Taken, is GymRefusal.WorkoutOpen,
    is GymRefusal.WorkoutFinished, GymRefusal.WorkoutUndated, is GymRefusal.MovementUnknown, GymRefusal.Reps,
    GymRefusal.NoteTooLong, GymRefusal.SetLoadBound, GymRefusal.SetLoadFloor, GymRefusal.SetsSpent, GymRefusal.BodyWeight,
    GymRefusal.WeighInAhead, is GymRefusal.OtherSet, GymRefusal.PlanAbsent, is GymRefusal.MovementAbsent,
    is GymRefusal.MovementLogged, GymRefusal.MovementRepeated, is GymRefusal.ProposalSettled,
    is GymRefusal.ProposalOutdated -> NoteRefusal.Other
}
