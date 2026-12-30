package works.windmill.gym

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Where a person asked to be from outside the app. It leads there once.
@Serializable
sealed interface GymWay {
    // The workout that is under way. One that is over by now leads to the room and no further.
    @Serializable
    @SerialName("workout")
    data class OpenWorkout(val workout: String) : GymWay

    // Where another workout is under way that one is opened.
    @Serializable
    @SerialName("start")
    data class Start(val routine: String) : GymWay

    @Serializable
    @SerialName("routines")
    data object Routines : GymWay
}
