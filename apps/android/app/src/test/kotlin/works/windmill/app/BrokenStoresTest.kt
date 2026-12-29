package works.windmill.app

import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.LaneName
import works.windmill.core.StoreOnPhone

class BrokenStoresTest {
    @get:Rule
    val folder = TemporaryFolder()

    private fun place(store: String) = File(folder.root, "backed_up/stores/$store").apply { mkdirs() }

    private suspend fun until(holds: () -> Boolean) = withTimeout(30_000) {
        while (!holds()) delay(20)
    }

    // What was held up goes on by a count, so that going on twice is seen too.
    private class Held(folder: File, scope: CoroutineScope) {
        val reports = mutableListOf<String>()
        val readAgain = mutableListOf<LaneName>()
        var wentOn = 0
        val stores = BrokenStores(phoneDevice(folder) { reports += it.call }, readAgain::add, scope)

        fun tries(vararg held: StoreOnPhone) = stores.tryAgain(held.toList()) { wentOn += 1 }
    }

    @Test
    fun `each broken store is asked about in its turn, and what they held up goes on once, after the last`() = runBlocking {
        for (store in listOf("gym", "journal")) File(place(store), "$store.db").writeText("Original entity ".repeat(100))
        val held = Held(folder.root, this)

        held.tries(StoreOnPhone.GYM, StoreOnPhone.ROADMAP, StoreOnPhone.JOURNAL)
        until { held.stores.asked == StoreOnPhone.GYM }
        held.stores.setAside()
        held.stores.setAside()
        assertEquals(null, held.stores.asked)
        until { held.stores.asked == StoreOnPhone.JOURNAL }
        assertEquals(0, held.wentOn)
        assertEquals(listOf(LaneName.GYM), held.readAgain)

        held.stores.setAside()
        until { held.wentOn > 0 }
        assertEquals(1, held.wentOn)
        assertEquals(listOf(LaneName.GYM, LaneName.JOURNAL), held.readAgain)
        assertEquals(setOf("gym.open", "gym.set_aside", "journal.open", "journal.set_aside"), held.reports.toSet())
        assertEquals(listOf("gym-1", "journal-1"), withContext(Dispatchers.IO) { aside() })
    }

    @Test
    fun `a store that another try may open is not offered, and what it held up goes on to say so`() = runBlocking {
        File(place("gym"), "gym.db").mkdirs()
        val held = Held(folder.root, this)

        held.tries(StoreOnPhone.GYM)
        until { held.wentOn > 0 }
        assertEquals(null, held.stores.asked)
        assertEquals(listOf<LaneName>(), held.readAgain)
        assertEquals(listOf<String>(), aside())
    }

    private fun aside() = folder.root.walk().filter { it.parentFile?.name == "set_aside" }.map { it.name }.sorted().toList()
}
