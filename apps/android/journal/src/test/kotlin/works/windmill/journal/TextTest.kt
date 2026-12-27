package works.windmill.journal

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TextTest {
    private fun changed(old: String, new: String): Difference {
        val difference = checkNotNull(Difference.between(old, new))
        assertEquals(new, old.replaceRange(difference.start, difference.end, difference.words))

        return difference
    }

    @Test
    fun `only the stretch that differs is replaced`() {
        assertEquals(Difference(4, 4, "big "), changed("One task", "One big task"))
        assertEquals(Difference(4, 8, ""), changed("One big task", "One task"))
        assertEquals(Difference(2, 2, "a"), changed("aa", "aaa"))
        assertNull(Difference.between("One task", "One task"))
    }

    @Test
    fun `an emoji is replaced whole, though its first or its second half is the same`() {
        assertEquals(Difference(1, 3, "\uD83D\uDE01"), changed("a\uD83D\uDE00b", "a\uD83D\uDE01b"))
        assertEquals(Difference(1, 3, "\uD83C\uDE00"), changed("a\uD83D\uDE00b", "a\uD83C\uDE00b"))
    }
}
