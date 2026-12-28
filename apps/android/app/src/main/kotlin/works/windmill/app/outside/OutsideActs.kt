package works.windmill.app.outside

import works.windmill.app.GymKeeper
import works.windmill.app.LoggedOutside
import works.windmill.gym.outside.WorkoutCard

// What a person does to their workout from the notification or the tile, with the rack out of sight.
class OutsideActs(private val gym: GymKeeper, private val outside: Outside, private val notice: NoticeKeeper) {
    // Logs what the card showed and nothing else. The set is written before anything outside the app changes.
    suspend fun log(card: WorkoutCard) {
        val set = card.set ?: return

        when (gym.logOutside(card.workout, set)) {
            LoggedOutside.Logged -> Unit
            // That workout is over, and what is so now is shown.
            LoggedOutside.Over -> outside.redraw()
            LoggedOutside.Changed -> outside.say((outside.card ?: card).changedMeanwhile(outside.words))
            LoggedOutside.NotWritten -> outside.say((outside.card ?: card).notWritten(outside.words))
        }
    }

    suspend fun swipedAway(workout: String) = notice.switchedOffIn(workout)
}
