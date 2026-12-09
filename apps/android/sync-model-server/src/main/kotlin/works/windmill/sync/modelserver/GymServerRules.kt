package works.windmill.sync.modelserver

import works.windmill.sync.core.*

class GymServerRules : ServerRules {
    override fun elsewhere(key: RecordKey, product: Json) = key.type == "exercise" && product["seeds"]?.get(key.id.toString()) != null
    override fun replays(command: CheckedCommand, context: RuleContext) = when (command.name) {
        "gym.start" -> context.entry("starts", command.string("id")) != null
        "gym.importSession" -> context.entry("imports", command.string("id")) != null
        "gym.applyProposal" -> context.entry("proposalApplies", command.string("proposalId")) != null
        "gym.applyWorkoutProposal" -> context.entry("workoutProposalApplies", command.string("proposalId")) != null
        "gym.correctSession" -> context.entry("corrections", command.string("requestId")) != null; else -> false
    }
    override fun run(command: CheckedCommand, context: RuleContext): CommandOutcome = when (command.name) {
        "gym.start" -> start(command, context); "gym.importSession" -> importSession(command, context)
        "gym.correctSession" -> correctSession(command, context); "gym.finish" -> finish(command, context)
        "gym.applyProposal" -> applyProposal(command, context); "gym.dismissProposal" -> dismissProposal(command, context)
        "gym.applyWorkoutProposal" -> applyWorkoutProposal(command, context); "gym.dismissWorkoutProposal" -> dismissWorkoutProposal(command, context)
        "gym.closeStale" -> CommandOutcome(staleClose(context), product = context.product); else -> throw Refusal("invalid")
    }
    private fun start(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val called = cmd.string("id"); val deltas = staleClose(c); c.ensure("starts")
        val own = c.idState(key("session", called)).row; val resolved = c.entry("starts", called)?.str() ?: own?.key?.id?.toString()
        if (resolved != null) {
            val session = c.idState(key("session", resolved)).row
            return CommandOutcome(deltas, if (session?.isAlive == true) listOf(claim(session, called.takeIf { it != resolved })) else emptyList(), product = c.product)
        }
        val closed = deltas.map { it.key }.toSet(); val open = c.storedRecords("session").firstOrNull { isOpen(it) && it.key !in closed }
        if (open != null) {
            if (cmd.args["joinOpenSession"] != Json.of(true)) throw Refusal("session-open")
            c.store("starts", called, open.key.id.json); return CommandOutcome(deltas, listOf(claim(open, called)), product = c.product)
        }
        val fields = sessionFields(cmd, c); c.store("starts", called, Json.of(called)); val session = key("session", called)
        return CommandOutcome(deltas + PlannedDelta.create(session, fields), listOf(WriteClaim(session, mintedBorn = true, fields = fields.keys.sorted())), product = c.product)
    }
    private fun sessionFields(cmd: CheckedCommand, c: RuleContext): Map<String, Json> {
        val fields = mutableMapOf("startedAt" to cmd.args.getValue("startedAt"))
        (cmd.args["routineId"] as? Json.Str)?.value?.let { id ->
            val routine = c.idState(key("routine", id)).row; val readable = routine?.isAlive == true
            fields["routineId"] = if (readable) Json.of(id) else Json.Null
            fields["plan"] = if (readable) Json.objectOf("routine" to (value(routine, "name") ?: Json.Null), "entries" to (value(routine, "entries") ?: Json.Null)) else Json.Null
            if (readable) fields["historyRoutineId"] = Json.of(id)
            if (readable) value(routine, "revision")?.orNull()?.let { fields["routineRevision"] = it }
        }
        return fields
    }
    private fun importSession(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val called = cmd.string("id"); val sets = cmd.args.getValue("sets").arr(); val deltas = staleClose(c); c.ensure("imports")
        c.entry("imports", called)?.let { receipt ->
            if (receipt != Json.Obj(cmd.args.toList())) throw Refusal("payload-conflict")
            return CommandOutcome(deltas, replayWrite(called, sets, c), product = c.product)
        }
        when (c.idState(key("session", called)).state) { "alive", "dead" -> throw Refusal("payload-conflict"); "foreign" -> throw Refusal("id-taken") }
        checkSets(sets, cmd, false, c)
        val fields = sessionFields(cmd, c) + mapOf("finishedAt" to cmd.args.getValue("finishedAt"), "closedBy" to Json.of("finish"))
        val session = key("session", called); val written = mutableListOf(PlannedDelta.create(session, fields)); val claims = mutableListOf(WriteClaim(session, mintedBorn = true, fields = fields.keys.sorted()))
        for (set in sets) {
            val setKey = key("set", set.member("id").str()); val sf = setFields(called, set)
            written.add(PlannedDelta.create(setKey, sf)); claims.add(WriteClaim(setKey, mintedBorn = true, fields = sf.keys.sorted()))
        }
        c.store("imports", called, Json.Obj(cmd.args.toList())); return CommandOutcome(deltas + written, claims, product = c.product)
    }
    private fun checkSets(sets: List<Json>, cmd: CheckedCommand, correction: Boolean, c: RuleContext) {
        if (sets.map { it.member("id") }.distinct().size != sets.size) throw Refusal("invalid")
        if (correction && (sets.isEmpty() || sets.map { Json.array(it.member("exerciseId"), it.member("setNumber")) }.distinct().size != sets.size || sets.any { it.member("setNumber").long() !in 1..2_147_483_647L })) throw Refusal("invalid")
        val start = cmd.args.getValue("startedAt").long(); val end = cmd.args.getValue("finishedAt").long()
        if (end < start || end > c.serverNow || sets.any { it.member("completedAt").long() !in start..end }) throw Refusal("bad-instant")
        val id = cmd.string(if (correction) "sessionId" else "id")
        val crossed = c.storedRecords("session").filter { row ->
            val finished = value(row, "finishedAt"); val otherStart = value(row, "startedAt")?.long() ?: 0
            row.isAlive && row.key.id.toString() != id && finished != null && finished !== Json.Null && otherStart < maxOf(end, start + 1) && start < maxOf(finished.long(), otherStart + 1)
        }.sortedWith(compareBy<Row> { value(it, "startedAt")!!.long() }.thenBy { it.key }).firstOrNull()
        if (crossed != null) throw Refusal("session-overlap", Json.objectOf("sessionId" to crossed.key.id.json))
    }
    private fun setFields(session: String, set: Json) = mapOf("sessionId" to Json.of(session), "exerciseId" to set.member("exerciseId"), "weightKg" to set.member("weightKg"), "reps" to set.member("reps"), "note" to (set["note"] ?: Json.of("")), "completedAt" to set.member("completedAt"))
    private fun replayWrite(session: String, sets: List<Json>, c: RuleContext) = (listOf(key("session", session)) + sets.map { key("set", it.member("id").str()) }).mapNotNull { k -> c.idState(k).row?.takeIf { it.isAlive }?.let { claim(it) } }
    private fun correctSession(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val id = cmd.string("sessionId"); val session = alive(key("session", id), c); val request = cmd.string("requestId"); val sets = cmd.args.getValue("sets").arr(); c.ensure("corrections")
        c.entry("corrections", request)?.let { receipt ->
            if (receipt["sessionId"] != Json.of(id) || receipt["args"] != Json.Obj(cmd.args.toList())) throw Refusal("payload-conflict")
            return CommandOutcome(write = replayWrite(id, sets, c), product = c.product)
        }
        if (isOpen(session)) throw Refusal("session-open")
        checkSets(sets, cmd, true, c)
        val standing = c.storedRecords("set").filter { it.isAlive && value(it, "sessionId") == Json.of(id) }
        val named = sets.map { it.member("id") }.toSet()
        val preserve = cmd.args["preserveOtherSets"] == Json.of(true)
        if (preserve) for (prior in standing.filter { it.key.id.json !in named }) {
            if (value(prior, "completedAt")!!.long() !in cmd.args.getValue("startedAt").long()..cmd.args.getValue("finishedAt").long()) throw Refusal("bad-instant")
            if (sets.any { it["exerciseId"] == value(prior, "exerciseId") && it["setNumber"] == prior.serials["setNumber"] }) throw Refusal("invalid")
        }
        val fields = mapOf("startedAt" to cmd.args.getValue("startedAt"), "finishedAt" to cmd.args.getValue("finishedAt"), "closedBy" to Json.of("finish"), "displayName" to cmd.args.getValue("routineName"))
        val deltas = mutableListOf(PlannedDelta.update(session.key, session.lattice.born, fields)); val claims = mutableListOf(WriteClaim(session.key, fields = fields.keys.sorted()))
        for (set in sets) {
            val setKey = key("set", set.member("id").str()); val prior = standing.firstOrNull { it.key == setKey }
            if (prior != null) {
                if (value(prior, "exerciseId") != set["exerciseId"]) throw Refusal("invalid")
                val sf = listOf("weightKg", "reps", "completedAt", "note").mapNotNull { name -> set[name]?.let { name to it } }.toMap()
                deltas.add(PlannedDelta.update(setKey, prior.lattice.born, sf).copy(serials = mapOf("setNumber" to set.member("setNumber"))))
                claims.add(WriteClaim(setKey, fields = sf.keys.sorted()))
            } else {
                val sf = setFields(id, set); deltas.add(PlannedDelta.create(setKey, sf).copy(serials = mapOf("setNumber" to set.member("setNumber"))))
                claims.add(WriteClaim(setKey, mintedBorn = true, fields = sf.keys.sorted()))
            }
        }
        if (!preserve) deltas.addAll(standing.filter { it.key.id.json !in named }.map { PlannedDelta.delete(it.key, it.lattice.born) })
        c.store("corrections", request, Json.objectOf("sessionId" to Json.of(id), "args" to Json.Obj(cmd.args.toList())))
        return CommandOutcome(deltas, claims, product = c.product)
    }
    private fun finish(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val session = alive(key("session", cmd.string("sessionId")), c); val finished = cmd.args.getValue("finishedAt").long()
        // A finish lands no earlier than the last activity, the last alive set or else the start: a clamped future finishedAt
        // reads serverNow, which a set stamped, or a start named, by a clock ahead of the server can outrun.
        val landing = maxOf(finished, lastActivity(session, c.storedRecords("set")))
        if (landing <= 0 || landing < value(session, "startedAt")!!.long()) throw Refusal("bad-instant")
        val stored = value(session, "finishedAt")?.orNull()?.long()
        if (stored != null && value(session, "closedBy") != Json.of("stale")) return CommandOutcome(product = c.product)
        val at = stored?.let { if (landing > it + STALE_MS) it else maxOf(it, landing) } ?: landing
        return CommandOutcome(listOf(PlannedDelta.update(session.key, session.lattice.born, mapOf("finishedAt" to Json.of(at), "closedBy" to Json.of("finish")))), listOf(WriteClaim(session.key, fields = listOf("finishedAt", "closedBy"))), product = c.product)
    }
    private fun applyProposal(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val id = cmd.string("proposalId")
        if (c.entry("proposalApplies", id) != null) return CommandOutcome(product = c.product)
        val proposal = alive(key("proposal", id), c)
        if (proposalState(proposal) == "applied") {
            c.store("proposalApplies", id, Json.of(true))
            return CommandOutcome(product = c.product)
        }
        unsettled(proposal, c)
        val routineId = value(proposal, "routineId")!!.str()
        if (value(c.idState(key("routine", routineId)).row, "revision") != value(proposal, "baseRevision")) throw superseded("routine-changed")
        val routine = alive(key("routine", routineId), c)
        c.store("proposalApplies", id, Json.of(true))
        val settle = PlannedDelta.update(proposal.key, proposal.lattice.born, mapOf("state" to Json.of("applied"), "settledAt" to Json.of(c.serverNow)))
        if (value(proposal, "intent") == Json.of("remove")) return CommandOutcome(listOf(settle, PlannedDelta.delete(routine.key, routine.lattice.born)), product = c.product)
        val entries = document(value(proposal, "changes")!!.arr())
        return CommandOutcome(listOf(settle, PlannedDelta.update(routine.key, routine.lattice.born, mapOf("name" to value(proposal, "proposedName")!!, "entries" to Json.Arr(entries)))), listOf(WriteClaim(proposal.key, fields = listOf("state", "settledAt")), WriteClaim(routine.key, fields = listOf("name", "entries"))), product = c.product)
    }
    private fun dismissProposal(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val proposal = alive(key("proposal", cmd.string("proposalId")), c)
        if (proposalState(proposal) == "dismissed") return CommandOutcome(product = c.product)
        unsettled(proposal, c)
        return CommandOutcome(listOf(PlannedDelta.update(proposal.key, proposal.lattice.born, mapOf("state" to Json.of("dismissed"), "settledAt" to Json.of(c.serverNow)))), listOf(WriteClaim(proposal.key, fields = listOf("state", "settledAt"))), product = c.product)
    }
    private fun superseded(reason: String) = Refusal("proposal-superseded", Json.objectOf("reason" to Json.of(reason)))
    private fun unsettled(proposal: Row, c: RuleContext) {
        val state = proposalState(proposal)
        if (state in listOf("applied", "dismissed")) throw Refusal("proposal-settled", Json.objectOf("state" to Json.of(state)))
        if (state != "superseded") return
        if (value(proposal, "supersededBy")?.orNull() != null) throw superseded("replaced")
        if (value(c.idState(key("routine", value(proposal, "routineId")!!.str())).row, "revision") != value(proposal, "baseRevision")) throw superseded("routine-changed")
        throw superseded("superseded")
    }
    private fun workoutReason(proposal: Row, c: RuleContext): String? {
        if (value(proposal, "supersededBy")?.orNull() != null) return "replaced"
        val session = c.idState(key("session", value(proposal, "sessionId")!!.str())).row ?: return "workout-finished"
        val sets = c.storedRecords("set")
        if (closed(session, sets, c.serverNow)) return "workout-finished"
        if (proposalState(proposal) == "superseded" || planRevision(session) != value(proposal, "baseRevision")) return "workout-changed"
        val proposed = document(value(proposal, "changes")!!.arr())
        return if (changedLoggedMovement(entries(value(session, "plan")), proposed, loggedMovements(sets, session.key.id.json)) == null) null else "workout-moved"
    }
    private fun applyWorkoutProposal(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val id = cmd.string("proposalId"); c.ensure("workoutProposalApplies")
        if (c.entry("workoutProposalApplies", id) != null) return CommandOutcome(product = c.product)
        val proposal = alive(key("workoutProposal", id), c); val state = proposalState(proposal)
        if (state == "applied") {
            c.store("workoutProposalApplies", id, Json.of(true))
            return CommandOutcome(product = c.product)
        }
        if (state == "dismissed") throw Refusal("proposal-settled", Json.objectOf("state" to Json.of(state)))
        workoutReason(proposal, c)?.let { throw superseded(it) }
        val session = alive(key("session", value(proposal, "sessionId")!!.str()), c)
        val proposed = document(value(proposal, "changes")!!.arr())
        checkLoadBound(entries(value(session, "plan")), proposed)
        checkLoadFloor(entries(value(session, "plan")), proposed, c) { c.idState(it).row }
        val plan = Json.objectOf("entries" to Json.Arr(proposed)).with("routine" to value(session, "plan")?.get("routine"))
        c.store("workoutProposalApplies", id, Json.of(true))
        return CommandOutcome(listOf(PlannedDelta.update(proposal.key, proposal.lattice.born, mapOf("state" to Json.of("applied"), "settledAt" to Json.of(c.serverNow))),
            PlannedDelta.update(session.key, session.lattice.born, mapOf("plan" to plan))),
            listOf(WriteClaim(proposal.key, fields = listOf("state", "settledAt")), WriteClaim(session.key, fields = listOf("plan"))), product = c.product)
    }
    private fun dismissWorkoutProposal(cmd: CheckedCommand, c: RuleContext): CommandOutcome {
        val proposal = alive(key("workoutProposal", cmd.string("proposalId")), c); val state = proposalState(proposal)
        if (state == "dismissed") return CommandOutcome(product = c.product)
        if (state == "applied") throw Refusal("proposal-settled", Json.objectOf("state" to Json.of(state)))
        if (state == "superseded") throw superseded(workoutReason(proposal, c) ?: "workout-changed")
        return CommandOutcome(listOf(PlannedDelta.update(proposal.key, proposal.lattice.born, mapOf("state" to Json.of("dismissed"), "settledAt" to Json.of(c.serverNow)))), listOf(WriteClaim(proposal.key, fields = listOf("state", "settledAt"))), product = c.product)
    }
    override fun check(changes: List<RecordChange>, context: RuleContext): List<PlannedDelta> {
        val c = context
        val metadata = mapOf("routine" to listOf("revision", "createdEntries"), "proposal" to listOf("baseRevision", "baseName", "changeCount"), "note" to listOf("updatedAt"),
            "session" to listOf("planRevision", "routineRevision"), "workoutProposal" to listOf("baseRevision", "changeCount"))
        if (c.deltas.any { it.key.type == "routineCreation" || metadata[it.key.type].orEmpty().any(it.fields::containsKey) }) {
            throw Refusal("invalid")
        }
        val appended = mutableListOf<PlannedDelta>(); val numbered = c.storedRecords("set").toMutableList()
        val staged = listOf("set", "session", "routine", "routineCreation", "proposal", "workoutProposal", "exercise", "exerciseName", "note", "thread", "message").flatMap(c::records).associateBy { it.key }.toMutableMap()
        val newly = changes.filter { it.createdHere }.map { it.key }.toSet(); val checked = mutableSetOf<RecordKey>()
        fun records(type: String) = staged.values.filter { it.key.type == type }.sortedBy { it.key }
        fun append(delta: PlannedDelta) {
            appended.add(delta); val row = staged[delta.key] ?: Row(delta.key, seq = 0)
            val life = delta.life?.let { Life(it.state, row.lattice.life?.stamp ?: Stamp.UNSET) } ?: row.lattice.life
            staged[delta.key] = row.copy(lattice = Lattice(life, row.lattice.born, row.lattice.fields + delta.fields.mapValues { (name, reg) -> Register(reg.value, row.lattice.fields[name]?.stamp ?: Stamp.UNSET) }))
        }
        fun known(id: Json?): Boolean = (id as? Json.Str)?.let { c.product["seeds"]?.get(it.value) != null || staged[key("exercise", it.value)]?.isAlive == true } ?: false
        for (change in changes.filter { it.key.type == "routine" && it.after.isAlive }) {
            val created = change.createdHere
            if (!created && !changed(change, "name") && !changed(change, "entries")) continue
            val revision = if (created) 1 else (value(change.before.row, "revision")?.long() ?: throw Refusal("invalid")) + 1
            if (revision > MAX_REVISION) throw Refusal("invalid")
            val fields = mutableMapOf("revision" to Json.of(revision))
            if (created) fields["createdEntries"] = Json.of(value(change.after, "entries")?.arr()?.size ?: 0)
            append(PlannedDelta.update(change.key, change.after.lattice.born, fields))
        }
        for (change in changes) {
            val row = change.after; val before = change.before.row; val created = change.createdHere
            when (row.key.type) {
                "set" -> {
                    if (row.isAlive && row.serials["setNumber"]?.long()?.let { it !in 1..2_147_483_647L } == true) throw Refusal("invalid")
                    if ((created || changed(change, "weightKg")) && (value(row, "weightKg") as? Json.Num)?.value?.let(::withinLoadBound) == false) throw Refusal("invalid")
                    if (!created) { if (before != null && c.deltas.any { it.key == row.key && "completedAt" in it.fields }) throw Refusal("invalid"); continue }
                    val session = (value(row, "sessionId") as? Json.Str)?.let { staged[key("session", it.value)] }
                    if (session?.isAlive == true && "command" !in change.createdBy) {
                        val finished = value(session, "finishedAt")?.orNull()?.long()
                        if (finished != null) {
                            val completed = value(row, "completedAt")?.long() ?: 0
                            if (value(session, "closedBy") != Json.of("stale") || completed > finished + STALE_MS) throw Refusal("session-finished")
                            if (completed > finished) append(PlannedDelta.update(session.key, session.lattice.born, mapOf("finishedAt" to Json.of(completed))))
                        }
                    }
                    if (!known(value(row, "exerciseId"))) throw Refusal("unknown-exercise")
                    if (change.before.state == "none") {
                        var set = row
                        if (set.serials["setNumber"] == null) {
                            val highest = numbered.filter { it.key != set.key && it.isAlive && value(it, "sessionId") == value(set, "sessionId") && value(it, "exerciseId") == value(set, "exerciseId") }.mapNotNull { it.serials["setNumber"]?.long() }.maxOrNull() ?: 0
                            if (highest >= 2_147_483_647) throw Refusal("invalid")
                            set = set.copy(serials = set.serials + ("setNumber" to Json.of(highest + 1)))
                        }
                        numbered.add(set)
                    }
                }
                "session" -> {
                    if (created) { if (change.createdBy.any { it != "command" }) throw Refusal("invalid"); continue }
                    if (before == null) continue
                    if (change.diesHere) {
                        if (!closed(before, records("set"), c.serverNow)) throw Refusal("session-open")
                        (records("set") + records("workoutProposal")).filter { it.isAlive && value(it, "sessionId") == row.key.id.json }.forEach { append(PlannedDelta.delete(it.key, it.lattice.born)) }
                        continue
                    }
                    if (!row.isAlive) continue
                    if (c.deltas.any { it.key == row.key && "plan" in it.fields }) {
                        if (c.origin.isReplica && c.guards.none { it.key == row.key && it.field == "plan" && it.stamp == before.lattice.fields["plan"]?.stamp }) throw Refusal("invalid")
                        val prior = value(before, "plan")?.orNull(); val plan = value(row, "plan")?.orNull()
                        if (prior == null || plan == null || plan["routine"] != prior["routine"]) throw Refusal("invalid")
                        if (closed(before, records("set"), c.serverNow)) throw Refusal("session-finished")
                        checkPlanShape(entries(prior), entries(plan), ::known)
                        checkLoadBound(entries(prior), entries(plan))
                    }
                    if ((value(before, "plan") ?: Json.Null) == (value(row, "plan") ?: Json.Null)) continue
                    checkLoggedKept(entries(value(before, "plan")), entries(value(row, "plan")), row.key.id.json, records("set"))
                    val revision = planRevision(before).long() + 1
                    if (revision > MAX_REVISION) throw Refusal("invalid")
                    append(PlannedDelta.update(row.key, row.lattice.born, mapOf("planRevision" to Json.of(revision))))
                    records("workoutProposal").filter { it.isAlive && value(it, "sessionId") == row.key.id.json && proposalState(it) == "pending" }.forEach { append(PlannedDelta.update(it.key, it.lattice.born, mapOf("state" to Json.of("superseded"), "settledAt" to Json.of(c.serverNow)))) }
                }
                "routine" -> {
                    if (change.diesHere) {
                        records("proposal").filter { it.isAlive && value(it, "routineId") == row.key.id.json }.forEach { append(PlannedDelta.delete(it.key, it.lattice.born)) }
                        records("session").filter { it.isAlive && value(it, "routineId") == row.key.id.json }.forEach { append(PlannedDelta.update(it.key, it.lattice.born, mapOf("routineId" to Json.Null))) }; continue
                    }
                    if (!row.isAlive) continue
                    if (blankNamed(change, "name")) throw Refusal("invalid")
                    if (created || changed(change, "entries")) {
                        val entries = value(row, "entries")?.arr() ?: throw Refusal("invalid")
                        if (entries.isEmpty() || entries.any { it["sets"]?.arr()?.isEmpty() == true }) throw Refusal("invalid")
                        if (entries.any { !known(it["exerciseId"]) }) throw Refusal("unknown-exercise")
                        checkLoadBound(if (created) emptyList() else value(before, "entries")?.arr().orEmpty(), entries)
                        checkLoadFloor(if (created) emptyList() else value(before, "entries")?.arr().orEmpty(), entries, c, staged::get)
                    }
                    if (created && value(row, "createdDoor") == Json.of("ask")) {
                        if (staged[key("routineCreation", row.key.id.toString())] != null) throw Refusal("invalid")
                        val snapshot = Json.objectOf("id" to row.key.id.json, "name" to value(row, "name")!!,
                            "position" to (value(row, "position") ?: Json.of(0)), "revision" to Json.of(1),
                            "entries" to Json.Arr(value(row, "entries")!!.arr().mapIndexed { index, entry -> entry.with("position" to Json.of(index + 1)) }))
                        append(PlannedDelta.update(key("routineCreation", row.key.id.toString()), null, mapOf("snapshot" to snapshot)))
                    }
                    if (!created && (changed(change, "name") || changed(change, "entries"))) records("proposal").filter { it.isAlive && value(it, "routineId") == row.key.id.json && proposalState(it) == "pending" }.forEach { append(PlannedDelta.update(it.key, it.lattice.born, mapOf("state" to Json.of("superseded"), "settledAt" to Json.of(c.serverNow)))) }
                }
                "exercise" -> {
                    if (change.diesHere || created && value(row, "stepKg") == null) throw Refusal("invalid")
                    if (blankNamed(change, "name")) throw Refusal("invalid")
                    val bn = value(before, "name"); val an = value(row, "name")
                    if (changed(change, "name") && bn != null && an != null) append(PlannedDelta.update(row.key, row.lattice.born, mapOf("aliases" to renamed(value(row, "aliases"), bn, an))))
                }
                "exerciseName" -> {
                    val seed = c.product["seeds"]?.get(row.key.id.toString())
                    if (seed == null) { if (!known(row.key.id.json) || "name" in row.lattice.fields) throw Refusal("invalid"); continue }
                    if (blankNamed(change, "name")) throw Refusal("invalid")
                    val bn = value(before, "name") ?: seed.member("name"); val an = value(row, "name") ?: seed.member("name")
                    if (bn != an) append(PlannedDelta.update(row.key, null, mapOf("aliases" to renamed(value(row, "aliases"), bn, an))))
                }
                "weighin" -> if (row.isAlive && row.key.id.toString() > utcDay(c.serverNow + 86_400_000)) throw Refusal("bad-instant")
                "note" -> {
                    if (blankNamed(change, "title")) throw Refusal("invalid")
                    if (created || changed(change, "title") || changed(change, "body")) append(PlannedDelta.update(row.key, row.lattice.born, mapOf("updatedAt" to Json.of(c.serverNow))))
                }
                "thread" -> {
                    if (created && value(row, "title")?.orNull() == null) throw Refusal("invalid")
                    if (!change.diesHere) continue
                    records("message").filter { it.isAlive && value(it, "threadId") == row.key.id.json }.forEach { append(PlannedDelta.delete(it.key, it.lattice.born)) }
                    (records("proposal") + records("workoutProposal")).filter { it.isAlive && value(it, "threadId") == row.key.id.json }.forEach { append(PlannedDelta.update(it.key, it.lattice.born, mapOf("threadId" to Json.Null))) }
                }
                "message" -> {
                    if (!row.isAlive) continue
                    val written = c.deltas.filter { it.key == row.key }.flatMap { it.fields.entries }.associate { (field, register) -> field to register.value }
                    if (created && (value(row, "role")?.orNull() == null || value(row, "at")?.orNull() == null)) throw Refusal("invalid")
                    if (value(row, "role") == Json.of("lifter")) {
                        if (COACH_REGISTERS.any(written::containsKey)) throw Refusal("invalid")
                        if (MeasureUnit.bytes.length((value(row, "text") as? Json.Str)?.value ?: "") > MAX_QUESTION_BYTES) throw Refusal("invalid")
                    } else if (created && value(row, "replica")?.orNull() == null) throw Refusal("invalid")
                    if (!COACH_MESSAGE_SHAPES.admits(Json.Obj(written.toList()))) throw Refusal("invalid")
                    val ended = change.before.isAlive && value(before, "state") in WRITER_TERMINAL
                    if (ended && FINAL_REGISTERS.any(written::containsKey)) throw Refusal("message-final")
                }
                "proposal" -> {
                    if (!created) continue
                    if (c.origin.isReplica && (value(row, "door") != Json.of("ask") || (value(row, "connection") ?: Json.of("")) != Json.of("") || (value(row, "agent") ?: Json.of("")) != Json.of(""))) throw Refusal("invalid")
                    val routineId = value(row, "routineId")?.str() ?: throw Refusal("unknown-record"); val routine = staged[key("routine", routineId)]?.takeIf { it.isAlive } ?: throw Refusal("unknown-record")
                    if (c.origin.isReplica) for (field in listOf("entries", "name")) if (c.guards.none { it.key == routine.key && it.field == field && it.stamp == routine.lattice.fields[field]?.stamp }) throw Refusal("invalid")
                    val count = checkProposal(row, routine, ::known)
                    checkLoadBound(value(routine, "entries")!!.arr(), document(value(row, "changes")!!.arr()))
                    checkLoadFloor(value(routine, "entries")!!.arr(), document(value(row, "changes")!!.arr()), c, staged::get)
                    append(PlannedDelta.update(row.key, row.lattice.born, mapOf("baseRevision" to value(routine, "revision")!!,
                        "baseName" to value(routine, "name")!!, "changeCount" to Json.of(count))))
                    records("proposal").filter { (it.key !in newly || it.key in checked) && it.key != row.key && it.isAlive && proposalState(it) == "pending" && value(it, "routineId") == Json.of(routineId) && value(it, "door") == value(row, "door") && (value(it, "connection") ?: Json.of("")) == (value(row, "connection") ?: Json.of("")) }.forEach {
                        append(PlannedDelta.update(it.key, it.lattice.born, mapOf("state" to Json.of("superseded"), "supersededBy" to row.key.id.json, "settledAt" to Json.of(c.serverNow))))
                    }
                    checked.add(row.key)
                }
                "workoutProposal" -> {
                    if (!created) continue
                    val sessionId = (value(row, "sessionId") as? Json.Str)?.value ?: ""; val session = staged[key("session", sessionId)]
                    if (c.origin.isReplica) {
                        if (value(row, "door") != Json.of("ask") || (value(row, "connection") ?: Json.of("")) != Json.of("") || (value(row, "agent") ?: Json.of("")) != Json.of("")) throw Refusal("invalid")
                        if (c.guards.none { it.key == key("session", sessionId) && it.field == "plan" && it.stamp == session?.lattice?.fields?.get("plan")?.stamp }) throw Refusal("invalid")
                    }
                    if (session?.isAlive != true) throw Refusal("unknown-record")
                    val plan = value(session, "plan")?.orNull() ?: throw Refusal("invalid")
                    if (closed(session, records("set"), c.serverNow)) throw Refusal("session-finished")
                    val base = entries(plan); val lines = (value(row, "changes") as? Json.Arr)?.values.orEmpty(); val proposed = document(lines)
                    if (proposed.size > 50 || lines != diff(base, proposed)) throw Refusal("invalid")
                    checkPlanShape(base, proposed, ::known)
                    checkLoggedKept(base, proposed, session.key.id.json, records("set"))
                    checkLoadBound(base, proposed)
                    checkLoadFloor(base, proposed, c, staged::get)
                    append(PlannedDelta.update(row.key, row.lattice.born, mapOf("baseRevision" to planRevision(session), "changeCount" to Json.of(changeCount(base, lines)))))
                    records("workoutProposal").filter { (it.key !in newly || it.key in checked) && it.key != row.key && it.isAlive && proposalState(it) == "pending" && value(it, "sessionId") == Json.of(sessionId) && value(it, "door") == value(row, "door") && (value(it, "connection") ?: Json.of("")) == (value(row, "connection") ?: Json.of("")) }.forEach {
                        append(PlannedDelta.update(it.key, it.lattice.born, mapOf("state" to Json.of("superseded"), "supersededBy" to row.key.id.json, "settledAt" to Json.of(c.serverNow))))
                    }
                    checked.add(row.key)
                }
            }
        }
        return appended
    }
    private fun checkProposal(proposal: Row, routine: Row, known: (Json?) -> Boolean): Int {
        val changes = value(proposal, "changes")!!.arr(); val base = value(routine, "entries")!!.arr(); val proposed = document(changes)
        if (value(proposal, "intent") == Json.of("remove")) { if (proposed.isNotEmpty()) throw Refusal("invalid") }
        else if (proposed.isEmpty() || proposed.size > 50 || TextMerge.isBlank((value(proposal, "proposedName") as? Json.Str)?.value ?: "") || proposed.any { it["sets"]?.arr()?.isEmpty() == true }) throw Refusal("invalid")
        if (changes != diff(base, proposed)) throw Refusal("invalid")
        if (proposed.any { !known(it["exerciseId"]) }) throw Refusal("unknown-exercise")
        return changeCount(base, changes) + if (value(routine, "name") == value(proposal, "proposedName")) 0 else 1
    }
    private fun document(changes: List<Json>) = changes.filter { it["kind"] != Json.of("removed") }.map { (it["after"] as? Json.Obj ?: throw Refusal("invalid")).with("exerciseId" to it["exerciseId"]) }
    private fun diff(base: List<Json>, proposed: List<Json>): List<Json> {
        fun targets(entry: Json) = Json.objectOf().with("sets" to entry["sets"], "restSeconds" to entry["restSeconds"])
        val matched = mutableSetOf<Int>(); val expected = mutableListOf<Json>()
        for (entry in proposed) {
            val index = base.indices.firstOrNull { it !in matched && base[it]["exerciseId"] == entry["exerciseId"] }; val after = targets(entry)
            var change = Json.objectOf("after" to after).with("exerciseId" to entry["exerciseId"])
            if (index != null) { matched.add(index); val before = targets(base[index]); change = change.with("before" to before, "kind" to Json.of(if (before == after) "kept" else "retargeted")) }
            else change = change.with("kind" to Json.of("added"))
            expected.add(change)
        }
        for (index in base.indices.filter { it !in matched }) expected.add(Json.objectOf("kind" to Json.of("removed"), "before" to targets(base[index])).with("exerciseId" to base[index]["exerciseId"]))
        return expected
    }
    private data class PlacedLine(val change: Json, val from: Int, val to: Int)
    // The kept and retargeted lines a diff moved, each matched to the first unmatched base entry of its exercise in proposed order. A line at the same place in both never moved. Of the rest, a line that crosses one of those moved; of what is left, the longest run that keeps the base's order stands, the one whose places come first of equal runs, and every other line moved.
    private fun movedLines(base: List<Json>, changes: List<Json>): List<PlacedLine> {
        val matched = mutableSetOf<Int>()
        val retained = mutableListOf<PlacedLine>()
        changes.filter { it["kind"] != Json.of("removed") }.forEachIndexed { to, change ->
            if (change["kind"] == Json.of("added")) return@forEachIndexed
            val from = base.indices.firstOrNull { it !in matched && base[it]["exerciseId"] == change["exerciseId"] } ?: return@forEachIndexed
            matched.add(from)
            retained.add(PlacedLine(change, from, to))
        }
        val (placed, left) = retained.partition { it.from == it.to }
        val candidates = left.filter { line -> placed.all { (line.to < it.to) == (line.from < it.from) } }
        val longest = MutableList(candidates.size) { 1 }
        for (i in candidates.indices.reversed()) for (j in i + 1 until candidates.size) if (candidates[j].from > candidates[i].from) longest[i] = maxOf(longest[i], longest[j] + 1)
        val standing = mutableSetOf<PlacedLine>()
        var previous = -1; var start = 0; var length = longest.maxOrNull() ?: 0
        while (length > 0) {
            val next = (start until candidates.size).filter { candidates[it].from > previous && longest[it] == length }.minBy { candidates[it].from }
            standing.add(candidates[next]); previous = candidates[next].from; start = next + 1; length -= 1
        }
        return left.filter { it !in standing }
    }
    // The apply count of a diff, what a card, a sheet and a receipt say: every line not kept and every kept line that moved.
    private fun changeCount(base: List<Json>, changes: List<Json>): Int =
        changes.count { it["kind"] != Json.of("kept") } + movedLines(base, changes).count { it.change["kind"] == Json.of("kept") }
    private fun checkPlanShape(before: List<Json>, after: List<Json>, known: (Json?) -> Boolean) {
        if (after.any { it["sets"]?.arr()?.isEmpty() == true }) throw Refusal("invalid")
        if (after.any { !known(it["exerciseId"]) }) throw Refusal("unknown-exercise")
        fun count(entries: List<Json>, exerciseId: Json?) = entries.count { it["exerciseId"] == exerciseId }
        if (after.any { count(after, it["exerciseId"]) > maxOf(count(before, it["exerciseId"]), 1) }) throw Refusal("invalid")
    }
    // A.2's load floor: a barbell or a pair of dumbbells carries 0 kg or more; a movement the account cannot name has none.
    private fun floored(exerciseId: Json?, c: RuleContext, current: (RecordKey) -> Row?): Boolean {
        val id = (exerciseId as? Json.Str)?.value ?: return false
        val name = current(key("exerciseName", id)); val seed = c.product["seeds"]?.get(id)
        val equipment = value(name, "equipment")?.orNull() ?: value(current(key("exercise", id)), "equipment")?.orNull() ?: seed?.get("equipment")?.orNull()
        val loadCount = value(name, "loadCount")?.orNull() ?: seed?.get("loadCount")?.orNull() ?: Json.of(2)
        return equipment == Json.of("barbell") || (equipment == Json.of("dumbbell") && loadCount != Json.of(1))
    }
    // An entry whose sets a `before` entry of its movement holds as they stood: the write leaves its targets alone.
    private fun heldAsItStood(entry: Json, before: List<Json>) = before.any { it["exerciseId"] == entry["exerciseId"] && it["sets"]?.orNull() == entry["sets"]?.orNull() }
    // A.2's load bound: every load a write enters lies within ±2,000 kg; one already stored stands.
    private fun withinLoadBound(weightKg: Double) = kotlin.math.abs(weightKg) <= MAX_LOAD_KG
    private fun checkLoadBound(before: List<Json>, after: List<Json>) {
        for (entry in after) {
            if (heldAsItStood(entry, before)) continue
            if (entry["sets"]?.orNull()?.arr().orEmpty().any { (it["weightKg"] as? Json.Num)?.value?.let(::withinLoadBound) == false }) throw Refusal("invalid")
        }
    }
    // An entry whose sets no `before` entry of its movement holds takes its movement's floor.
    private fun checkLoadFloor(before: List<Json>, after: List<Json>, c: RuleContext, current: (RecordKey) -> Row?) {
        for (entry in after) {
            if (heldAsItStood(entry, before) || !floored(entry["exerciseId"], c, current)) continue
            if (entry["sets"]?.orNull()?.arr().orEmpty().any { (it["weightKg"] as? Json.Num)?.value?.let { kg -> kg < 0 } == true }) throw Refusal("invalid")
        }
    }
    private fun checkLoggedKept(before: List<Json>, after: List<Json>, session: Json, sets: List<Row>) {
        changedLoggedMovement(before, after, loggedMovements(sets, session))?.let { throw Refusal("plan-logged", Json.objectOf("exerciseId" to it)) }
    }
    private fun loggedMovements(sets: List<Row>, session: Json) = sets.filter { it.isAlive && value(it, "sessionId") == session }.mapNotNull { value(it, "exerciseId") }.toSet()
    private fun changedLoggedMovement(before: List<Json>, after: List<Json>, logged: Set<Json>): Json? {
        fun entriesOf(plan: List<Json>, exerciseId: Json) = plan.filter { it["exerciseId"] == exerciseId }
        return (before + after).mapNotNull { it["exerciseId"] }.firstOrNull { it in logged && entriesOf(before, it) != entriesOf(after, it) }
    }
    private fun entries(plan: Json?) = (plan?.get("entries") as? Json.Arr)?.values.orEmpty()
    private fun planRevision(session: Row) = value(session, "planRevision")?.orNull() ?: Json.of(1)
    private fun closed(session: Row, sets: List<Row>, now: Long) = value(session, "finishedAt")?.orNull() != null || now - lastActivity(session, sets) >= STALE_MS
    private fun changed(change: RecordChange, field: String) = change.after.isAlive && change.before.isAlive && value(change.before.row, field) != value(change.after, field)
    private fun blankNamed(change: RecordChange, field: String) = change.after.isAlive && (value(change.after, field) as? Json.Str)?.value?.let(TextMerge::isBlank) == true &&
        (change.createdHere || change.before.row?.lattice?.fields?.get(field) != change.after.lattice.fields[field])
    private fun renamed(aliases: Json?, before: Json, after: Json) = Json.Arr((listOf(before) + aliases?.arr().orEmpty().filter { it != before && it != after }).take(5))
    private fun staleClose(c: RuleContext): List<PlannedDelta> {
        val open = c.storedRecords("session").firstOrNull(::isOpen) ?: return emptyList(); val last = lastActivity(open, c.storedRecords("set"))
        return if (c.serverNow - last >= STALE_MS) listOf(PlannedDelta.update(open.key, open.lattice.born, mapOf("finishedAt" to Json.of(last), "closedBy" to Json.of("stale")))) else emptyList()
    }
    private fun lastActivity(session: Row, sets: List<Row>) = sets.filter { it.isAlive && value(it, "sessionId") == session.key.id.json }.mapNotNull { value(it, "completedAt")?.long() }.maxOrNull() ?: value(session, "startedAt")?.long() ?: 0
    private fun isOpen(row: Row) = row.isAlive && (value(row, "finishedAt") ?: Json.Null) === Json.Null
    private fun proposalState(row: Row) = (value(row, "state") as? Json.Str)?.value ?: "pending"
    private fun value(row: Row?, field: String) = row?.lattice?.fields?.get(field)?.value
    private fun key(type: String, id: String) = RecordKey(type, RecordID(id))
    private fun alive(key: RecordKey, c: RuleContext): Row = c.idState(key).let { if (it.row == null) throw Refusal("unknown-record"); if (!it.isAlive) throw Refusal("record-dead"); it.row }
    private fun claim(row: Row, from: String? = null) = WriteClaim(row.key, from?.let(::RecordID), row.lattice.born)
    private fun utcDay(ms: Long): String {
        val day = java.time.Instant.ofEpochMilli(ms).atOffset(java.time.ZoneOffset.UTC).toLocalDate()
        val year = day.year
        val text = if (year in 0..9999) year.toString().padStart(4, '0') else (if (year < 0) "-" else "+") + kotlin.math.abs(year).toString().padStart(6, '0')
        return (text + "-" + day.monthValue.toString().padStart(2, '0') + "-" + day.dayOfMonth.toString().padStart(2, '0')).take(10)
    }
    companion object {
        const val STALE_MS = 14_400_000L
        const val MAX_QUESTION_BYTES = 8000
        const val MAX_REVISION = 2_147_483_647L
        const val MAX_LOAD_KG = 2000.0
        private val WRITER_TERMINAL = listOf("completed", "declined", "failed", "stopped").map(Json::of)
        private val COACH_REGISTERS = listOf("replica", "state", "truncated", "receipt", "calls")
        private val FINAL_REGISTERS = listOf("state", "text", "receipt", "calls")
        // The shapes a Coach message's calls and receipt take, as every client writes them: the contract's gym/domain/coach-message.schema.json, which the build puts beside this class.
        private val COACH_MESSAGE_SHAPES = ShapeSchema(Json.parse(checkNotNull(GymServerRules::class.java.getResourceAsStream("/gym/coach-message.schema.json")) {
            "the build puts the contract's Coach message shapes on the classpath"
        }.use { it.readBytes() }))
    }
}
