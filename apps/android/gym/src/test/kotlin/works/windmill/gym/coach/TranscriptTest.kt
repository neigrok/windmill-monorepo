package works.windmill.gym.coach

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
