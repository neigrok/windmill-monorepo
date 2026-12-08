package works.windmill.app

import android.content.Context
import android.content.Intent
import java.io.IOException
import works.windmill.platform.telemetry.Telemetry

// Every install is presented the introduction once, at its first plain launch without the mark. The mark, `presented`,
// is the one thing the rule reads: not the account, not what the phone stores, not when the app was installed or updated.
class OnboardingLaunch(private val context: Context, private val telemetry: Telemetry) {
    // A plain launch of an unmarked install presents the introduction, and the mark is committed before this answers.
    // A launch through a door opens the door and leaves the mark as it is, so the next plain launch still presents it.
    fun presents(launch: Intent): Boolean {
        if (launch.opensADoor) return false
        return try {
            val prefs = context.getSharedPreferences(preferencesName, Context.MODE_PRIVATE)
            if (prefs.getBoolean("presented", false)) return false
            if (!prefs.edit().putBoolean("presented", true).commit()) throw IOException()
            true
        } catch (_: Exception) {
            telemetry.failure("onboarding_storage", IOException("Onboarding storage unavailable"))
            false
        }
    }

    companion object {
        const val preferencesName = "works.windmill.onboarding"
    }
}

// A launch that asks for a place in the app (a link, a shortcut, a notification) and not the launcher's plain start.
val Intent.opensADoor: Boolean
    get() = action != Intent.ACTION_MAIN || !hasCategory(Intent.CATEGORY_LAUNCHER) || data != null
