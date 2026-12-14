package works.windmill.sync.core

data class RecordID(val json: Json) : Comparable<RecordID> {
    constructor(id: String) : this(Json.of(id))
    constructor(parts: List<String>) : this(Json.Arr(parts.map(Json::of)))
    // A string, or a tuple key: a non-empty array of record ids, nested where a tuple key's part is itself a tuple key.
    init {
        fun isRecordID(json: Json): Boolean = json is Json.Str || json is Json.Arr && json.values.isNotEmpty() && json.values.all(::isRecordID)
        if (!isRecordID(json)) throw JsonError("record-id")
    }
    val text: String get() = json.jcs
    val string: String? get() = (json as? Json.Str)?.value
    override fun compareTo(other: RecordID): Int = compareBytes(text, other.text)
    override fun toString(): String = string ?: text
    companion object {
        fun pair(a: String, b: String): RecordID = RecordID(listOf(a, b))
        fun fromText(text: String): RecordID = RecordID(Json.parse(text))
    }
}

data class RecordKey(val type: String, val id: RecordID) : Comparable<RecordKey> {
    val json: Json get() = Json.array(Json.of(type), id.json)
    override fun compareTo(other: RecordKey): Int = compareBytes(type, other.type).takeIf { it != 0 } ?: id.compareTo(other.id)
    override fun toString(): String = "$type $id"
}

// §9.1: at most ACCOUNT_ID_BYTES bytes of UTF-8, holding no character JCS escapes and no `/`, which ends the account in a scope key.
object AccountID {
    fun isWellFormed(id: String): Boolean = id.encodeToByteArray().size <= Constants.ACCOUNT_ID_BYTES &&
        Json.of(id).jcs.encodeToByteArray().size == id.encodeToByteArray().size + 2 && '/' !in id
    val widest: String = "a".repeat(Constants.ACCOUNT_ID_BYTES)
}

data class ScopeRef(val kind: Kind) : Comparable<ScopeRef> {
    sealed interface Kind {
        data class Product(val name: String) : Kind
        data class Tree(val id: String) : Kind
        data class Overlay(val id: String) : Kind
        data class Device(val product: String) : Kind
    }
    constructor(text: String) : this(decode(text))
    constructor(json: Json) : this(json.str())
    val text: String get() = when (val kind = kind) {
        is Kind.Product -> "self/${kind.name}"
        is Kind.Tree -> "tree/${kind.id}"
        is Kind.Overlay -> "self/overlay/${kind.id}"
        is Kind.Device -> "device/${kind.product}"
    }
    val tree: String? get() = when (val kind = kind) { is Kind.Tree -> kind.id; is Kind.Overlay -> kind.id; else -> null }
    val json: Json get() = Json.of(text)
    override fun equals(other: Any?): Boolean = other is ScopeRef && text == other.text
    override fun hashCode(): Int = text.hashCode()
    override fun compareTo(other: ScopeRef): Int = compareBytes(text, other.text)
    override fun toString(): String = text
    companion object {
        fun product(name: String): ScopeRef = ScopeRef(Kind.Product(name))
        fun tree(id: String): ScopeRef = ScopeRef(Kind.Tree(id))
        fun overlay(id: String): ScopeRef = ScopeRef(Kind.Overlay(id))
        fun device(product: String): ScopeRef = ScopeRef(Kind.Device(product))
        fun decode(text: String): Kind {
            val parts = text.split('/')
            if (text.any { it.code !in 32..126 } || parts.any { it.isEmpty() }) throw JsonError("scope-ref")
            return when {
                parts.size == 3 && parts[0] == "self" && parts[1] == "overlay" -> Kind.Overlay(parts[2])
                parts.size == 2 && parts[0] == "self" -> Kind.Product(parts[1])
                parts.size == 2 && parts[0] == "tree" -> Kind.Tree(parts[1])
                parts.size == 2 && parts[0] == "device" -> Kind.Device(parts[1])
                else -> throw JsonError("scope-ref")
            }
        }
    }
}

data class TextState(val text: String, val rev: Long, val merged: Boolean) {
    constructor(json: Json) : this(json.member("text").str(), json.member("rev").long(), json.member("merged").bool())
    val json: Json get() = Json.objectOf("text" to Json.of(text), "rev" to Json.of(rev), "merged" to Json.of(merged))
}

data class Row(val key: RecordKey, val lattice: Lattice = Lattice(), val texts: Map<String, TextState> = emptyMap(),
    val serials: Map<String, Json> = emptyMap(), val seq: Long, val rc: Long? = null, val ru: Long? = null) {
    constructor(json: Json) : this(RecordKey(json.member("t").str(), RecordID(json.member("id"))), Lattice(json),
        readMap(json["x"], ::TextState), readMap(json["v"]) { it }, json.member("seq").long(), json["rc"]?.long(), json["ru"]?.long())
    val isAlive: Boolean get() = lattice.life?.isAlive ?: true
    val stamps: List<Stamp> get() = lattice.stamps
    val json: Json get() = Json.Obj(buildList {
        add("t" to Json.of(key.type)); add("id" to key.id.json); add("seq" to Json.of(seq))
        addAll(lattice.json.obj().toList())
        if (texts.isNotEmpty()) add("x" to Json.Obj(texts.map { it.key to it.value.json }))
        if (serials.isNotEmpty()) add("v" to Json.Obj(serials.toList()))
        rc?.let { add("rc" to Json.of(it)) }; ru?.let { add("ru" to Json.of(it)) }
    })
}

sealed interface TextBase {
    val json: Json
    data class Rev(val rev: Long) : TextBase { override val json: Json get() = Json.objectOf("rev" to Json.of(rev)) }
    data class Text(val text: String) : TextBase { override val json: Json get() = Json.objectOf("text" to Json.of(text)) }
    companion object {
        fun fromJson(json: Json): TextBase = json["rev"]?.let { Rev(it.long()) } ?: Text(json.member("text").str())
    }
}

data class TextWrite(val text: String, val base: TextBase) {
    constructor(json: Json) : this(json.member("text").str(), TextBase.fromJson(json.member("base")))
    val json: Json get() = Json.objectOf("text" to Json.of(text), "base" to base.json)
}

data class Delta(val key: RecordKey, val lattice: Lattice = Lattice(), val texts: Map<String, TextWrite> = emptyMap(),
    val serials: Map<String, Json> = emptyMap()) {
    constructor(json: Json) : this(RecordKey(json.member("t").str(), RecordID(json.member("id"))), Lattice(json), readMap(json["x"], ::TextWrite), readMap(json["v"]) { it })
    val json: Json get() = Json.Obj(buildList {
        add("t" to Json.of(key.type)); add("id" to key.id.json); addAll(lattice.json.obj().toList())
        if (texts.isNotEmpty()) add("x" to Json.Obj(texts.map { it.key to it.value.json }))
        if (serials.isNotEmpty()) add("v" to Json.Obj(serials.toList()))
    })
    val creates: Boolean get() = lattice.life?.let { it.isAlive && it.stamp == lattice.born } ?: false
    val removes: Boolean get() = lattice.life?.isAlive == false
    // A life, a field or a text to write: a delta holding none of them is nothing to push.
    val writes: Boolean get() = lattice.life != null || lattice.fields.isNotEmpty() || texts.isNotEmpty()

    // §7.4 conformance: without the fields and texts its type retires. Every other name stays, for admission.
    fun conformed(registry: Registry): Delta = keeping(registry) { type, name -> name !in type.retired }
    // §7.6: the fields and texts its type declares, as a view draws a pending delta, so an unknown one never meets a confirmed row's.
    fun declaredIn(registry: Registry): Delta = keeping(registry) { type, name -> name in type.fields }
    private fun keeping(registry: Registry, kept: (TypeDef, String) -> Boolean): Delta {
        val type = registry.type(key.type) ?: return this
        if (lattice.fields.keys.all { kept(type, it) } && texts.keys.all { kept(type, it) }) return this
        return copy(lattice = Lattice(lattice.life, lattice.born, lattice.fields.filterKeys { kept(type, it) }), texts = texts.filterKeys { kept(type, it) })
    }
}

// The deltas an entry holds for one scope: its origin's intent and prediction, or another scope's projection.
data class ScopedDeltas(val scope: ScopeRef, val deltas: List<Delta>) {
    constructor(json: Json) : this(ScopeRef(json.member("scope")), json.member("d").arr().map(::Delta))
    val json: Json get() = Json.objectOf("scope" to scope.json, "d" to Json.Arr(deltas.map(Delta::json)))
}

data class Guard(val key: RecordKey, val field: String, val stamp: Stamp?) {
    constructor(json: Json) : this(RecordKey(json.member("t").str(), RecordID(json.member("id"))), json.member("field").str(),
        json.member("stamp").orNull()?.str()?.let(::Stamp))
    val json: Json get() = Json.objectOf("t" to Json.of(key.type), "id" to key.id.json, "field" to Json.of(this.field), "stamp" to (stamp?.json ?: Json.Null))
}

data class Command(val name: String, val args: Json) {
    constructor(json: Json) : this(json.member("name").str(), json.member("args"))
    val json: Json get() = Json.objectOf("name" to Json.of(name), "args" to args)

    // §7.4 conformance: a product command's arguments without the object properties their domains retire, at any depth. A command the
    // registry does not declare, an argument it does not declare, and an engine command's fixed arguments (§6.4) stay, for admission.
    fun conformed(registry: Registry): Command {
        val definition = registry.command(name)?.takeIf { it.engine == null } ?: return this
        val members = (args as? Json.Obj)?.members ?: return this
        return copy(args = Json.Obj(members.map { (key, value) -> key to (definition.args[key]?.domain?.conformed(value) ?: value) }))
    }
}

data class Intent(val scope: ScopeRef, val n: Long? = null, val deltas: List<Delta> = emptyList(),
    val guards: List<Guard> = emptyList(), val command: Command? = null, val gestureId: String? = null) {
    constructor(json: Json) : this(ScopeRef(json.member("scope")), json["n"]?.long(), json["d"]?.arr()?.map(::Delta) ?: emptyList(),
        json["guard"]?.arr()?.map(::Guard) ?: emptyList(), json["cmd"]?.let(::Command), json["gestureId"]?.str())
    val json: Json get() = Json.Obj(buildList {
        add("scope" to scope.json); n?.let { add("n" to Json.of(it)) }
        if (deltas.isNotEmpty()) add("d" to Json.Arr(deltas.map { it.json }))
        if (guards.isNotEmpty()) add("guard" to Json.Arr(guards.map { it.json }))
        command?.let { add("cmd" to it.json) }; gestureId?.let { add("gestureId" to Json.of(it)) }
    })
    // What the server deduplicates a resent `n` by (§6.2).
    val digest: String get() = Sha256.hex(json.jcs.encodeToByteArray())

    // §7.4 conformance: the intent without the names the replica's registry retires, whatever registry it was committed under. Each delta
    // conformed, and gone once it writes nothing; a guard gone with its retired field; the command conformed. Pure and idempotent.
    fun conformed(registry: Registry): Intent = copy(
        deltas = deltas.map { it.conformed(registry) }.filter(Delta::writes),
        guards = guards.filter { guard -> registry.type(guard.key.type)?.let { guard.field !in it.retired } ?: true },
        command = command?.conformed(registry))
}

fun <V> readMap(json: Json?, decode: (Json) -> V): Map<String, V> = json?.obj()?.mapValues { (name, value) ->
    if (name.any { it.code !in 32..126 }) throw JsonError("map-name")
    decode(value)
} ?: emptyMap()

val Registry.governingType: TypeDef? get() = types.firstOrNull { it.json["governs"]?.str() == "tree" }
// The scopes the record `key` governs: a tree's own scope and its owner's overlay of it; none for another type.
fun Registry.governedScopes(key: RecordKey): List<ScopeRef> {
    if (type(key.type)?.json?.get("governs")?.str() != "tree") return emptyList()
    val id = key.id.string ?: throw IllegalStateException("governing-id")
    return listOf(ScopeRef.tree(id), ScopeRef.overlay(id))
}
fun Registry.scopeKind(scope: ScopeRef): String? {
    try { ScopeRef(scope.text) } catch (_: JsonError) { return null }
    return when (val kind = scope.kind) {
        is ScopeRef.Kind.Product -> if (kind.name in products) "product:${kind.name}" else null
        is ScopeRef.Kind.Tree -> "tree"
        is ScopeRef.Kind.Overlay -> "overlay"
        is ScopeRef.Kind.Device -> null
    }
}
fun Registry.product(scope: ScopeRef): String? = when (val kind = scope.kind) {
    is ScopeRef.Kind.Product -> kind.name.takeIf { it in products }
    is ScopeRef.Kind.Device -> kind.product.takeIf { it in products }
    else -> governingType?.scope?.removePrefix("product:")
}
fun Registry.governingRecord(scope: ScopeRef): Pair<RecordKey, ScopeRef>? {
    val tree = scope.tree ?: return null
    val type = governingType ?: return null
    return RecordKey(type.name, RecordID(tree)) to ScopeRef.product(type.scope.removePrefix("product:"))
}
fun Registry.scopeOfType(type: String, from: ScopeRef): ScopeRef? = when (val scope = type(type)?.scope) {
    "tree" -> from.tree?.let(ScopeRef::tree)
    "overlay" -> from.tree?.let(ScopeRef::overlay)
    null -> null
    else -> ScopeRef.product(scope.removePrefix("product:"))
}
fun Registry.lives(type: String, scope: ScopeRef): Boolean = scopeKind(scope)?.let { it == type(type)?.scope } ?: false
