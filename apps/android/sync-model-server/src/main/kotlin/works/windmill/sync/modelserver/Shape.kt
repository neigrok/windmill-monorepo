package works.windmill.sync.modelserver

import works.windmill.sync.core.*

// null is a server stamp slot; client slots always carry a non-unset stamp.
data class PlannedRegister(val value: Json, val stamp: Stamp?)
data class PlannedLife(val state: String, val stamp: Stamp?)
data class TextReplacement(val text: String, val archiveNonempty: Boolean = false, val archive: Json = Json.objectOf())
data class PlannedDelta(val key: RecordKey, val op: String, val life: PlannedLife? = null, val born: Stamp? = null,
    val mintsBorn: Boolean = false, val fields: Map<String, PlannedRegister> = emptyMap(), val texts: Map<String, TextWrite> = emptyMap(),
    val serials: Map<String, Json> = emptyMap(), val replacements: Map<String, TextReplacement> = emptyMap()) {
    val json: Json get() {
        val text = texts.mapValues { it.value.json }.toMutableMap()
        for ((name, replacement) in replacements) text[name] = Json.objectOf("text" to Json.of(replacement.text), "replace" to Json.of(true), "archiveNonempty" to Json.of(replacement.archiveNonempty), "archive" to replacement.archive)
        return Json.objectOf("t" to Json.of(key.type), "id" to key.id.json).with(
            "life" to life?.let { Json.array(Json.of(it.state), it.stamp?.json ?: Json.Null) },
            "born" to if (mintsBorn) Json.Null else born?.json,
            "f" to fields.takeIf { it.isNotEmpty() }?.let { Json.Obj(it.map { (name, register) -> name to Json.array(register.value, register.stamp?.json ?: Json.Null) }) },
            "x" to text.takeIf { it.isNotEmpty() }?.let { Json.Obj(it.toList()) },
            "v" to serials.takeIf { it.isNotEmpty() }?.let { Json.Obj(it.toList()) })
    }
    val serverRegisters: List<String> get() = buildList {
        if (life != null && life.stamp == null) add("life"); if (mintsBorn) add("born")
        addAll(fields.filterValues { it.stamp == null }.keys.sorted())
    }
    fun given(name: String): Stamp? = when (name) { "life" -> life?.stamp; "born" -> born; else -> fields[name]?.stamp }
    fun minted(stamp: Stamp?): Delta = Delta(key, Lattice(life?.let { Life(it.state, it.stamp ?: stamp!!) }, if (mintsBorn) stamp!! else born,
        fields.mapValues { Register(it.value.value, it.value.stamp ?: stamp!!) }), texts)
    companion object {
        fun create(key: RecordKey, fields: Map<String, Json> = emptyMap()) = PlannedDelta(key, "create", PlannedLife("alive", null), mintsBorn = true, fields = fields.mapValues { PlannedRegister(it.value, null) })
        fun update(key: RecordKey, born: Stamp?, fields: Map<String, Json>) = PlannedDelta(key, if (born == null) "write" else "update", born = born, fields = fields.mapValues { PlannedRegister(it.value, null) })
        fun delete(key: RecordKey, born: Stamp?) = PlannedDelta(key, if (born == null) "put" else "delete", PlannedLife("dead", null), born = born)
        fun copy(row: Row): PlannedDelta {
            val life = row.lattice.life?.let { PlannedLife(it.state, it.stamp) }
            val born = if (row.lattice.born == null) null else life?.stamp
            return PlannedDelta(row.key, if (born != null) "create" else if (life != null) "put" else "write", life, born, fields = row.lattice.fields.mapValues { PlannedRegister(it.value.value, it.value.stamp) })
        }
    }
}
// A command as admission reads it: its declared arguments, an engine restore's fixed arguments, or an inverse command's evidence (K-3).
data class CheckedCommand(val definition: CommandDef, val args: Map<String, Json>, val restore: RestoreArguments? = null, val evidence: Evidence? = null) {
    val name get() = definition.name
    fun string(name: String) = (args[name] as? Json.Str)?.value ?: ""
}
data class CheckedIntent(val scope: ScopeRef, val deltas: List<PlannedDelta>, val guards: List<Guard>, val command: CheckedCommand?)

object IdentityRules {
    fun op(type: TypeDef, life: PlannedLife?, born: Stamp?, mintsBorn: Boolean = false): String? = when {
        type.hasBorn -> if (born == null && !mintsBorn) null else if (life == null) { if (mintsBorn) null else "update" }
            else if (life.state == "alive" && life.stamp == null && mintsBorn) "create"
            else if (mintsBorn) null else if (life.state == "dead") "delete" else if (life.stamp == born) "create" else "revive"
        type.identity == "keyed" && type.life -> if (life != null && born == null && !mintsBorn) "put" else null
        else -> if (life == null && born == null && !mintsBorn) "write" else null
    }
    // apply / ok / refusal code.
    fun verdict(op: String, state: IdState, born: Stamp?, revivable: Boolean): String {
        val same = born != null && born == state.row?.lattice?.born
        return when (op) {
            "put", "write" -> "apply"
            "create" -> when (state.state) { "none" -> "apply"; "foreign" -> "id-taken"; "alive" -> if (same) "apply" else "id-taken"; else -> if (same) "ok" else "id-spent" }
            "update" -> when { state.state in listOf("none", "foreign") || !same -> "unknown-record"; state.isAlive -> "apply"; else -> "record-dead" }
            "delete" -> when { state.state == "none" || same -> "apply"; state.isAlive -> "unknown-record"; else -> "ok" }
            "revive" -> when { !same -> "unknown-record"; state.isAlive || revivable -> "apply"; else -> "id-spent" }
            else -> "invalid"
        }
    }
}
object IntentShape {
    fun check(json: Json, replica: Boolean, registry: Registry, now: Long): CheckedIntent = try {
        json.expectKeys(listOf("scope"), listOf("n", "d", "guard", "cmd", "gestureId")); require(!json.holdsNul)
        val scope = ScopeRef(json.member("scope")); val kind = registry.scopeKind(scope) ?: throw Refusal("invalid")
        if (scope.tree != null) require(registry.governingType?.let { registry.isId(Json.of(scope.tree!!), it) } == true)
        json["gestureId"]?.str()
        val deltas = json["d"]?.arr()?.map { delta(it, replica, registry, kind) }.orEmpty()
        require(deltas.map { it.key }.distinct().size == deltas.size)
        val guards = json["guard"]?.arr()?.map { value ->
            value.expectKeys(listOf("field", "id", "stamp", "t")); val guard = Guard(value); val type = registry.type(guard.key.type)
            require(type?.scope == kind && registry.isId(guard.key.id.json, type) && type.fields[guard.field]?.isLattice == true && guard.stamp != Stamp.UNSET)
            guard
        }.orEmpty()
        val command = json["cmd"]?.let { value ->
            value.expectKeys(listOf("args", "name")); val def = registry.command(value.member("name").str()) ?: throw Refusal("invalid")
            val args = value.member("args").obj(); require(def.scope == kind)
            if (def.engine == "restore") return@let CheckedCommand(def, args, restore = RestoreArguments.read(registry, def, value.member("args")))
            require(args.keys.all { it in def.args || def.inverse && it == "evidence" })
            for ((name, arg) in def.args) {
                val input = args[name]; if (input == null) { require(arg.optional); continue }
                require(registry.admits(input, arg))
            }
            require(registry.references.checkArguments(def, value.member("args")))
            CheckedCommand(def, args, evidence = if (def.inverse) Evidence.read(registry, value.member("args").member("evidence")) else null)
        }
        require(deltas.isNotEmpty() || command != null)
        val bound = now + Constants.MAX_SKEW_MS
        if (deltas.any { delta -> (listOfNotNull(delta.life?.stamp, delta.born) + delta.fields.values.mapNotNull { it.stamp }).any { it.ms > bound } }) throw Refusal("clock-skew")
        val clamped = deltas.map { delta -> delta.copy(fields = delta.fields.mapValues { (name, reg) ->
            if (registry.type(delta.key.type)?.fields?.get(name)?.kind == "time" && reg.value.long() > bound) reg.copy(value = Json.of(now)) else reg
        }) }
        val checkedCommand = command?.let { cmd -> cmd.copy(args = cmd.args.mapValues { (name, value) ->
            when (cmd.definition.args[name]?.type) {
                "time" -> if (value.long() > bound) Json.of(now) else value
                "instant" -> { if (value.long() > bound) throw Refusal("invalid"); value }; else -> value
            }
        }, restore = cmd.restore?.let { restore -> restore.copy(operations = restore.operations.map { clamped(it, registry, bound, now) }) }) }
        CheckedIntent(scope, clamped, guards, checkedCommand)
    } catch (refusal: Refusal) { throw refusal } catch (_: IllegalArgumentException) { throw Refusal("invalid") }
    // §6.4: the `time` values a restore creates or revives a record with, clamped as an intent's own are.
    private fun clamped(operation: RestoreOperation, registry: Registry, bound: Long, now: Long): RestoreOperation {
        fun CreationValues.clamped() = copy(fields = fields.mapValues { (name, value) ->
            if (registry.type(operation.key.type)?.fields?.get(name)?.kind == "time" && value.long() > bound) Json.of(now) else value
        })
        return when (operation) {
            is RestoreOperation.Field -> operation.copy(values = operation.values?.clamped())
            is RestoreOperation.CreatedRecord -> operation
            is RestoreOperation.CreateRecord -> operation.copy(values = operation.values.clamped())
        }
    }
    fun effect(json: Json, scope: ScopeKey, source: String, registry: Registry): PlannedDelta = try {
        require(!json.holdsNul)
        val kind = registry.scopeKind(scope.ref) ?: throw Refusal("invalid")
        val serials = json["v"]?.obj().orEmpty()
        val replacements = mutableMapOf<String, TextReplacement>()
        val text = json["x"]?.obj()?.mapValues { (name, write) ->
            if (write["replace"] == Json.of(true) && source == "command") {
                val value = write.member("text").str(); val archive = write["archive"] ?: Json.objectOf(); archive.obj()
                replacements[name] = TextReplacement(value, write["archiveNonempty"] == Json.of(true), archive)
                Json.objectOf("text" to Json.of(value), "base" to Json.objectOf("rev" to Json.of(0)))
            } else write
        }
        val wire = json.with("v" to null, "x" to text?.let { Json.Obj(it.toList()) })
        val parsed = delta(wire, false, registry, kind)
        for ((name, value) in serials) require(registry.type(parsed.key.type)?.fields?.get(name)?.kind == "serial" && value.long(1) >= 1)
        parsed.copy(serials = serials, texts = parsed.texts - replacements.keys, replacements = replacements)
    } catch (refusal: Refusal) { throw refusal } catch (_: IllegalArgumentException) { throw Refusal("invalid") }

    private fun slot(value: Json, replica: Boolean): Stamp? {
        if (value === Json.Null && !replica) return null
        return Stamp(value.str()).also { require(it != Stamp.UNSET) }
    }
    private fun delta(json: Json, replica: Boolean, registry: Registry, kind: String): PlannedDelta {
        json.expectKeys(listOf("t", "id"), listOf("life", "born", "f", "x"))
        val key = json.recordKey; val type = registry.type(key.type) ?: throw Refusal("invalid")
        require(type.scope == kind && registry.isId(key.id.json, type))
        val life = json["life"]?.arr()?.also { require(it.size == 2 && it[0].str() in listOf("alive", "dead")) }?.let { PlannedLife(it[0].str(), slot(it[1], replica)) }
        val born = json["born"]?.let { slot(it, replica) }; val mint = json["born"] === Json.Null
        val op = IdentityRules.op(type, life, born, mint) ?: throw Refusal("invalid")
        val fields = json["f"]?.obj()?.mapValues { (name, value) ->
            val field = type.fields[name] ?: throw Refusal("invalid"); val pair = value.arr()
            require(field.isLattice && (!replica || field.writer == "client") && pair.size == 2 && registry.admits(pair[0], field))
            PlannedRegister(pair[0], slot(pair[1], replica))
        }.orEmpty()
        val texts = json["x"]?.obj()?.mapValues { (name, value) ->
            val field = type.fields[name] ?: throw Refusal("invalid")
            require(field.kind == "text" && (!replica || field.writer == "client")); value.expectKeys(listOf("base", "text"))
            val base = value.member("base"); require(base.obj().size == 1)
            base["rev"]?.long(0) ?: base.member("text").str()
            TextWrite(value)
        }.orEmpty()
        if (type.json["wholePut"]?.bool() == true) {
            require(life != null)
            if (life.state == "dead") require(fields.isEmpty()) else {
                require(type.fields.values.filter { it.writer == "client" && it.isLattice }.all { it.name in fields })
                require(fields.values.all { it.stamp == life.stamp })
            }
        }
        return PlannedDelta(key, op, life, born, mint, fields, texts)
    }
}

// Whether a value takes a schema's shape, under the JSON Schema subset the backend's JsonSchema.h reads, as the sync reference's `conforms` reads it: `$ref` into `$defs`, `anyOf`, `type`, `enum`, a string's length in UTF-8 bytes and its portable `pattern` over the whole value, a number's bounds and `multipleOf`, an array's size, `uniqueItems` and `items`, and an object's `required`, `properties` and `additionalProperties: false`. Any other keyword admits every value.
class ShapeSchema(private val root: Json) {
    fun admits(value: Json): Boolean = admits(root, value)

    private fun admits(schema: Json, value: Json): Boolean {
        val rules = (schema as? Json.Obj)?.members ?: return true
        fun number(keyword: String) = (rules[keyword] as? Json.Num)?.value
        fun typed(declared: Json) = when ((declared as? Json.Str)?.value) {
            "null" -> value === Json.Null
            "boolean" -> value is Json.Bool
            "string" -> value is Json.Str
            "array" -> value is Json.Arr
            "object" -> value is Json.Obj
            "number" -> value is Json.Num
            "integer" -> value is Json.Num && value.value == kotlin.math.floor(value.value)
            else -> false
        }
        val ref = (rules["\$ref"] as? Json.Str)?.value
        if (ref != null) {
            val target = ref.takeIf { it.startsWith(definitions) }?.let { root["\$defs"]?.get(it.removePrefix(definitions)) } ?: return false
            if (!admits(target, value)) return false
        }
        val branches = (rules["anyOf"] as? Json.Arr)?.values
        if (branches != null && branches.none { admits(it, value) }) return false
        val declared = rules["type"]?.let { (it as? Json.Arr)?.values ?: listOf(it) }
        if (declared != null && declared.none(::typed)) return false
        val allowed = (rules["enum"] as? Json.Arr)?.values
        if (allowed != null && value !in allowed) return false
        return when (value) {
            is Json.Str -> {
                val length = MeasureUnit.bytes.length(value.value).toDouble()
                val pattern = (rules["pattern"] as? Json.Str)?.value
                length >= (number("minLength") ?: 0.0) && length <= (number("maxLength") ?: Double.MAX_VALUE) &&
                    (pattern == null || Pattern(pattern).matches(value.value))
            }
            is Json.Num -> {
                val step = number("multipleOf")?.takeIf { it > 0 }
                value.value >= (number("minimum") ?: -Double.MAX_VALUE) && value.value <= (number("maximum") ?: Double.MAX_VALUE) &&
                    (step == null || kotlin.math.abs(value.value / step - kotlin.math.round(value.value / step)) <= 1e-9)
            }
            is Json.Arr -> {
                val items = rules["items"]
                value.values.size >= (number("minItems") ?: 0.0) && value.values.size <= (number("maxItems") ?: Double.MAX_VALUE) &&
                    (rules["uniqueItems"] != Json.Bool(true) || value.values.distinct().size == value.values.size) &&
                    (items == null || value.values.all { admits(items, it) })
            }
            is Json.Obj -> {
                val properties = (rules["properties"] as? Json.Obj)?.members.orEmpty()
                val required = (rules["required"] as? Json.Arr)?.values.orEmpty().mapNotNull { (it as? Json.Str)?.value }
                required.all { it in value.members } && value.members.all { (name, member) ->
                    properties[name]?.let { admits(it, member) } ?: (rules["additionalProperties"] != Json.Bool(false))
                }
            }
            else -> true
        }
    }

    private companion object {
        const val definitions = "#/\$defs/"
    }
}
