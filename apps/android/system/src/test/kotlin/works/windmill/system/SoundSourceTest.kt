package works.windmill.system

import org.junit.Assert.assertEquals
import org.junit.Test

class SoundSourceTest {
    @Test
    fun `earbuds that are put on take over, and once they are gone nobody is heard by the phone's own`() {
        val phone = 1
        val earbuds = 2
        var present = listOf(phone)
        val source = SoundSource { present }
        val before = listOf(source.isGone(null), source.isGone(phone), source.isGone(phone))

        present = listOf(phone, earbuds)
        val worn = listOf(source.isGone(null), source.isGone(earbuds))

        present = listOf(phone)
        val lost = listOf(source.isGone(earbuds), source.isGone(null), source.isGone(phone))

        assertEquals(listOf(false, false, false), before)
        assertEquals(listOf(false, false), worn)
        assertEquals(listOf(false, false, true), lost)
    }
}
