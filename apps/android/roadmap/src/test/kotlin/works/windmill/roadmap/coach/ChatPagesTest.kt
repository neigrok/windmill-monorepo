package works.windmill.roadmap.coach

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import works.windmill.coach.FieldKey
import works.windmill.coach.OpenTalk
import works.windmill.coach.Purpose
import works.windmill.roadmap.OpenPages
import works.windmill.roadmap.RoadmapPages

class ChatPagesTest {
    private val pages = RoadmapPages(OpenPages(shown = "big"))
    private val ofBig = FieldKey("big")
    private val ofTask = FieldKey("big", "task")

    private val chat get() = pages.open.coach?.run { about to talk.conversation }

    @Test
    fun `whoever asks goes on in the conversation that was last in sight about the same thing`() {
        pages.askCoach(ofBig)
        assertEquals(ofBig to null, chat)
        pages.begun(ofBig, "big-talk")
        assertEquals(ofBig to "big-talk", chat)
        pages.leaveChat()

        pages.visit("task")
        pages.askCoach(ofTask)
        assertEquals(ofTask to null, chat)
        pages.leaveChat()
        pages.leaveStep()

        pages.askCoach(ofBig)
        assertEquals(ofBig to "big-talk", chat)
        pages.showChat(null)
        assertEquals(ofBig to null, chat)
        pages.leaveChat()

        pages.askCoach(ofBig)
        assertEquals(ofBig to null, chat)
    }

    @Test
    fun `a conversation that began while its person was elsewhere is found where it was asked, unless another took its place`() {
        pages.askCoach(ofBig)
        pages.leaveChat()
        pages.begun(ofBig, "big-talk")
        assertNull(chat)
        pages.askCoach(ofBig)
        assertEquals(ofBig to "big-talk", chat)

        pages.openChat(ofBig, "older-talk")
        pages.begun(ofBig, "late-talk")
        assertEquals(ofBig to "older-talk", chat)
        assertEquals(mapOf(ofBig to "older-talk"), pages.open.chats)
    }

    @Test
    fun `a new chat is about what the one before it was about, and an older one about what that says`() {
        pages.askCoach(ofTask)
        pages.showChat("other-talk")
        assertEquals(null to "other-talk", chat)
        pages.knowAbout("late-talk", ofBig)
        assertEquals(null to "other-talk", chat)
        val everything = FieldKey()
        pages.knowAbout("other-talk", everything)
        assertEquals(everything to "other-talk", chat)
        pages.knowAbout("other-talk", ofBig)
        assertEquals(everything to "other-talk", chat)
        assertEquals(Purpose.Read, pages.open.coach?.talk?.purpose)

        pages.showChat(null)
        assertEquals(everything to null, chat)
        assertEquals(Purpose.Write, pages.open.coach?.talk?.purpose)
        pages.openChat(about = null, "unknown-talk")
        pages.showChat(null)
        assertEquals(ofBig to null, chat)
    }

    @Test
    fun `a step that an answer names lies over Coach, and one that lies beneath is gone back to`() {
        pages.visit("task")
        pages.askCoach(ofTask)
        pages.visit("next")
        pages.visit("last")
        assertEquals(listOf("next", "last"), pages.open.stepsOnTop)
        assertEquals(false, pages.open.isChatInSight)
        pages.leaveStep()
        pages.leaveStep()
        assertEquals(true, pages.open.isChatInSight)

        pages.visit("next")
        pages.visit("task")
        assertEquals(listOf("task") to null, pages.open.trail to chat)
    }

    @Test
    fun `a deleted step beneath Coach leaves the steps over it where they are`() {
        pages.visit("task")
        pages.askCoach(ofTask)
        pages.visit("next")
        pages.forgetStep("task")
        assertEquals(listOf("next") to listOf("next"), pages.open.trail to pages.open.stepsOnTop)

        pages.forgetStep("next")
        assertEquals(emptyList<String>() to true, pages.open.trail to pages.open.isChatInSight)
        pages.leaveChat()
        assertEquals(OpenPages(shown = "big"), pages.open.copy(chats = emptyMap()))
    }

    @Test
    fun `Back takes one page of Coach's at a time, and the roadmap beneath knows what was last said about it`() {
        pages.askCoach(ofBig)
        pages.turnChat { copy(isHistory = true) }
        pages.leaveChat()
        assertEquals(OpenTalk(purpose = Purpose.Write), pages.open.coach?.talk)

        pages.begun(ofBig, "big-talk")
        pages.goInto("small")
        assertNull(chat)
        pages.askCoach(FieldKey("small"))
        pages.begun(FieldKey("small"), "small-talk")
        pages.leaveChat()
        pages.goOut()
        assertEquals(ofBig to "big-talk", chat)
        assertEquals(mapOf(ofBig to "big-talk", FieldKey("small") to "small-talk"), pages.open.chats)
    }
}
