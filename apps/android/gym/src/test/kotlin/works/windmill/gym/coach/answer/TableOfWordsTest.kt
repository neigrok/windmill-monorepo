package works.windmill.gym.coach.answer

import org.junit.Assert.assertEquals
import org.junit.Test

class TableOfWordsTest {
    @Test
    fun `short columns share what is left over alike`() {
        assertEquals(listOf(60, 130, 50), columnWidths(listOf(30, 100, 20), bound = 140, room = 240))
    }

    @Test
    fun `a column that the bound cuts short takes what is left over before the others`() {
        assertEquals(listOf(30, 190, 20), columnWidths(listOf(30, 200, 20), bound = 140, room = 240))
        assertEquals(listOf(40, 210, 30), columnWidths(listOf(30, 200, 20), bound = 140, room = 280))
        assertEquals(listOf(200, 180), columnWidths(listOf(260, 220), bound = 140, room = 380))
    }

    @Test
    fun `columns that do not fit are as wide as the bound lets them be`() {
        assertEquals(listOf(140, 140, 50), columnWidths(listOf(200, 300, 50), bound = 140, room = 300))
    }
}
