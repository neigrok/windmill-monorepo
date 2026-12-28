package works.windmill.gym.coach.proposal

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import kotlinx.coroutines.runBlocking
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.coach.Coach
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.coach.ComesTo
import works.windmill.gym.coach.ConversationRow
import works.windmill.gym.coach.Made
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.TalkFake
import works.windmill.gym.coach.TalksFake
import works.windmill.gym.coach.answer
import works.windmill.gym.coach.question
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts

// The gym with a conversation, "Big talk", that made these proposals. What a connected tool proposed stands in none.
class ProposalRig(proposals: List<Proposal>, tools: List<Proposal> = emptyList(), private val isTraining: Boolean = false) {
    private val legs = Routine("legs", "Legs", listOf(PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }), PlanLine("leg-curl")))
    private val arms = Routine("arms", "Arms", listOf(PlanLine("dumbbell-press"), PlanLine("chin-up")))
    private val program = ProgramFake(listOf(legs, arms))
    private val rack = WorkoutFake(program)

    private val said = answer("a1", "This would suit you.", "2030-06-15T10:00:10", made = proposals.map(Made::OfProposal))
    private val talk = TalkFake("Big talk", listOf(question("q1", "Can it get heavier?", "2030-06-15T10:00:00"), said))
    private val row = ConversationRow("big", "Big talk", said.at, ComesTo.Words)

    val talks = TalksFake(listOf(row), mapOf("big" to talk)).also { it.propose(tools + proposals) }

    @Composable
    fun Room() {
        val scope = rememberCoroutineScope()
        remember { if (isTraining) runBlocking { rack.start("legs") } }
        val work = remember { ProgramWork(program, scope) }
        val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
        val coach = Coach(talks.talks, remember { CoachWork(talks, scope) })

        WindmillTheme(Palette.Gym) {
            GymRoom(
                menu = { IconButton(Design.drawable.exercise, "Gym", {}) },
                Gym(program.program, work, workouts, coach = coach),
                hasCoach = true,
            )
        }
    }
}
