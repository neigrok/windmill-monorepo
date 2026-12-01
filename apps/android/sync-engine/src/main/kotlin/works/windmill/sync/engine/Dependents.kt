package works.windmill.sync.engine

import works.windmill.sync.core.*

internal data class DependentPart(val removed: List<Delta>, val commandGone: Boolean, val whole: Boolean, val guards: List<Guard> = emptyList()) {
    val any get() = removed.isNotEmpty() || commandGone || guards.isNotEmpty()
}
// The command an entry runs of its own, or null: a capture command is the ordinary deltas' own (§7.3 Undo of an act, Capture), so an
// entry carrying one folds, retires and empties as an ordinary entry does.
internal fun Registry.ownCommand(intent: Intent): Command? = intent.command?.takeIf { command(it.name)?.engine != "capture" }
// No delta and no command of its own: a fold, or conformance (§7.4), that leaves an entry's intent so ends the entry.
internal fun Registry.isEmpty(intent: Intent) = intent.deltas.isEmpty() && ownCommand(intent) == null
// `replaced`: a replacement takes the sources' place and is numbered after their dependents, so a guard on what they created can no longer hold.
// Dependency is by (scope, record): an opted command depends through every scope it predicts, and makes later work depend through each.
internal class Dependents(private val registry: Registry, private val replaced: Boolean = false) {
    private val created = mutableSetOf<Pair<ScopeRef, RecordKey>>()
    private val governed = mutableSetOf<ScopeRef>()
    private val lives = mutableSetOf<Triple<ScopeRef, RecordKey, Life>>()
    fun absorb(entry: Entry) { entry.effects.forEach { absorb(it.scope, it.deltas, entry.stamp) } }
    fun absorb(scope: ScopeRef, deltas: List<Delta>, stamp: Stamp) {
        for (delta in deltas) {
            delta.lattice.life?.let { if (it.stamp >= stamp) lives.add(Triple(scope, delta.key, it)) }
            if (!delta.creates) continue
            created.add(scope to delta.key)
            if (registry.type(delta.key.type)?.json?.get("governs")?.str() == "tree") {
                val id = delta.key.id.string ?: throw IllegalStateException("governing-id")
                governed.add(ScopeRef.tree(id)); governed.add(ScopeRef.overlay(id))
            }
        }
    }
    // A reference names the record its compiled leaf resolves to (E-8); a command's proposed creation names none.
    private fun names(references: List<Reference>) = references.any { (it.scope to it.key) in created }
    private fun writesLife(scope: ScopeRef, delta: Delta) = delta.lattice.life?.let { Triple(scope, delta.key, it) in lives } == true
    private fun touches(scope: ScopeRef, delta: Delta) = (scope to delta.key) in created || writesLife(scope, delta) ||
        names(registry.references.ofRecord(scope, delta.json))
    // Dependency is transitive inside the entry too: the rest of the entry that names a record its dependent part creates, or carries a
    // life it wrote, is part of it.
    fun of(entry: Entry): DependentPart {
        var part = reached(entry)
        if (!part.any) return part
        val within = copy()
        while (true) {
            within.absorb(entry, part)
            val grown = within.reached(entry)
            if (grown.removed.size == part.removed.size && grown.commandGone == part.commandGone && grown.guards.size == part.guards.size) return part
            part = grown
        }
    }
    private fun copy() = Dependents(registry, replaced).also {
        it.created.addAll(created); it.governed.addAll(governed); it.lives.addAll(lives)
    }
    // The part of `entry` these sources reach as they stand, before its own dependent records join them.
    private fun reached(entry: Entry): DependentPart {
        val intent = entry.intent
        val removed = intent.deltas.filter { delta -> entry.scope in governed || touches(entry.scope, delta) }
        val command = intent.command
        val commandGone = command != null && (entry.scope in governed || names(registry.references.ofCommand(entry.scope, command.json)) ||
            entry.predictions != null && entry.predicted.any { (scope, deltas) -> scope in governed || deltas.any { touches(scope, it) } } ||
            entry.predict.any { writesLife(entry.scope, it) })
        return DependentPart(removed, commandGone, removed.size == intent.deltas.size && (registry.ownCommand(intent) == null || commandGone),
            if (replaced) intent.guards.filter { (entry.scope to it.key) in created } else emptyList())
    }
    fun absorb(entry: Entry, part: DependentPart) {
        absorb(entry.scope, part.removed, entry.stamp)
        if (part.commandGone) entry.predicted.forEach { absorb(it.scope, it.deltas, entry.stamp) }
    }
}
internal fun removeDependent(entry: Entry, part: DependentPart): Json {
    val intent = entry.intent
    val removed = part.removed.map { it.key }.toSet()
    val predictions = entry.predictions
    entry.intent = intent.copy(deltas = intent.deltas.filter { it !in part.removed }, guards = intent.guards.filter { it.key !in removed && it !in part.guards },
        command = if (part.commandGone) null else intent.command)
    if (part.commandGone) { entry.predict = emptyList(); entry.predictions = null; entry.acceptedEffects = emptyList() }
    return Json.Obj(buildList {
        if (part.removed.isNotEmpty()) add("d" to Json.Arr(part.removed.map { it.json }))
        if (part.commandGone) intent.command?.let { add("cmd" to it.json) }
        if (part.commandGone && predictions != null) add("predictions" to Json.Arr(predictions.map(Projection::json)))
    })
}
internal fun Engine.silentFold(replica: ReplicaState, sources: List<Entry>, replaced: Boolean = false): List<Pair<Entry, DependentPart>> {
    val dependencies = Dependents(registry, replaced)
    return buildList {
        for (entry in replica.entries()) {
            if (entry in sources) { dependencies.absorb(entry); continue }
            val part = dependencies.of(entry)
            if (!part.any) continue
            check(entry.state in setOf("held", "ready")) { "numbered-held-dependent" }
            dependencies.absorb(entry, part)
            add(entry to part)
        }
    }
}
internal fun Engine.applySilentFold(replica: ReplicaState, folded: List<Pair<Entry, DependentPart>>) {
    for ((entry, part) in folded) {
        removeDependent(entry, part)
        if (registry.isEmpty(entry.intent)) replica.move(entry, "silent-fold", ended)
    }
}
