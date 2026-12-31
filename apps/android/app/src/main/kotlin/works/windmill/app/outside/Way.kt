package works.windmill.app.outside

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import works.windmill.gym.GymWay
import works.windmill.shell.Room

// What a person asked for as they opened the app from outside it. It is followed once.
@Serializable
sealed interface Way {
    // By what the app itself shows outside, and what the system follows when a person taps that.
    @Serializable
    sealed interface IntoRoom : Way {
        val room: Room

        fun intent(context: Context): Intent {
            val door = Intent().setComponent(ComponentName(context.packageName, DOOR)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

            return when (this) {
                WriteTonight -> door.setAction(WRITE_TONIGHT)
                is InGym -> when (way) {
                    is GymWay.OpenWorkout -> door.setAction(OPEN_WORKOUT).putExtra(ID, way.workout)
                    is GymWay.Start -> door.setAction(START_ROUTINE).putExtra(ID, way.routine)
                    GymWay.Routines -> door.setAction(ROUTINES)
                }
            }
        }

        fun tapped(context: Context): PendingIntent = PendingIntent.getActivity(
            context,
            0,
            intent(context),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    @Serializable
    @SerialName("write")
    data object WriteTonight : IntoRoom {
        override val room get() = Room.Journal
    }

    @Serializable
    @SerialName("gym")
    data class InGym(val way: GymWay) : IntoRoom {
        override val room get() = Room.Gym
    }

    // By a link to the site, in another app or in this one. Any app can send any address.
    @Serializable
    @SerialName("link")
    data class ByLink(val address: String, val isFromOtherApp: Boolean) : Way

    companion object {
        // A name of the one activity that no other app can call it by, so nobody else starts a workout with it.
        private const val DOOR = "works.windmill.app.FromOutside"

        // The first is written in xml/shortcuts.xml too.
        private const val WRITE_TONIGHT = "works.windmill.app.WRITE_TONIGHT"
        private const val OPEN_WORKOUT = "works.windmill.app.OPEN_WORKOUT"
        private const val START_ROUTINE = "works.windmill.app.START_ROUTINE"
        private const val ROUTINES = "works.windmill.app.ROUTINES"
        private const val ID = "id"
        private const val KEPT = "way"

        // As the system names this app where it says who sent an intent.
        private const val OURSELVES = "android-app://works.windmill.app"

        // Which the walk to Apple's page hears of by itself.
        private const val APPLES_WAY_BACK = "/signin/apple"

        // The system gives an app that is opened from the list of the last ones the intent it was once started with. A link whose
        // sender it does not name came from another app.
        fun asked(intent: Intent, sender: Uri?): Way? {
            if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return null
            if (intent.action == Intent.ACTION_VIEW) {
                val address = intent.data?.takeIf { it.path != APPLES_WAY_BACK } ?: return null
                return ByLink("$address", isFromOtherApp = sender?.toString() != OURSELVES)
            }
            if (intent.component?.className != DOOR) return null

            return when (intent.action) {
                WRITE_TONIGHT -> WriteTonight
                OPEN_WORKOUT -> intent.getStringExtra(ID)?.let { InGym(GymWay.OpenWorkout(it)) }
                START_ROUTINE -> intent.getStringExtra(ID)?.let { InGym(GymWay.Start(it)) }
                ROUTINES -> InGym(GymWay.Routines)
                else -> null
            }
        }

        // One that is not followed yet as the activity is made anew goes with it. An older version of the app may have kept one
        // that is gone, which is not followed.
        fun kept(state: Bundle): Way? {
            val kept = state.getBundle(KEPT) ?: return null

            return try {
                decodeFromSavedState(serializer(), kept)
            } catch (_: IllegalArgumentException) {
                null
            }
        }

        fun keep(way: Way, state: Bundle) = state.putBundle(KEPT, encodeToSavedState(serializer(), way))
    }
}
