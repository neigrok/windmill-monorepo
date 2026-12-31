package works.windmill.coach

import org.junit.Assert.assertEquals
import org.junit.Test

class TranscriptTest {
    private fun keys(talk: TalkFake<*>, size: Int, canSignIn: Boolean = false): List<String> =
        Transcript().items(talk, size, selecting = null, canSignIn).orEmpty().map { it.key }

    @Test
    fun `a question says when it was asked only after a long silence, also where what came before is out of sight`() {
        val talk = TalkFake(
            "Big talk",
            listOf(
                question("q1", "One", "2030-06-15T10:00:00"),
                answered<Nothing>("a1", "First", "2030-06-15T10:00:10"),
                question("q2", "Two", "2030-06-15T10:59:59"),
                answered<Nothing>("a2", "Second", "2030-06-15T11:00:10"),
                question("q3", "Three", "2030-06-15T11:59:59"),
                answered<Nothing>("a3", "Third", "2030-06-15T12:00:10"),
            ),
        )

        assertEquals(
            listOf("question q2", "answer a2 0", "foot a2", "stamp q3", "question q3", "answer a3 0", "foot a3"),
            keys(talk, size = 4),
        )
    }

    @Test
    fun `a conversation is read from its newest answer on, and from its end while that is awaited, written or without words`() {
        val asked = question("q1", "One", "2030-06-15T10:00:00")
        val answer = answered<Nothing>("a1", "First\n\nSecond", "2030-06-15T10:00:10")
        val again = question("q2", "Two", "2030-06-15T10:20:00")
        val late = answered<Nothing>("a2", "Third", "2030-06-15T10:20:10")

        fun begins(vararg messages: Message<Nothing>): String {
            val talk = TalkFake("Big talk", messages.toList())
            val items = Transcript().items(talk, size = 16, selecting = null, canSignIn = false).orEmpty()

            return items[items.readFrom(talk.newestAnswer)].key
        }
        assertEquals("answer a1 0", begins(asked, answer))
        assertEquals("answer a2 0", begins(asked, answer, again, late))
        assertEquals("answer a2 0", begins(asked, answer, again, late.copy(standing = Standing.CutShort)))
        assertEquals("question q2", begins(asked, answer, again))
        assertEquals("standing a2", begins(asked, answer, again, late.copy(standing = Standing.Working(latest = null))))
        assertEquals("standing a2", begins(asked, answer, again, late.copy(text = "", standing = Standing.Stopped)))
    }

    @Test
    fun `an account is offered under the last answer alone`() {
        val talk = TalkFake(
            "Big talk",
            listOf(
                question("q1", "One", "2030-06-15T10:00:00"),
                answered<Nothing>("a1", "First", "2030-06-15T10:00:10", needsAccount = true),
                question("q2", "Two", "2030-06-15T10:20:00"),
                answered<Nothing>("a2", "Second", "2030-06-15T10:20:10", needsAccount = true),
            ),
        )

        val offers = keys(talk, size = 16, canSignIn = true).filter { "account" in it }
        assertEquals(listOf(TalkItem.NeedsAccount("a2").key), offers)
        assertEquals(emptyList<String>(), keys(talk, size = 16).filter { "account" in it })
    }
}
