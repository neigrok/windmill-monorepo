package works.windmill.app.syncing

import android.app.Activity
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class FrontWatchTest {
    @Test
    fun `an app is in front from its first activity until its last is left`() {
        val told = mutableListOf<String>()
        val watch = FrontWatch(onFront = { told += "front" }, onBehind = { told += "behind" })
        RuntimeEnvironment.getApplication().registerActivityLifecycleCallbacks(watch)

        val first = Robolectric.buildActivity(Activity::class.java).setup()
        val second = Robolectric.buildActivity(Activity::class.java).setup()
        first.pause().stop()
        assertEquals(listOf("front"), told)

        second.recreate()
        assertEquals(listOf("front"), told)

        second.pause().stop()
        assertEquals(listOf("front", "behind"), told)

        first.restart().start()
        assertEquals(listOf("front", "behind", "front"), told)
    }
}
