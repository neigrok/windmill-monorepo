package works.windmill.roadmap.kept

// A map whose steps stand where they say, or else in rows, each a row under the last that it waits for.
class FakeGraph(
    val shape: List<Pair<String, Set<String>>>,
    private val rows: List<StepRow>,
    private val states: List<StepState>,
    private val sides: List<NameSide>,
    override val seats: Seats,
) : Graph {
    override val openings = rows.indices.filter { rows[it].opens != null }

    override fun state(step: Int) = states[step]

    override fun hue(step: Int) = rows[step].kind.hue

    override fun place(step: String) = rows.indexOfFirst { it.id == step }.takeIf { it >= 0 }

    override fun steps(places: List<Int>) = places.map(rows::get)

    override fun framing(canvas: GraphCanvas): Framing {
        val bounds = seats.bounds
        val readable = canvas.disc / seats.disc.width
        val across = (canvas.width - canvas.left - canvas.right - 96) / (bounds.right - bounds.left).coerceAtLeast(1.0)
        val down = (canvas.height - canvas.top - canvas.bottom - 96) / (bounds.bottom - bounds.top).coerceAtLeast(1.0)
        val zoom = minOf(across, down, readable)

        return Framing(
            Camera((bounds.left + bounds.right) / 2, (bounds.top + bounds.bottom) / 2, zoom),
            readable,
            floor = zoom / 2,
            ceiling = readable * 2.5,
        )
    }

    // Each name has the side that its step says, while the steps are far enough from each other, and all of them stay.
    override suspend fun names(type: NameType) = object : Names {
        override suspend fun place(moment: NamesMoment, now: Long, last: StandingNames?) = object : StandingNames {
            override val changesAt = null
            override val names = if (moment.camera.zoom < 0.4) emptyList() else rows.indices.map { name(it, moment, type) }
        }
    }

    private fun name(step: Int, moment: NamesMoment, type: NameType): StandingName {
        val under = moment.additions.find { it.step == step }
        val before = under?.before ?: 0.0
        val lines = wrapped(rows[step].title.orEmpty(), type, before)
        val width = maxOf(type.measure(lines).max() + before, under?.underWidth ?: 0.0) + 8
        val height = type.line * lines.size + (under?.underHeight ?: 0.0)

        val disc = (if (seats.crowned[step]) seats.disc.crownedWidth else seats.disc.width) * moment.camera.zoom
        val across = (seats.across[step] - moment.camera.across) * moment.camera.zoom + moment.canvas.middleAcross
        val down = (seats.down[step] - moment.camera.down) * moment.camera.zoom + moment.canvas.middleDown
        val left = when (sides[step]) {
            NameSide.Below, NameSide.Above -> across - width / 2
            NameSide.Right -> across + disc / 2 + 8
            NameSide.Left -> across - disc / 2 - 8 - width
        }
        val top = when (sides[step]) {
            NameSide.Below -> down + disc / 2 + 8
            NameSide.Above -> down - disc / 2 - 8 - height
            NameSide.Right, NameSide.Left -> down - height / 2
        }

        return StandingName(step, lines, sides[step], left, top, width, height, waits = false)
    }

    // On two lines where one is too short for it.
    private fun wrapped(words: String, type: NameType, before: Double): List<String> {
        if (type.measure(listOf(words)).single() + before <= type.widest) return listOf(words)

        val parts = words.split(' ')
        val first = (parts.size downTo 1).first { type.measure(listOf(parts.take(it).joinToString(" "))).single() + before <= type.widest }
        return listOf(parts.take(first).joinToString(" "), parts.drop(first).joinToString(" ")).filter { it.isNotEmpty() }
    }
}

// What a proposal does to a roadmap: each step that it does not leave as it is, and each link, as it stands with the proposal.
suspend fun proposedGraph(
    roadmap: FakeRoadmap,
    steps: Map<String, Mark>,
    links: Map<Pair<String, String>, Mark> = emptyMap(),
): ProposedGraph {
    val opening = RoadmapFake(listOf(roadmap)).moment.open(roadmap.id) as Opening.Read
    val graph = checkNotNull(opening.roadmap.graph(earlier = null))
    val ids = roadmap.steps.map { it.id }
    val linked = graph.seats.from.zip(graph.seats.to) { from, to -> ids[from] to ids[to] }

    return ProposedGraph(graph, Marks(ids.map { steps[it] ?: Mark.Stays }, linked.map { links[it] ?: Mark.Stays }))
}

fun fakeSeats(steps: List<FakeStep>): Seats {
    val places = steps.withIndex().associate { (at, step) -> step.id to at }
    val depths = IntArray(steps.size)
    for ((at, step) in steps.withIndex()) depths[at] = step.after.mapNotNull(places::get).maxOfOrNull { depths[it] + 1 } ?: 0

    val taken = mutableMapOf<Int, Int>()
    val columns = steps.indices.map { at -> taken.merge(depths[at], 1, Int::plus)!! - 1 }
    val across = FloatArray(steps.size) { steps[it].seat?.first ?: ((columns[it] - (taken.getValue(depths[it]) - 1) / 2f) * 130) }
    val down = FloatArray(steps.size) { steps[it].seat?.second ?: (depths[it] * 130f) }
    val links = steps.flatMapIndexed { at, step -> step.after.mapNotNull(places::get).map { it to at } }

    return Seats(
        across,
        down,
        crowned = BooleanArray(steps.size) { steps[it].after.isEmpty() },
        from = IntArray(links.size) { links[it].first },
        to = IntArray(links.size) { links[it].second },
        bendAcross = FloatArray(links.size) { (across[links[it].first] + across[links[it].second]) / 2 },
        bendDown = FloatArray(links.size) { (down[links[it].first] + down[links[it].second]) / 2 + 10 },
        walk = IntArray(steps.size) { it },
        Bounds(across.min().toDouble(), down.min().toDouble(), across.max().toDouble(), down.max().toDouble()),
        Disc(width = 37.6f, least = 4f, crownedWidth = 58.3f, crownedLeast = 6f),
    )
}
