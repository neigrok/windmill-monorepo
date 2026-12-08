package works.windmill.app

import android.content.Context
import android.content.Intent
import java.io.IOException
import works.windmill.platform.telemetry.Telemetry

// A plain launch without the `presented` mark, the one thing the rule reads, presents the introduction; a door that closes it clears the mark.
class OnboardingLaunch(private val context: Context, private val telemetry: Telemetry) {
    // The mark is committed before a plain launch is answered; a launch through a door reads and writes nothing, so the next plain launch still presents.
    fun presents(launch: Intent): Boolean {
        if (launch.opensADoor) return false
        return try {
            val prefs = context.getSharedPreferences(preferencesName, Context.MODE_PRIVATE)
            if (prefs.getBoolean("presented", false)) return false
            if (!prefs.edit().putBoolean("presented", true).commit()) throw OnboardingMarkUnsaved()
            true
        } catch (error: Exception) {
            telemetry.failure("onboarding_storage", error)
            false
        }
    }

    // The introduction a door closed is still owed: without the mark the next plain launch presents it again.
    fun closedByADoor() {
        try {
            val prefs = context.getSharedPreferences(preferencesName, Context.MODE_PRIVATE)
            if (!prefs.edit().remove("presented").commit()) throw OnboardingMarkUnsaved()
        } catch (error: Exception) {
            telemetry.failure("onboarding_storage", error)
        }
    }

    companion object {
        const val preferencesName = "works.windmill.onboarding"
    }
}

class OnboardingMarkUnsaved : IOException()

// Any launch but the launcher's plain start: the workout notification's, the quick-settings tile's or an intent that names the activity.
val Intent.opensADoor: Boolean
    get() = action != Intent.ACTION_MAIN || !hasCategory(Intent.CATEGORY_LAUNCHER) || data != null
