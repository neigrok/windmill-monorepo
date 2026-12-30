package works.windmill.app.outside

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.coroutines.launch
import works.windmill.app.WindmillApplication
import works.windmill.gym.outside.WorkoutCard

// What a person does to the notification itself. The system starts the process for it where there is none.
class OutsideReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as WindmillApplication
        val card = intent.getBundleExtra(CARD)?.let { decodeFromSavedState(WorkoutCard.serializer(), it) } ?: return
        val acts = app.outsideActs
        val answer = goAsync()

        app.scope.launch {
            try {
                when (intent.action) {
                    LOG_SET -> acts.log(card)
                    SWIPED -> acts.swipedAway(card.workout)
                }
            } finally {
                answer.finish()
            }
        }
    }

    companion object {
        private const val LOG_SET = "works.windmill.app.LOG_SET"
        private const val SWIPED = "works.windmill.app.SWIPED"
        private const val CARD = "card"

        // Named by its set, so that a tap on an older card never carries the numbers of a newer one.
        fun logSet(context: Context, card: WorkoutCard): PendingIntent {
            val set = card.set
            val lift = set?.lift
            val name = listOf(card.workout, set?.movement, set?.number, lift?.loadKg, lift?.reps).joinToString("/")

            return tapped(context, LOG_SET, name, card)
        }

        fun swiped(context: Context, card: WorkoutCard) = tapped(context, SWIPED, card.workout, card)

        private fun tapped(context: Context, action: String, name: String, card: WorkoutCard): PendingIntent {
            val written: Bundle = encodeToSavedState(WorkoutCard.serializer(), card)
            val intent = Intent(context, OutsideReceiver::class.java)
                .setAction(action)
                .setData(Uri.fromParts("windmill", name, null))
                // A person waits for it.
                .addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
                .putExtra(CARD, written)

            return PendingIntent.getBroadcast(
                context,
                0,
                intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }
    }
}
