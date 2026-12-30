package works.windmill.app.behind

import android.app.Application
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.os.Build
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.pictures.onAndroid

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class WorkBehindTest {
    private val phone = RuntimeEnvironment.getApplication()
    private val scheduler = phone.getSystemService(JobScheduler::class.java)

    private fun asked(): JobInfo? = scheduler.getPendingJob(WorkBehind.NUMBER)

    private fun behind(scope: TestScope, work: suspend () -> Unit = { }) = WorkBehind(phone, scope.backgroundScope, work)

    @Test
    fun `Android 11 knows no expedited job and is asked for a common one`() = runTest {
        onAndroid(Build.VERSION_CODES.R) { behind(this).ask(BehindWork.Coach) }

        val asked = checkNotNull(asked())
        assertEquals(listOf(JobInfo.NETWORK_TYPE_ANY, false), listOf(asked.networkType, asked.isExpedited))
    }

    @Test
    fun `a job that has not begun goes with its work, and one that is under way ends once with it`() = runTest {
        val isDone = CompletableDeferred<Unit>()
        val behind = behind(this) { isDone.await() }
        behind.ask(BehindWork.Coach)
        behind.letGo(BehindWork.Coach)
        assertEquals(null, asked())

        var finished = 0
        behind.begin { finished += 1 }
        behind.ask(BehindWork.Coach)
        assertEquals(null, asked())

        isDone.complete(Unit)
        behind.letGo(BehindWork.Coach)
        runCurrent()
        assertEquals(1, finished)
        assertEquals(false, behind.halt())
        behind.ask(BehindWork.Coach)
        assertEquals(true, checkNotNull(asked()).isExpedited)
    }

    @Test
    fun `a job that has not begun stays for as long as either of two works wants it, however often one lets go`() = runTest {
        val behind = behind(this)
        behind.ask(BehindWork.Coach)
        behind.ask(BehindWork.Talk)

        behind.letGo(BehindWork.Coach)
        behind.letGo(BehindWork.Coach)
        assertEquals(WorkBehind.NUMBER, asked()?.id)

        behind.letGo(BehindWork.Talk)
        assertEquals(null, asked())
    }

    @Test
    fun `a job that is under way serves for a second work until that one lets go too`() = runTest {
        val isDone = CompletableDeferred<Unit>()
        val behind = behind(this) { isDone.await() }
        var finished = 0
        behind.ask(BehindWork.Talk)
        behind.begin { finished += 1 }
        behind.ask(BehindWork.Coach)

        isDone.complete(Unit)
        behind.letGo(BehindWork.Talk)
        runCurrent()
        assertEquals(0, finished)

        behind.letGo(BehindWork.Coach)
        runCurrent()
        assertEquals(1, finished)
    }

    @Test
    fun `a job that Android takes back is wanted again, and never says that it is finished`() = runTest {
        val isDone = CompletableDeferred<Unit>()
        val behind = behind(this) { isDone.await() }
        var finished = 0
        behind.begin { finished += 1 }
        runCurrent()
        assertEquals(true, behind.halt())

        isDone.complete(Unit)
        runCurrent()
        assertEquals(0, finished)

        behind.begin { finished += 1 }
        runCurrent()
        assertEquals(1, finished)
    }
}
