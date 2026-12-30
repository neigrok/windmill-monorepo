package works.windmill.app.outside

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import android.os.Bundle
import androidx.core.app.NotificationCompat
import java.time.Instant
import works.windmill.app.R
import works.windmill.design.R as Design
import works.windmill.gym.GymWay
import works.windmill.gym.R as Gym
import works.windmill.gym.outside.WorkoutCard

// The one notification there is, of the workout under way (android.md D-18). From Android 16 on it asks to be a Live Update,
// which the system grants by its form, and is an ordinary one wherever that is refused.
class WorkoutNotification(private val context: Context) {
    // The application has no system behind it yet as this is made.
    private val manager by lazy { context.getSystemService(NotificationManager::class.java) }

    // The person may have chosen for it alone what a locked phone shows.
    val isHiddenOnLockScreen: Boolean
        get() = when (manager.getNotificationChannel(CHANNEL)?.lockscreenVisibility) {
            Notification.VISIBILITY_PRIVATE, Notification.VISIBILITY_SECRET -> true
            else -> false
        }

    fun show(card: WorkoutCard, now: Instant) {
        val left = card.closesAtMs - now.toEpochMilli()
        if (left <= 0) return clear()

        keepChannel()
        manager.notify(ID, notification(card, left))
    }

    fun clear() = manager.cancel(ID)

    // It makes no sound from its first version on: once a channel exists, only the person changes how it behaves. A second
    // time it only takes its name anew, which may be in another language by now.
    private fun keepChannel() {
        val name = context.getString(Gym.string.workout)
        val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_DEFAULT).apply {
            setSound(null, null)
            enableVibration(false)
            setShowBadge(false)
        }

        manager.createNotificationChannel(channel)
    }

    private fun notification(card: WorkoutCard, left: Long): Notification {
        val open = Way.InGym(GymWay.OpenWorkout(card.workout)).tapped(context)
        val said = clocked(card, card.title)
            .setContentText(card.text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(card.details))
            .setSubText(card.routine.takeIf { it != card.title })
            .setContentIntent(open)
            .setDeleteIntent(OutsideReceiver.swiped(context, card))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            // The rule for a workout that nobody goes on with closes it then, and no process has to run for this.
            .setTimeoutAfter(left)
            .setRequestPromotedOngoing(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            // What a locked phone shows that hides what is sensitive.
            .setPublicVersion(clocked(card, card.routine).build())

        if (card.set != null) {
            said.addAction(Design.drawable.add, context.getString(Gym.string.log_set), OutsideReceiver.logSet(context, card))
        }
        said.addAction(Design.drawable.exercise, context.getString(Gym.string.open_from_outside), open)

        return said.build()
    }

    private fun clocked(card: WorkoutCard, title: String) = NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(Design.drawable.exercise)
        .setColor(context.getColor(R.color.gym_accent))
        .setCategory(NotificationCompat.CATEGORY_WORKOUT)
        .setContentTitle(title)
        .setWhen(card.sinceMs)
        .setShowWhen(true)
        .setUsesChronometer(true)
        .addExtras(ownSymbol())

    // Android 17 shows the app's icon on a card that does not ask for its symbol.
    private fun ownSymbol(): Bundle {
        val asks = Bundle()
        if (Build.VERSION.SDK_INT >= 37) asks.putBoolean(Notification.EXTRA_PREFER_SMALL_ICON, true)

        return asks
    }

    private companion object {
        const val CHANNEL = "workout"
        const val ID = 1
    }
}
