package works.windmill.app.behind

import android.app.job.JobParameters
import android.app.job.JobService
import works.windmill.app.WindmillApplication

// Android's hand on the work that goes on while nobody looks. Both calls come on the main thread and are answered at once.
class BehindService : JobService() {
    private val behind get() = (application as WindmillApplication).behind

    override fun onStartJob(parameters: JobParameters): Boolean {
        behind.begin(finished = { jobFinished(parameters, false) })
        return true
    }

    override fun onStopJob(parameters: JobParameters) = behind.halt()
}
