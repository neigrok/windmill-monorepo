package works.windmill.app

import works.windmill.gym.log.LogEnd
import works.windmill.gym.nottaken.NotTakenAct
import works.windmill.gym.nottaken.NotTakenStore

// The workouts that the account has not taken, over the newest moment of the gym. One that was sent or given up is there no
// more, even where part of it comes back refused once again: that is another refusal.
class NotTakenKeeper(private val newest: NewestGym) : NotTakenStore {
    override suspend fun perform(workout: String, act: NotTakenAct): LogEnd {
        val end = newest.write({ it.notTaken.perform(workout, act) }) { _, now -> now.notTaken.workouts.none { it.id == workout } }

        return outcome(end)
    }
}
