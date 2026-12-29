package works.windmill.app.outside

import android.app.KeyguardManager
import android.content.ComponentName
import android.content.Context
import android.content.res.Resources
import android.provider.Settings
import android.service.quicksettings.TileService
import java.time.Instant
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.app.GymMoment
import works.windmill.app.GymOutside
import works.windmill.gym.outside.WorkoutCard
import works.windmill.gym.outside.WorkoutTileFace
import works.windmill.gym.outside.card
import works.windmill.gym.outside.workoutTileFace
import works.windmill.gym.routines.ProgramRules

// The gym outside the app: the workout's notification, the tile and the shortcut, each as the newest gym has it.
class Outside(
    private val context: Context,
    private val rules: ProgramRules,
    private val notice: NoticeKeeper,
    private val now: () -> Instant,
) : GymOutside {
    private val notification = WorkoutNotification(context)
    private val shortcut = GymShortcut(context)
    private val drawing = Mutex()
    private var gym: GymMoment? = null
    private var shownFace: WorkoutTileFace? = null

    val words: Resources get() = context.resources

    // The workout under way, none where none is or nobody can say.
    val card: WorkoutCard? get() = gym?.workout?.open?.card(words, rules.limits.loadDecimals)

    // None until the gym is read.
    val tileFace: WorkoutTileFace?
        get() = gym?.let { workoutTileFace(it.workout.open, hidesSets, words, rules.limits.loadDecimals) }

    // Whether a locked phone keeps to itself what a person lifts. Android tells an app only a part of it, and where it does
    // not the phone counts as one that does.
    val hidesSets: Boolean
        get() {
            if (!context.getSystemService(KeyguardManager::class.java).isDeviceSecure) return false
            if (notification.isHiddenOnLockScreen) return true

            return !isOn("lock_screen_show_notifications") || !isOn("lock_screen_allow_private_notifications")
        }

    // Where nobody can say whether a workout is under way, what is shown stays.
    override suspend fun show(gym: GymMoment) = drawing.withLock {
        if (!gym.workout.isRead) return@withLock

        notice.read()
        this.gym = gym

        val card = card
        when {
            card == null -> notification.clear()
            !notice.isOffIn(card.workout) -> notification.show(card, now())
        }

        val face = tileFace
        if (face != shownFace) TileService.requestListeningState(context, ComponentName(context, WorkoutTile::class.java))
        shownFace = face

        shortcut.show(gym.workout.open, gym.routineAtHand)
    }

    // Its person leaves. Nothing of theirs is shown until a gym is read again.
    suspend fun clear() = drawing.withLock {
        gym = null
        notification.clear()
        shortcut.show(open = null, routine = null)

        if (shownFace != null) TileService.requestListeningState(context, ComponentName(context, WorkoutTile::class.java))
        shownFace = null
    }

    // The phone speaks another language, or its person wants the notification again.
    suspend fun redraw() {
        gym?.let { show(it) }
    }

    // In the place of the notification, until the gym is read again.
    suspend fun say(card: WorkoutCard) = drawing.withLock {
        notice.read()
        if (!notice.isOffIn(card.workout)) notification.show(card, now())
    }

    private fun isOn(setting: String) = try {
        Settings.Secure.getInt(context.contentResolver, setting, 0) == 1
    } catch (_: SecurityException) {
        false
    }
}
