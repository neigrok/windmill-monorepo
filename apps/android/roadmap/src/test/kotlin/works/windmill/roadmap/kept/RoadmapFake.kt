package works.windmill.roadmap.kept

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import kotlinx.coroutines.CompletableDeferred

// A step that waits for those of `after`, all of which stand before it in the list.
data class FakeStep(
    val id: String,
    val title: String? = id,
    val description: String = "",
    val hue: Hue = Hue.Terracotta,
    val after: Set<String> = emptySet(),
    val doneAt: Instant? = null,
    val opens: OpenedRoadmap? = null,
    // Where it stands on the Graph, across and down, and where its name does.
    val seat: Pair<Float, Float>? = null,
    val nameAt: NameSide = NameSide.Below,
)

data class FakeRoadmap(val id: String, val title: String?, val steps: List<FakeStep>, val isRead: Boolean = true)

data class FakePlan(
    override val title: String?,
    val planned: List<PlannedStep>,
    override val branches: Int = 0,
    override val done: Int = 0,
    override val notes: Int = 0,
) : Plan {
    override val steps = Listed(planned)

    override fun named(title: String) = this
}

class Listed<T>(private val items: List<T>, private val onAsked: () -> Unit = {}) : Rows<T> {
    override val count get() = items.size

    override fun window(first: Int, size: Int): List<T> {
        onAsked()
        return items.drop(first).take(size)
    }
}

// Roadmaps in memory. Whatever changes them gives the room a new moment, as the store on a phone does.
class RoadmapFake(roadmaps: List<FakeRoadmap>, setAside: Int = 0) : RoadmapStore {
    var moment by mutableStateOf(Moment(roadmaps, setAside))
        private set

    // How many windows of rows the room has asked for.
    var windows = 0

    // What the next acts come to, where it is not that they are done.
    var refusal: Refusal? = null
    var writes = true

    // An act waits for this, so that a test can look at the room meanwhile.
    var held: CompletableDeferred<Unit>? = null

    val remembered = mutableListOf<String>()
    var refreshes = 0
    val plans = mutableMapOf<String, FakePlan>()
    val deletions = mutableMapOf<String, Deletion>()

    private var made = 0
    private val now = Instant.parse("2030-01-31T12:00:00Z")

    override val limits = Limits(stepTitle = 60, description = 200, roadmapTitle = 40)

    override suspend fun newRoadmapId() = "roadmap ${++made}"

    override suspend fun newStepId(roadmap: String) = "step ${++made}"

    override suspend fun remember(roadmap: String) {
        remembered += roadmap
    }

    // Its list is never behind.
    override suspend fun refreshList() {
        refreshes++
    }

    // What another device has done, which a sync brings.
    fun change(roadmap: String, change: (List<FakeStep>) -> List<FakeStep>) {
        moment = Moment(moment.roadmaps.map { if (it.id == roadmap) it.copy(steps = change(it.steps)) else it }, moment.setAside)
    }

    fun change(change: (List<FakeRoadmap>) -> List<FakeRoadmap>) {
        moment = Moment(change(moment.roadmaps), moment.setAside)
    }

    fun steps(roadmap: String) = moment.roadmaps.single { it.id == roadmap }.steps

    private suspend fun <T> act(write: () -> T): Ended<T> {
        held?.await()
        refusal?.let { return Ended.Refused(it) }
        return if (writes) Ended.Made(write()) else Ended.NotWritten
    }

    override suspend fun mark(roadmap: String, step: String, isDone: Boolean) = act {
        val before = open(roadmap).locked.map { it.id }
        change(roadmap) { steps -> steps.map { if (it.id == step) it.copy(doneAt = now.takeIf { isDone }) else it } }
        before.toSet() - open(roadmap).locked.map { it.id }.toSet()
    }

    override suspend fun create(step: NewStep) = act {
        change(step.roadmap) { steps ->
            if (steps.any { it.id == step.id }) return@change steps
            steps + FakeStep(step.id, step.title, step.description, after = setOfNotNull(step.after))
        }
    }

    override suspend fun recolour(roadmap: String, chosen: Chosen, hue: Hue) = act {
        val steps = (chosen as FakeChosen).steps.map { it.id }
        change(roadmap) { all -> all.map { if (it.id in steps) it.copy(hue = hue) else it } }
    }

    override suspend fun deletionOfStep(roadmap: String, step: String) = act<Deletion> {
        deletions[step] ?: Deletion.OfStep(roadmap, step, open(roadmap).step(step).title, Belongings(), openers = null, losesWords = false)
    }

    override suspend fun deletionOfSteps(roadmap: String, chosen: Chosen) = act<Deletion> {
        Deletion.OfSteps(roadmap, chosen, roadmaps = 0, owned = null, losesWords = false)
    }

    override suspend fun deletionOfRoadmap(roadmap: String) = act {
        Deletion.OfRoadmap(roadmap, moment.roadmaps.single { it.id == roadmap }.title, openers = null, losesWords = false)
    }

    override suspend fun delete(deletion: Deletion) = act {
        when (deletion) {
            is Deletion.OfStep -> change(deletion.roadmap) { steps -> steps.filter { it.id != deletion.step } }
            is Deletion.OfSteps -> {
                val gone = (deletion.chosen as FakeChosen).steps.map { it.id }.toSet()
                change(deletion.roadmap) { steps -> steps.filter { it.id !in gone } }
            }
            is Deletion.OfRoadmap -> change { roadmaps -> roadmaps.filter { it.id != deletion.roadmap } }
        }
    }

    override suspend fun create(roadmap: NewRoadmap) = act {
        val planned = (roadmap.plan as FakePlan?)?.planned
        val steps = planned?.mapIndexed { at, step -> FakeStep("${roadmap.id}, $at", step.title, hue = step.hue) }

        change { roadmaps ->
            listOf(FakeRoadmap(roadmap.id, roadmap.title, steps ?: listOf(FakeStep("${roadmap.id}, 0", roadmap.title)))) + roadmaps
        }
    }

    override suspend fun rename(roadmap: String, title: String) = act {
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.copy(title = title) else it } }
    }

    override suspend fun readPlan(text: String, into: String?): Plan? = plans[text]

    override suspend fun add(plan: Plan, roadmap: String) = act {
        val added = (plan as FakePlan).planned.mapIndexed { at, step -> FakeStep("added $at", step.title, hue = step.hue) }
        change(roadmap) { it + added }
        added.map { it.id }
    }

    private fun open(roadmap: String) = Opened(moment.roadmaps.single { it.id == roadmap })

    inner class Moment(val roadmaps: List<FakeRoadmap>, override val setAside: Int) : Roadmaps {
        override val listed = roadmaps.map { roadmap ->
            val counts = Counts(roadmap.steps.count { it.doneAt != null }, roadmap.steps.size)
            Listing(roadmap.id, roadmap.title, counts.takeIf { roadmap.isRead })
        }
        override val first = roadmaps.firstOrNull()?.id

        override fun find(words: String) = listed.filter { it.title.orEmpty().contains(words, ignoreCase = true) }

        override suspend fun open(roadmap: String): Opening {
            val kept = roadmaps.find { it.id == roadmap } ?: return Opening.Gone
            return if (kept.isRead) Opening.Read(Opened(kept)) else Opening.Unread
        }
    }

    inner class Opened(private val roadmap: FakeRoadmap) : OpenRoadmap {
        private val names = mapOf(Hue.Olive to "Learn", Hue.Terracotta to "Build", Hue.Gold to "Milestone")
        private val byId = roadmap.steps.associateBy { it.id }
        private val followers = roadmap.steps.flatMap { step -> step.after.map { it to step } }.groupBy({ it.first }, { it.second })

        // How many steps in a row are to be done before each.
        private val toGo = mutableMapOf<String, Int>().apply {
            for (step in roadmap.steps) {
                this[step.id] = step.after.mapNotNull(byId::get).filter { it.doneAt == null }.maxOfOrNull { getValue(it.id) + 1 } ?: 0
            }
        }

        val locked = roadmap.steps.filter { it.doneAt == null && toGo.getValue(it.id) > 0 }.sortedBy { toGo.getValue(it.id) }

        override val id = roadmap.id
        override val title = roadmap.title
        override val counts = Counts(roadmap.steps.count { it.doneAt != null }, roadmap.steps.size)
        override val kinds = Hue.entries.map(::kind)
        override val kindsInUse = kinds.filter { kind -> roadmap.steps.any { it.hue == kind.hue } }
        override val takesSteps = roadmap.steps.size < 5_000

        fun step(id: String) = byId.getValue(id)

        private fun kind(hue: Hue) = Kind(hue, names[hue])

        private fun row(step: FakeStep, words: String): StepRow {
            val at = step.description.indexOf(words, ignoreCase = true)
            val isNamed = step.title.orEmpty().contains(words, ignoreCase = true)
            val unlocks = followers[step.id].orEmpty().filter { it.doneAt == null }

            return StepRow(
                step.id,
                step.title,
                kind(step.hue),
                found = if (isNamed || at < 0) null else Excerpt(step.description, at until at + words.length),
                unlocks = if (unlocks.isEmpty()) null else Unlocks(unlocks.first().title, unlocks.size - 1),
                opens = step.opens,
                toGo = toGo.getValue(step.id).takeIf { it > 0 },
                doneAt = step.doneAt,
                canBeDeleted = roadmap.steps.size > 1,
            )
        }

        override suspend fun board(query: BoardQuery): Board {
            val found = roadmap.steps.filter { step ->
                val said = step.title.orEmpty() + "\n" + step.description
                (query.kinds.isEmpty() || step.hue in query.kinds) && said.contains(query.words, ignoreCase = true)
            }.map { it.id }.toSet()

            fun group(steps: List<FakeStep>) = Group(steps.filter { it.id in found }, query.words)
            return FakeBoard(
                group(roadmap.steps.filter { it.doneAt == null && toGo.getValue(it.id) == 0 }),
                group(locked),
                group(roadmap.steps.filter { it.doneAt != null }.sortedByDescending { it.doneAt }),
                hidesRevealed = query.revealed != null && query.revealed in byId && query.revealed !in found,
            )
        }

        // A step stands under those it waits for, beside the others that do.
        override suspend fun graph(earlier: Graph?): Graph {
            val rows = roadmap.steps.map { row(it, words = "") }
            val states = roadmap.steps.map { step ->
                when {
                    step.doneAt != null -> StepState.Done
                    toGo.getValue(step.id) > 0 -> StepState.Locked
                    else -> StepState.UpNext
                }
            }
            val last = earlier as FakeGraph?
            val shape = roadmap.steps.map { it.id to it.after }
            val sides = roadmap.steps.map { it.nameAt }

            return FakeGraph(shape, rows, states, sides, if (last?.shape == shape) last.seats else fakeSeats(roadmap.steps))
        }

        override suspend fun landing(after: String?): Landing {
            val step = after?.let(byId::get) ?: return Landing(StepState.UpNext, Hue.Terracotta)
            if (step.doneAt != null) return Landing(StepState.UpNext, step.hue)
            return Landing(StepState.Locked, step.hue, waitsFor = 1, needs = step.title)
        }

        private inner class Group(val steps: List<FakeStep>, private val words: String) : Steps {
            override val count = steps.size

            override fun window(first: Int, size: Int): List<StepRow> {
                windows++
                return steps.drop(first).take(size).map { row(it, words) }
            }

            override fun place(step: String) = steps.indexOfFirst { it.id == step }.takeIf { it >= 0 }
        }

        private inner class FakeBoard(
            override val upNext: Group,
            override val locked: Group,
            override val done: Group,
            override val hidesRevealed: Boolean,
        ) : Board {
            override fun chosen(choice: Choice): Chosen {
                val all = upNext.steps + locked.steps + done.steps
                val steps = all.filter { choice.holds(it.id) }
                return FakeChosen(steps, isEverything = steps.size == all.size, steps.map { it.hue }.distinct().map(::kind))
            }
        }
    }
}

class FakeChosen(val steps: List<FakeStep>, override val isEverything: Boolean, worn: List<Kind>) : Chosen {
    override val count = steps.size
    override val kind = worn.singleOrNull()
    override val kinds = worn.size
}
