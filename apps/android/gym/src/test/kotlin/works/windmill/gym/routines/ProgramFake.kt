package works.windmill.gym.routines

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate

// A program in memory, with limits that are easy to reach.
class ProgramFake(
    routines: List<Routine>,
    private val foremost: List<String> = emptyList(),
    private var isWhole: Boolean = true,
    private val lastTrained: Map<String, LastTrained> = emptyMap(),
    private val trainings: Map<String, List<Training>> = emptyMap(),
    private val lastSets: Map<String, LastSet> = emptyMap(),
    isLogRead: Boolean = true,
) : ProgramStore {
    // The first of a gym tells of its log only when a routine was trained last.
    var isLogRead = isLogRead
        set(value) {
            field = value
            program = Shown(program.routines, program.movements)
        }

    val squat = Movement("back-squat", "Back Squat", Equipment.Barbell)
    val press = Movement("dumbbell-press", "Dumbbell Press", Equipment.Dumbbell)
    val chinUp = Movement("chin-up", "Chin-up", Equipment.Bodyweight, formerNames = listOf("Pull-up underhand"))
    val curl = Movement("leg-curl", "Leg Curl", Equipment.Machine)

    var program by mutableStateOf<Program>(Shown(routines, listOf(squat, chinUp, press, curl)))
        private set

    val saves = mutableListOf<RoutineSave>()
    var answers: Kept = Kept.Made
    var deletes = true

    private var made = 0

    override val limits = Limits(nameLength = 20, movements = 5, sets = 20, reps = 100, loadKg = 2000, loadDecimals = 2)

    override fun nameFault(typed: String, before: String?) = when {
        typed == before -> null
        typed.isBlank() -> NameFault.Missing
        typed.trim().length > limits.nameLength -> NameFault.TooLong
        else -> null
    }

    override fun takesAssistance(equipment: Equipment, isPair: Boolean) = equipment == Equipment.Bodyweight

    // The rest of it has come.
    fun complete() {
        isWhole = true
        program = Shown(program.routines, program.movements)
    }

    override suspend fun newRoutineId() = "routine ${++made}"

    override suspend fun newMovementId() = "movement ${++made}"

    override suspend fun save(save: RoutineSave): Kept {
        saves += save
        if (answers != Kept.Made) return answers

        val kept = Routine(save.id, save.name, save.lines)
        val changed = save.movements.map { it.movement }
        program = Shown(
            program.routines.filter { it.id != save.id } + kept,
            (program.movements.filter { old -> changed.none { it.id == old.id } } + changed).sortedBy { it.name },
        )
        return Kept.Made
    }

    override suspend fun delete(routine: String): Boolean {
        if (deletes) program = Shown(program.routines.filter { it.id != routine }, program.movements)
        return deletes
    }

    private inner class Shown(override val routines: List<Routine>, override val movements: List<Movement>) : Program {
        override val isWhole = this@ProgramFake.isWhole
        override val logReach = when {
            !isLogRead -> LogReach.NotReadYet
            isWhole -> LogReach.Whole
            else -> LogReach.NotWhole
        }
        override val today: LocalDate = LocalDate.of(2026, 10, 23)
        override val foremost = if (isLogRead) this@ProgramFake.foremost.mapNotNull(::movement) else emptyList()

        override fun lastTrained(routine: String) = this@ProgramFake.lastTrained[routine] ?: LastTrained.NotKnown

        override fun trainings(routine: String) = if (isLogRead) this@ProgramFake.trainings[routine].orEmpty() else emptyList()

        override fun lastSet(movement: String) = if (isLogRead) lastSets[movement] else null

        override fun movement(id: String) = movements.find { it.id == id }

        override fun search(words: String) =
            movements.filter { movement -> (movement.formerNames + movement.name).any { it.contains(words, ignoreCase = true) } }
    }
}
