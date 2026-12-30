package works.windmill.app.outside

import android.content.Context
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import works.windmill.app.R
import works.windmill.gym.GymWay
import works.windmill.gym.R as Gym
import works.windmill.gym.routines.Routine
import works.windmill.gym.workout.Workout

// The gym's place in the launcher's menu, under Write tonight: the workout under way, or the routine that comes next to
// hand.
class GymShortcut(private val context: Context) {
    private data class Face(val label: String, val icon: Int, val way: GymWay)

    private var shown: Face? = null

    fun show(open: Workout?, routine: Routine?) {
        val face = when {
            open != null -> Face(context.getString(Gym.string.open_workout), R.drawable.shortcut_workout, GymWay.OpenWorkout(open.id))
            routine != null ->
                Face(context.getString(Gym.string.start_named, routine.name), R.drawable.shortcut_start, GymWay.Start(routine.id))
            else -> null
        }
        if (face != null && face == shown) return

        val manager = context.getSystemService(ShortcutManager::class.java)
        val made = face?.let {
            ShortcutInfo.Builder(context, ID)
                .setShortLabel(it.label)
                .setIcon(Icon.createWithResource(context, it.icon))
                .setIntent(Way.InGym(it.way).intent(context))
                .build()
        }

        // The system takes only so many from an app that is not in sight. Then it is offered again after the next read.
        if (manager.setDynamicShortcuts(listOfNotNull(made))) shown = face
    }

    private companion object {
        const val ID = "gym"
    }
}
