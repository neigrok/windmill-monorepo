package works.windmill.app.syncing

import android.app.Activity
import android.app.Application
import android.os.Bundle

// Tells when the app comes to the front and when it leaves it. An activity that is made anew in its own place does neither.
class FrontWatch(private val onFront: () -> Unit, private val onBehind: () -> Unit) : Application.ActivityLifecycleCallbacks {
    private var shown = 0
    private var isInFront = false

    override fun onActivityStarted(activity: Activity) {
        shown += 1
        if (isInFront) return

        isInFront = true
        onFront()
    }

    override fun onActivityStopped(activity: Activity) {
        shown -= 1
        if (shown > 0 || activity.isChangingConfigurations) return

        isInFront = false
        onBehind()
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit

    override fun onActivityResumed(activity: Activity) = Unit

    override fun onActivityPaused(activity: Activity) = Unit

    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

    override fun onActivityDestroyed(activity: Activity) = Unit
}
