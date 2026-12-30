package works.windmill.app

import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.coach.ComesTo
import works.windmill.coach.ConversationRow
import works.windmill.coach.Message
import works.windmill.coach.Standing
import works.windmill.core.RoadmapAbility
import works.windmill.core.RoadmapAnswerStanding
import works.windmill.core.RoadmapChatSubject
import works.windmill.core.RoadmapConversationRow
import works.windmill.core.RoadmapFormRow
import works.windmill.core.RoadmapMadeProposal
import works.windmill.core.RoadmapMessage
import works.windmill.core.RoadmapProposalState
import works.windmill.core.RoadmapReadLine
import works.windmill.core.RoadmapReadRow
import works.windmill.core.RoadmapReceipt
import works.windmill.core.RoadmapReceiptChange
import works.windmill.core.RoadmapStepField
import works.windmill.roadmap.coach.Ability
import works.windmill.roadmap.coach.ChatSubject
import works.windmill.roadmap.coach.FormRow
import works.windmill.roadmap.coach.Proposed
import works.windmill.roadmap.coach.ReadField
import works.windmill.roadmap.coach.ReadLine
import works.windmill.roadmap.coach.Receipt
import works.windmill.roadmap.coach.RoadmapPart
import works.windmill.roadmap.coach.RoadmapReadStep
import works.windmill.roadmap.coach.proposal.ProposalStanding

// What the library gives, as the room is given it.
class StoredRoadmapCoachTest {
    private fun answer(
        standing: RoadmapAnswerStanding = RoadmapAnswerStanding.Whole,
        text: String = "Big answer",
        read: RoadmapReadLine? = null,
        receipts: List<RoadmapReceipt> = emptyList(),
    ) = shownMessage(RoadmapMessage.Answer("big-answer", text, 1_000u, standing, read, receipts, proposals = emptyList())) as Message.Answer<RoadmapPart>

    @Test
    fun `an answer is shown with where it stands and what it rests on, and one without words with what it wrote alone`() {
        val question = shownMessage(RoadmapMessage.Question("big-question", "Big task?", listOf("big-picture"), at = null))
        assertEquals(Message.Question("big-question", "Big task?", at = null, listOf("big-picture")), question)

        val read = RoadmapReadLine.Roadmap(steps = 8u, hasPhoto = true)
        val whole = Message.Answer<RoadmapPart>(
            "big-answer",
            "Big answer",
            Instant.ofEpochSecond(1),
            Standing.Whole,
            ReadLine.OfRoadmap(8, hasPhoto = true),
            parts = emptyList(),
            needsAccount = false,
        )
        assertEquals(whole, answer(read = read))
        assertEquals(whole.copy(text = "", read = null), answer(text = "", read = read))
        assertEquals(ReadLine.Roadmaps(3), answer(read = RoadmapReadLine.Roadmaps(3u)).read)

        val standings = listOf(
            RoadmapAnswerStanding.Working(RoadmapAbility.PROPOSE) to Standing.Working(Ability.Propose),
            RoadmapAnswerStanding.Working(latest = null) to Standing.Working(latest = null),
            RoadmapAnswerStanding.WorkingElsewhere to Standing.WorkingElsewhere,
            RoadmapAnswerStanding.CutShort to Standing.CutShort,
            RoadmapAnswerStanding.Declined to Standing.Declined,
            RoadmapAnswerStanding.Failed to Standing.Failed,
            RoadmapAnswerStanding.Stopped to Standing.Stopped,
            RoadmapAnswerStanding.Interrupted to Standing.Interrupted,
        )
        assertEquals(standings.map { it.second }, standings.map { answer(it.first).standing })
        assertEquals(Ability.entries, RoadmapAbility.entries.map { (answer(RoadmapAnswerStanding.Working(it)).standing as Standing.Working).latest })
    }

    @Test
    fun `everything that Coach wrote is told in the order in which it was made`() {
        val changes = listOf(
            RoadmapReceiptChange.Completed to Receipt.Change.Completed,
            RoadmapReceiptChange.Reset to Receipt.Change.Reset,
            RoadmapReceiptChange.Renamed to Receipt.Change.Renamed,
            RoadmapReceiptChange.Described to Receipt.Change.Described,
            RoadmapReceiptChange.Relinked to Receipt.Change.Relinked,
            RoadmapReceiptChange.Changed to Receipt.Change.Several,
            RoadmapReceiptChange.AddedSubtasks(listOf("One", "Two")) to Receipt.Change.AddedSubtasks(listOf("One", "Two")),
            RoadmapReceiptChange.Created(listOf("Big task", "")) to Receipt.Change.Created(listOf("Big task", null)),
            RoadmapReceiptChange.Linked("Big task") to Receipt.Change.Linked("Big task"),
            RoadmapReceiptChange.Drafted(RoadmapFormRow.entries) to Receipt.Change.Drafted(FormRow.entries),
        )
        val held = changes.map { RoadmapReceipt("big", "task", "Next task", it.first, isUndone = false, isShown = true) }
        val gone = RoadmapReceipt("big", "gone", "", RoadmapReceiptChange.Completed, isUndone = true, isShown = false)

        val told = changes.map { Receipt("big", "task", "Next task", it.second) } +
            Receipt("big", "gone", name = null, Receipt.Change.Completed, isUndone = true, isThere = false)
        assertEquals(told.mapIndexed(RoadmapPart::Wrote), answer(receipts = held + gone).parts)
    }

    @Test
    fun `a step that was read is told by the fields that a person knows by a name`() {
        val rows = listOf(
            RoadmapReadRow.Roadmaps(3u) to RoadmapReadStep.Roadmaps(3),
            RoadmapReadRow.Roadmap("Big roadmap", steps = 8u, done = 3u) to RoadmapReadStep.OfRoadmap("Big roadmap", 8, 3),
            RoadmapReadRow.Roadmap(title = "", steps = 8u, done = null) to RoadmapReadStep.OfRoadmap(title = null, 8, done = null),
            RoadmapReadRow.Step("Big task", RoadmapStepField.entries) to
                RoadmapReadStep.OfStep("Big task", listOf(ReadField.Requires, ReadField.Description, ReadField.Links, ReadField.Subtasks, ReadField.Opens)),
            RoadmapReadRow.Progress(3u) to RoadmapReadStep.Progress(3),
            RoadmapReadRow.Found(2u) to RoadmapReadStep.Found(2),
            RoadmapReadRow.Problems to RoadmapReadStep.Problems,
        )

        assertEquals(rows.map { it.second }, rows.map { shownStep(it.first) })
    }

    @Test
    fun `a conversation's row says what it is about, and what became of what was proposed in it`() {
        fun row(subject: RoadmapChatSubject, proposal: RoadmapMadeProposal? = null, isAnswering: Boolean = false) =
            shownRow(RoadmapConversationRow("big", "Big talk", subject, 1_000u, isAnswering, proposal))

        val subjects = listOf(
            RoadmapChatSubject.EveryRoadmap to ChatSubject.EveryRoadmap,
            RoadmapChatSubject.Roadmap("big", "Big roadmap") to ChatSubject.OfRoadmap("big", "Big roadmap"),
            RoadmapChatSubject.Step("task", "Big task", "big", title = null) to ChatSubject.OfStep("task", "Big task", "big", title = null),
            RoadmapChatSubject.NewStep("big", "Big roadmap") to ChatSubject.OfNewStep("big", "Big roadmap"),
        )
        val told = subjects.map { ConversationRow("big", "Big talk", Instant.ofEpochSecond(1), ComesTo.Words, it.second) }
        assertEquals(told, subjects.map { row(it.first) })

        val every = RoadmapChatSubject.EveryRoadmap
        val states = listOf(
            RoadmapMadeProposal(2u, RoadmapProposalState.PENDING, isUndone = false) to ProposalStanding.Waiting,
            RoadmapMadeProposal(2u, RoadmapProposalState.APPLIED, isUndone = false) to ProposalStanding.Applied,
            RoadmapMadeProposal(2u, RoadmapProposalState.APPLIED, isUndone = true) to ProposalStanding.Undone,
            RoadmapMadeProposal(2u, RoadmapProposalState.REJECTED, isUndone = false) to ProposalStanding.Rejected,
            RoadmapMadeProposal(2u, RoadmapProposalState.REPLACED, isUndone = false) to ProposalStanding.Replaced,
            RoadmapMadeProposal(2u, RoadmapProposalState.STALE, isUndone = false) to ProposalStanding.Outdated,
        )
        val rows = states.map { row(every, it.first) }
        assertEquals(states.map { ComesTo.Made(Proposed(2, it.second)) }, rows.map { it.comesTo })
        assertEquals(listOf(true, false, false, false, false, false), rows.map { it.goesWithIt != null })
        assertEquals(ComesTo.Answering, row(every, states.first().first, isAnswering = true).comesTo)
    }
}
