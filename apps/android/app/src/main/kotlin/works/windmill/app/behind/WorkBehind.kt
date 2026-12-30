package works.windmill.app.behind

import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.os.Build
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

// What may go on while nobody looks.
enum class BehindWork { Coach, Talk }

// The one job by which Android lets this process go on, or starts it again, while nobody looks. It is asked for as the work begins and not as the person leaves: from then on it is under way, and Android has nothing to decide in the moment of leaving.
class WorkBehind(private val context: Context, private val scope: CoroutineScope, private val work: suspend () -> Unit) {
    private val scheduler by lazy { context.getSystemService(JobScheduler::class.java) }
    private val wanted = MutableStateFlow(emptySet<BehindWork>())
    private var held: Job? = null

    // One that is under way serves for this work too. Android stops a job as another is asked for under its number.
    fun ask(by: BehindWork) {
        wanted.value += by
        if (held != null) return

        val isAsked = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            scheduler.schedule(job().setExpedited(true).build()) == JobScheduler.RESULT_SUCCESS
        if (!isAsked) scheduler.schedule(job().build())
    }

    // This work has nothing to do any more. A job that is under way ends with the last one that wants it.
    fun letGo(by: BehindWork) {
        wanted.value -= by
        if (held == null && wanted.value.isEmpty()) scheduler.cancel(NUMBER)
    }

    fun begin(finished: () -> Unit) {
        held = scope.launch {
            work()
            wanted.first { it.isEmpty() }
            held = null
            finished()
        }
    }

    // Android takes the job back, and the work stands where it is. Whether the job is wanted again.
    fun halt(): Boolean {
        val halted = held ?: return false
        held = null
        halted.cancel()

        return true
    }

    private fun job() = JobInfo.Builder(NUMBER, ComponentName(context, BehindService::class.java))
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)

    companion object {
        const val NUMBER = 1
    }
}
