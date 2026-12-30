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
import works.windmill.core.AccountDoorCall
import works.windmill.core.BegunCoach
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.core.HeldRoadmapConversation
import works.windmill.core.HeldRoadmapConversations
import works.windmill.core.HeldRoadmapQuestion
import works.windmill.core.LaneName
import works.windmill.core.OpenedRoadmapProposal
import works.windmill.core.QuestionPicture
import works.windmill.core.RoadmapAbility
import works.windmill.core.RoadmapAnswer
import works.windmill.core.RoadmapAnswerStanding
import works.windmill.core.RoadmapChatSubject
import works.windmill.core.RoadmapConversationRow
import works.windmill.core.RoadmapEnd as StoredEnd
import works.windmill.core.RoadmapFormRow
import works.windmill.core.RoadmapMadeProposal
import works.windmill.core.RoadmapMessage
import works.windmill.core.RoadmapProposalAnswer
import works.windmill.core.RoadmapProposalEnd
import works.windmill.core.RoadmapReadLine
import works.windmill.core.RoadmapReadRow
import works.windmill.core.RoadmapReadRowsState
import works.windmill.core.RoadmapReceipt
import works.windmill.core.RoadmapReceiptChange
import works.windmill.core.RoadmapStepField
import works.windmill.core.SentPicture as StoredPicture
import works.windmill.core.maxRoadmapQuestionBytes
import works.windmill.journal.wellFormed
import works.windmill.roadmap.coach.Ability
import works.windmill.roadmap.coach.ChatSubject
import works.windmill.roadmap.coach.FormRow
import works.windmill.roadmap.coach.Proposed
import works.windmill.roadmap.coach.ReadField
import works.windmill.roadmap.coach.ReadLine
import works.windmill.roadmap.coach.Receipt
import works.windmill.roadmap.coach.RoadmapPart
import works.windmill.roadmap.coach.RoadmapReadStep
import works.windmill.roadmap.coach.proposal.FoundProposal
import works.windmill.roadmap.coach.proposal.OpenProposal
import works.windmill.roadmap.coach.proposal.ProposalEnd

// Roadmap's conversations with Coach in the phone's store. Its calls stand in the roadmaps' one lane, and what is read stays
// in the library, which a window is taken from.
class StoredRoadmapCoach(private val phone: PhoneDevice) : RoadmapCoachStore {
    private val lane = phone.lane(LaneName.ROADMAP)

    // The seats of a review's map are found beside all else.
    private val mapLane = phone.Lane()

    override suspend fun conversation(id: String): Conversation<RoadmapPart>? = held(id)?.let { held -> lane.ask { ReadConversation(held) } }

    override suspend fun subject(conversation: String): ChatSubject? =
        held(conversation)?.let { held -> lane.ask { held.subject() } }?.let(::shownSubject)

    private suspend fun held(conversation: String): HeldRoadmapConversation? {
        val read = lane.ask { it.roadmapConversation(conversation) }
        phone.tell(read.turn)

        return read.conversation
    }

    override suspend fun conversations(current: String?, only: String?): RoadmapConversations? {
        val read = lane.ask { it.roadmapConversations(current, only) }
        phone.tell(read.turn)

        return read.conversations?.let { held -> lane.ask { ReadConversations(held) } }
    }

    override suspend fun proposal(conversation: String, id: String): FoundProposal? {
        val held = held(conversation) ?: return null
        val read = lane.ask { it.openRoadmapProposal(held, id) }
        phone.tell(read.turn)

        return when (val opened = read.opened) {
            is OpenedRoadmapProposal.Read -> {
                val stored = lane.ask { opened.proposal.read() }
                FoundProposal.Open(StoredProposal(opened.proposal, stored, phone, mapLane))
            }
            OpenedRoadmapProposal.Gone -> FoundProposal.Gone
            OpenedRoadmapProposal.NotRead -> null
        }
    }

    override suspend fun apply(proposal: OpenProposal): ProposalEnd? {
        val held = (proposal as StoredProposal).held
        return decide { it.applyRoadmapProposal(held) }
    }

    override suspend fun reject(conversation: String, proposal: String): ProposalEnd? {
        val held = held(conversation) ?: return ProposalEnd.NotWritten
        return decide { it.rejectRoadmapProposal(held, proposal) }
    }

    private suspend fun decide(call: (Device) -> RoadmapProposalAnswer): ProposalEnd? {
        val answer = lane.ask(call)
        phone.tell(answer.turn)

        return when (val end = answer.end) {
            // A phone takes none back.
            is RoadmapProposalEnd.Done -> ProposalEnd.Stands(shownStanding(end.state, isUndone = false))
            is RoadmapProposalEnd.Refused -> ProposalEnd.Refused(shownRefusal(end.why))
            RoadmapProposalEnd.NotWritten -> ProposalEnd.NotWritten
            RoadmapProposalEnd.NotKnown -> null
        }
    }

    override suspend fun report(report: AnswerReport): AccountDoorCall? =
        held(report.conversation)?.let { held -> lane.ask { held.report(report.answer, wellFormed(report.words)) } }

    override suspend fun question(field: FieldKey): QuestionMoment? {
        val read = lane.ask { it.roadmapQuestion(field.of, field.part) }
        phone.tell(read.turn)

        return read.question?.let { held -> lane.ask { ReadQuestion(held) } }
    }

    override suspend fun sentPicture(id: String): SentPicture {
        val read = lane.ask { it.roadmapSentPicture(id) }
        phone.tell(read.turn)

        return when (val picture = read.picture) {
            is StoredPicture.Here -> SentPicture.Here(picture.bytes)
            StoredPicture.Elsewhere -> SentPicture.Elsewhere
            StoredPicture.NotRead -> SentPicture.Unread
        }
    }

    override val questionBytes by lazy { maxRoadmapQuestionBytes().toInt() }

    // What an earlier process left running, asked for once for each person.
    fun takeUp(device: Device, account: String?): CoachTurn? = begun(device.takeUpRoadmapCoach(account))

    private fun begun(begun: BegunCoach): CoachTurn? {
        phone.tell(begun.turn)

        return begun.coach
    }

    private suspend fun write(call: (Device) -> RoadmapAnswer): RoadmapEnd<Unit> {
        val answer = lane.ask(call)
        phone.tell(answer.turn)

        return when (val end = answer.end) {
            is StoredEnd.Done -> RoadmapEnd.Done(Unit)
            is StoredEnd.Refused -> error("no rule refuses this, and ${end.refusal::class.simpleName} did")
            StoredEnd.NotWritten -> RoadmapEnd.NotWritten
            StoredEnd.NotKnown -> RoadmapEnd.NotKnown
        }
    }

    private inner class ReadConversation(private val held: HeldRoadmapConversation) : Conversation<RoadmapPart> {
        override val isWhole = held.isWhole()
        override val title = held.title()
        override val count = held.count().toInt()

        override fun window(first: Int, size: Int) = held.window(first.toUInt(), size.toUInt()).map(::shownMessage)

        override fun place(message: String) = held.place(message)?.toInt()

        override suspend fun steps(answer: String): List<RoadmapReadStep>? {
            val read = lane.ask { it.roadmapReadRows(answer) }
            phone.tell(read.turn)

            return when (val rows = read.rows) {
                is RoadmapReadRowsState.Read -> rows.rows.map(::shownStep)
                RoadmapReadRowsState.Gone -> emptyList()
                RoadmapReadRowsState.NotRead -> null
            }
        }
    }

    private inner class ReadConversations(private val held: HeldRoadmapConversations) : RoadmapConversations {
        override val isWhole = held.isWhole()
        override val count = held.count().toInt()
        override val current = held.current().toInt()

        override fun window(first: Int, size: Int) = held.window(first.toUInt(), size.toUInt()).map(::shownRow)

        override fun place(conversation: String) = held.place(conversation)?.toInt()

        override suspend fun delete(conversation: String) = write { it.deleteRoadmapConversation(held, conversation) }
    }

    private inner class ReadQuestion(private val held: HeldRoadmapQuestion) : QuestionMoment {
        override val text = held.text()
        override val picture = held.picture()?.let { KeptPicture(it.id, it.bytes) }

        override suspend fun keep(text: String, picture: AskedPicture?): QuestionEnd {
            val stored = when (picture) {
                is AskedPicture.Kept -> QuestionPicture.Kept(picture.id)
                is AskedPicture.Chosen -> QuestionPicture.Chosen(picture.id, picture.mediaType, picture.original, picture.model)
                null -> null
            }

            return when (write { it.keepRoadmapQuestion(held, wellFormed(text), stored) }) {
                is RoadmapEnd.Done -> QuestionEnd.Kept
                is RoadmapEnd.Refused, RoadmapEnd.NotWritten -> QuestionEnd.NotWritten
                RoadmapEnd.NotKnown -> QuestionEnd.NotKnown
            }
        }

        override fun begin(device: Device, conversation: String?, account: String?): CoachTurn? =
            begun(device.askRoadmapCoach(held, conversation, account))
    }
}

internal fun shownSubject(held: RoadmapChatSubject): ChatSubject = when (held) {
    RoadmapChatSubject.EveryRoadmap -> ChatSubject.EveryRoadmap
    is RoadmapChatSubject.Roadmap -> ChatSubject.OfRoadmap(held.id, shownName(held.title))
    is RoadmapChatSubject.Step -> ChatSubject.OfStep(held.id, shownName(held.label), held.roadmap, shownName(held.title))
    is RoadmapChatSubject.NewStep -> ChatSubject.OfNewStep(held.roadmap, shownName(held.title))
}

// Without one the room says so in the person's language.
internal fun shownName(held: String?): String? = held?.ifBlank { null }

internal fun shownMessage(held: RoadmapMessage): Message<RoadmapPart> = when (held) {
    is RoadmapMessage.Question -> Message.Question(held.id, held.text, held.at?.let(::shownMoment), held.pictures)
    is RoadmapMessage.Answer -> Message.Answer(
        held.id,
        held.text,
        held.at?.let(::shownMoment),
        shownStanding(held.standing),
        // The answer to a change is its receipt alone.
        held.read?.let(::shownLine).takeIf { held.text.isNotBlank() },
        held.receipts.mapIndexed { at, receipt -> RoadmapPart.Wrote(at, shownReceipt(receipt)) } +
            held.proposals.map { RoadmapPart.Proposed(shownCard(it)) },
        needsAccount = false,
    )
}

private fun shownMoment(ms: ULong): Instant = Instant.ofEpochMilli(ms.toLong())

private fun shownStanding(held: RoadmapAnswerStanding): Standing = when (held) {
    is RoadmapAnswerStanding.Working -> Standing.Working(held.latest?.let(::shownAbility))
    RoadmapAnswerStanding.WorkingElsewhere -> Standing.WorkingElsewhere
    RoadmapAnswerStanding.Whole -> Standing.Whole
    RoadmapAnswerStanding.CutShort -> Standing.CutShort
    RoadmapAnswerStanding.Declined -> Standing.Declined
    RoadmapAnswerStanding.Failed -> Standing.Failed
    RoadmapAnswerStanding.Stopped -> Standing.Stopped
    RoadmapAnswerStanding.Interrupted -> Standing.Interrupted
}

private fun shownAbility(held: RoadmapAbility): Ability = when (held) {
    RoadmapAbility.GET_TREE -> Ability.ReadRoadmap
    RoadmapAbility.GET_NODES -> Ability.ReadSteps
    RoadmapAbility.FIND_NODES -> Ability.FindSteps
    RoadmapAbility.GET_PROGRESS -> Ability.ReadProgress
    RoadmapAbility.GET_DIAGNOSTICS -> Ability.LookForProblems
    RoadmapAbility.LIST_TREES -> Ability.ListRoadmaps
    RoadmapAbility.SET_PROGRESS -> Ability.MarkStep
    RoadmapAbility.UPDATE_NODE -> Ability.ChangeStep
    RoadmapAbility.CREATE_NODE -> Ability.AddStep
    RoadmapAbility.CONNECT -> Ability.LinkSteps
    RoadmapAbility.PROPOSE -> Ability.Propose
}

private fun shownLine(held: RoadmapReadLine): ReadLine = when (held) {
    is RoadmapReadLine.Roadmaps -> ReadLine.Roadmaps(held.count.toInt())
    is RoadmapReadLine.Roadmap -> ReadLine.OfRoadmap(held.steps.toInt(), held.hasPhoto)
}

private fun shownReceipt(held: RoadmapReceipt) = Receipt(
    held.roadmap,
    held.step,
    shownName(held.label),
    when (val change = held.change) {
        RoadmapReceiptChange.Completed -> Receipt.Change.Completed
        RoadmapReceiptChange.Reset -> Receipt.Change.Reset
        RoadmapReceiptChange.Renamed -> Receipt.Change.Renamed
        RoadmapReceiptChange.Described -> Receipt.Change.Described
        RoadmapReceiptChange.Relinked -> Receipt.Change.Relinked
        RoadmapReceiptChange.Changed -> Receipt.Change.Several
        is RoadmapReceiptChange.AddedSubtasks -> Receipt.Change.AddedSubtasks(change.subtasks)
        is RoadmapReceiptChange.Created -> Receipt.Change.Created(change.follows.map(::shownName))
        is RoadmapReceiptChange.Linked -> Receipt.Change.Linked(shownName(change.follows))
        is RoadmapReceiptChange.Drafted -> Receipt.Change.Drafted(change.rows.map(::shownFormRow))
    },
    held.isUndone,
    held.isShown,
)

private fun shownFormRow(held: RoadmapFormRow): FormRow = when (held) {
    RoadmapFormRow.LABEL -> FormRow.Name
    RoadmapFormRow.DESCRIPTION -> FormRow.Description
    RoadmapFormRow.KIND -> FormRow.Kind
    RoadmapFormRow.REQUIRES -> FormRow.Requires
    RoadmapFormRow.OPENS -> FormRow.Opens
    RoadmapFormRow.LINKS -> FormRow.Links
}

internal fun shownStep(held: RoadmapReadRow): RoadmapReadStep = when (held) {
    is RoadmapReadRow.Roadmaps -> RoadmapReadStep.Roadmaps(held.count.toInt())
    is RoadmapReadRow.Roadmap -> RoadmapReadStep.OfRoadmap(shownName(held.title), held.steps.toInt(), held.done?.toInt())
    is RoadmapReadRow.Step -> RoadmapReadStep.OfStep(shownName(held.label), held.fields.mapNotNull(::shownField))
    is RoadmapReadRow.Progress -> RoadmapReadStep.Progress(held.done.toInt())
    is RoadmapReadRow.Found -> RoadmapReadStep.Found(held.count.toInt())
    RoadmapReadRow.Problems -> RoadmapReadStep.Problems
}

// The others are what the Board shows of each step.
private fun shownField(held: RoadmapStepField): ReadField? = when (held) {
    RoadmapStepField.DESCRIPTION -> ReadField.Description
    RoadmapStepField.LINKS -> ReadField.Links
    RoadmapStepField.SUBTASKS -> ReadField.Subtasks
    RoadmapStepField.PREREQUISITES -> ReadField.Requires
    RoadmapStepField.OPENS -> ReadField.Opens
    RoadmapStepField.ID,
    RoadmapStepField.LABEL,
    RoadmapStepField.KIND,
    RoadmapStepField.STATE,
    RoadmapStepField.UNLOCK_COUNT,
    RoadmapStepField.SUMMARY,
    -> null
}

internal fun shownRow(held: RoadmapConversationRow): ConversationRow {
    val proposed = held.proposal?.let(::shownProposed)
    val comesTo = when {
        held.isAnswering -> ComesTo.Answering
        proposed != null -> ComesTo.Made(proposed)
        else -> ComesTo.Words
    }

    return ConversationRow(
        held.thread,
        held.title.orEmpty(),
        held.lastSaidAt?.let(::shownMoment),
        comesTo,
        about = shownSubject(held.subject),
        goesWithIt = proposed?.goes,
    )
}

private fun shownProposed(held: RoadmapMadeProposal) = Proposed(held.changes.toInt(), shownStanding(held.state, held.isUndone))
