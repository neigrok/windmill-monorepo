package works.windmill.gym.routines

import kotlinx.serialization.Serializable

// A routine as its editor holds it, over the one that was opened, and the movements changed beside it. Nothing of it is kept
// before Save.
@Serializable
data class RoutineDraft(
    val id: String,
    val opened: Routine?,
    val name: String = opened?.name.orEmpty(),
    val lines: List<PlanLine> = opened?.lines.orEmpty(),
    val changes: Map<String, MovementChange> = emptyMap(),
) {
    val isNew get() = opened == null

    val isChanged get() = name != opened?.name.orEmpty() || lines != opened?.lines.orEmpty() || changes.isNotEmpty()

    val save get() = RoutineSave(opened, id, name, lines, changes.values.toList())

    fun holds(movement: String) = lines.any { it.movement == movement }

    // The movement as it will be once the routine is kept.
    fun movement(id: String, program: Program): Movement? = changes[id]?.movement ?: program.movement(id)

    fun withLineMoved(from: Int, to: Int): RoutineDraft {
        val moved = lines.toMutableList()
        moved.add(to, moved.removeAt(from))
        return copy(lines = moved)
    }

    // What was changed of its movement goes with the last line that names it.
    fun withoutLine(at: Int): RoutineDraft {
        val removed = lines[at].movement
        val left = lines.filterIndexed { index, _ -> index != at }
        return copy(lines = left, changes = if (left.any { it.movement == removed }) changes else changes - removed)
    }

    // The line in the place it was opened from, or at the end.
    fun with(form: MovementDraft): RoutineDraft {
        val changed = form.change
        return copy(
            lines = if (form.line == null) lines + form.plan else lines.mapIndexed { at, line -> if (at == form.line) form.plan else line },
            changes = if (changed == null) changes - form.id else changes + (form.id to changed),
        )
    }
}

// A movement and its targets as the form holds them. `before` is the movement as the editor has it already, `kept` as the
// store does, and `line` its place in the routine, none while it is being added.
@Serializable
data class MovementDraft(
    val before: Movement,
    val kept: Movement?,
    val line: Int?,
    val opened: PlanLine,
    val name: String = before.name,
    val equipment: Equipment = before.equipment,
    val isPair: Boolean = before.isPair,
    val targets: TargetsDraft = TargetsDraft(opened.sets),
    val restSeconds: Int? = opened.restSeconds,
) {
    val id get() = before.id
    val isNew get() = kept == null
    val isAdding get() = line == null
    val isChanged get() = movement != before || plan != opened

    val movement get() = before.copy(name = name, equipment = equipment, isPair = isPair)
    val plan get() = PlanLine(id, targets.sets, restSeconds)
    val change get() = MovementChange(kept, movement).takeIf { it.movement != kept }
}

// What a movement aims at. A count that shrinks leaves its rows where they are, so one that grows again finds them. While the
// sets are alike each of them has the first one's target.
@Serializable
data class TargetsDraft(val rows: List<SetTarget>, val count: Int, val areVaried: Boolean) {
    constructor(sets: List<SetTarget>) : this(sets, sets.size, areVaried = sets.distinct().size > 1)

    val isOpen get() = count == 0
    val sets get() = rows.take(count)
    val shared get() = rows.firstOrNull() ?: SetTarget()

    // A new row is like the last one there was. More than `most` are counted, to be refused, and get no rows.
    fun withCount(next: Int, most: Int): TargetsDraft {
        val missing = minOf(next, most) - rows.size
        val grown = rows + List(maxOf(missing, 0)) { rows.lastOrNull() ?: SetTarget() }
        return copy(rows = grown, count = next)
    }

    fun withShared(target: SetTarget) = copy(rows = rows.map { target })

    fun withRow(at: Int, target: SetTarget) = copy(rows = rows.mapIndexed { index, row -> if (index == at) target else row })

    fun varied(varied: Boolean) = if (varied) copy(areVaried = true) else withShared(shared).copy(areVaried = false)
}
