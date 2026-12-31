package works.windmill.gym.coach

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.runBlocking
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.ConversationRow
import works.windmill.coach.TalkFake
import works.windmill.coach.TalkWork
import works.windmill.coach.question
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.RefusedChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts

// The gym with a conversation, "Big talk", that made these proposals, unless nothing was asked yet. What a connected tool
// proposed stands in none.
class CoachRig(
    proposals: List<Proposal>,
    tools: List<Proposal> = emptyList(),
    private val isTraining: Boolean = false,
    hasRoutines: Boolean = true,
    hasTalk: Boolean = true,
    private val refused: RefusedChange? = null,
) {
    private val legs = Routine("legs", "Legs", listOf(PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }), PlanLine("leg-curl")))
    private val arms = Routine("arms", "Arms", listOf(PlanLine("dumbbell-press"), PlanLine("chin-up")))
    private val program = ProgramFake(if (hasRoutines) listOf(legs, arms) else emptyList())
    private val rack = WorkoutFake(program)

    private val said = answer("a1", "This would suit you.", "2030-06-15T10:00:10", made = proposals.map(Made::OfProposal))
    private val talk = TalkFake("Big talk", listOf(question("q1", "Can it get heavier?", "2030-06-15T10:00:00"), said))
    private val row = ConversationRow("big", "Big talk", said.at, ComesTo.Words)

    val talks = TalksFake(listOf(row).filter { hasTalk }, mapOf("big" to talk).filter { hasTalk }).also { it.propose(tools + proposals) }

    // What an account and the network give.
    var calls by mutableStateOf(CoachCalls())
    var onKeep by mutableStateOf<(() -> Unit)?>(null)

    // What the room asks with, once it is drawn.
    lateinit var asks: CoachWork
        private set

    @Composable
    fun Room() {
        val scope = rememberCoroutineScope()
        remember { if (isTraining) runBlocking { rack.start("legs") } }
        val programWork = remember { ProgramWork(program, scope) }
        val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
        val work = remember { CoachWork(talks, scope).also { asks = it } }
        val coach = Coach(talks.talks, remember { TalkWork(talks, scope) }, work, calls, onKeep)

        WindmillTheme(Palette.Gym) {
            GymRoom(
                menu = { IconButton(Design.drawable.exercise, "Gym", {}) },
                Gym(program.program, programWork, workouts, coach = coach, refused = refused),
            )
        }
    }
}
