package works.windmill.sync.api

import works.windmill.sync.core.*

typealias RecordID = works.windmill.sync.core.RecordID
typealias Command = works.windmill.sync.core.Command

data class RecordRef(val type: String, val id: RecordID) { val key: RecordKey get() = RecordKey(type, id) }
data class RegisterRef(val type: String, val id: RecordID, val field: String) { val key: RecordKey get() = RecordKey(type, id) }
data class OrderAnchor(val field: String, val below: RecordID?)

sealed interface NewID {
    data object Minted : NewID
    data class Seeded(val seed: String, val ordinal: Long) : NewID
    data class Derived(val label: String) : NewID
    data class Given(val id: RecordID) : NewID
}

data class TextEdit(var text: String, var editedFrom: String? = null)

data class Change(val type: String, val operation: Operation, val values: Map<String, Json> = emptyMap(),
    val texts: Map<String, TextEdit> = emptyMap(), val anchor: OrderAnchor? = null, val serials: Map<String, Json> = emptyMap()) {
    sealed interface Operation {
        data class Create(val id: NewID) : Operation
        data class Update(val id: RecordID) : Operation
        data class Delete(val id: RecordID) : Operation
        data class Revive(val id: RecordID) : Operation
        data class Put(val id: RecordID, val present: Boolean?) : Operation
        data class Write(val id: RecordID) : Operation
        data class Move(val id: RecordID) : Operation
    }
    val id: RecordID? get() = when (val op = operation) {
        is Operation.Create -> (op.id as? NewID.Given)?.id
        is Operation.Update -> op.id; is Operation.Delete -> op.id; is Operation.Revive -> op.id
        is Operation.Put -> op.id; is Operation.Write -> op.id; is Operation.Move -> op.id
    }
    companion object {
        fun create(type: String, id: NewID = NewID.Minted, values: Map<String, Json> = emptyMap(), texts: Map<String, TextEdit> = emptyMap(), anchor: OrderAnchor? = null): Change = Change(type, Operation.Create(id), values, texts, anchor)
        fun update(type: String, id: RecordID, values: Map<String, Json> = emptyMap(), texts: Map<String, TextEdit> = emptyMap()): Change = Change(type, Operation.Update(id), values, texts)
        fun delete(type: String, id: RecordID): Change = Change(type, Operation.Delete(id))
        fun revive(type: String, id: RecordID, values: Map<String, Json> = emptyMap()): Change = Change(type, Operation.Revive(id), values)
        fun put(type: String, id: RecordID, present: Boolean?, values: Map<String, Json> = emptyMap(), texts: Map<String, TextEdit> = emptyMap()): Change = Change(type, Operation.Put(id, present), values, texts)
        fun write(type: String, id: RecordID, values: Map<String, Json> = emptyMap(), texts: Map<String, TextEdit> = emptyMap()): Change = Change(type, Operation.Write(id), values, texts)
        fun move(type: String, id: RecordID, to: OrderAnchor): Change = Change(type, Operation.Move(id), anchor = to)
    }
}

// An opted command's prediction of one scope it changes (§7.1 step 4).
data class ScopedPrediction(val scope: ScopeRef, val changes: List<Change>)

data class DeviceWrite(val key: String, val value: Json?)
data class Gesture(var changes: List<Change>, var atomic: Boolean = false, var hold: Boolean = false,
    var guards: List<RegisterRef> = emptyList(), var retire: List<RecordRef> = emptyList(), var supersede: List<String> = emptyList(),
    var command: Command? = null, var predict: List<Change> = emptyList(), var local: List<DeviceWrite> = emptyList(), var gestureId: String? = null,
    var holdMs: Long = Constants.HOLD_MS, var scopedPredict: List<ScopedPrediction>? = null)

sealed interface CommitOutcome {
    data class Committed(val receipt: CommitReceipt) : CommitOutcome
    data class Refused(val code: RefusalCode, val detail: Json?, val notice: String? = null) : CommitOutcome
}

// An act's request; `undo` opts named segments into Undo after the hold (K-3), each by its index among `scopes`, and `undoLocal` names
// the device rows the act writes that its Undo takes back.
data class ActRequest(val scopes: List<ScopeRef>, val hold: Boolean = false, val gestureId: String? = null,
    val holdMs: Long = works.windmill.sync.core.Constants.HOLD_MS, val undo: List<UndoSegment>? = null, val undoLocal: List<String> = emptyList())
// One act segment's Undo recipes, by the segment's index; a Redo's explicit slots replace a source's recipes by the same index, and its
// `local` device rows replace the rows the inverted act journaled.
data class UndoSegment(val index: Int, val recipes: List<UndoRecipe>, val local: List<DeviceWrite> = emptyList())
// What an Undo or Redo of an act has come to (§7.3 Undo of an act).
sealed interface InverseResult {
    val json: Json
    // A wholly held act cancelled in place; `changed` says whether anything drawn changed.
    data class Cancelled(val requestId: String, val inverseActId: String, val changed: Boolean) : InverseResult {
        override val json: Json get() = Json.objectOf("kind" to Json.of("cancelled"), "requestId" to Json.of(requestId), "inverseActId" to Json.of(inverseActId), "changed" to Json.of(changed))
    }
    // Reserved and projected, not yet answered by the server; a transport failure stays here.
    data class Pending(val requestId: String, val inverseActId: String, val localChanged: Boolean) : InverseResult {
        override val json: Json get() = Json.objectOf("kind" to Json.of("pending"), "requestId" to Json.of(requestId), "inverseActId" to Json.of(inverseActId), "localChanged" to Json.of(localChanged))
    }
    // Every slot answered: `changed` from accepted effects, the counts over every conditional operation.
    data class Settled(val requestId: String, val inverseActId: String, val changed: Boolean, val appliedCount: Int, val skippedCount: Int) : InverseResult {
        override val json: Json get() = Json.objectOf("kind" to Json.of("settled"), "requestId" to Json.of(requestId), "inverseActId" to Json.of(inverseActId),
            "changed" to Json.of(changed), "appliedCount" to Json.of(appliedCount), "skippedCount" to Json.of(skippedCount))
    }
    data class Unavailable(val requestId: String?, val reason: String) : InverseResult {
        override val json: Json get() = Json.objectOf("kind" to Json.of("unavailable"), "requestId" to (requestId?.let(Json::of) ?: Json.Null), "reason" to Json.of(reason))
    }
    companion object {
        operator fun invoke(json: Json): InverseResult = when (json.member("kind").str()) {
            "cancelled" -> Cancelled(json.member("requestId").str(), json.member("inverseActId").str(), json.member("changed").bool())
            "pending" -> Pending(json.member("requestId").str(), json.member("inverseActId").str(), json.member("localChanged").bool())
            "settled" -> Settled(json.member("requestId").str(), json.member("inverseActId").str(), json.member("changed").bool(),
                json.member("appliedCount").long(0).toInt(), json.member("skippedCount").long(0).toInt())
            else -> Unavailable(json.member("requestId").orNull()?.str(), json.member("reason").str())
        }
    }
}
data class ScopedGesture(val scope: ScopeRef, val gesture: Gesture)
data class ActSegmentReceipt(val scope: ScopeRef, val stamp: Stamp?, val localIds: List<String>, val ids: List<RecordID?> = emptyList())
data class ActReceipt(val gestureId: String, val segments: List<ActSegmentReceipt>, val retired: List<String> = emptyList(),
    val superseded: List<String> = emptyList(), val releaseAt: Long? = null) {
    val localIds: List<String> get() = segments.flatMap { it.localIds }
}
sealed interface ActCommitOutcome {
    data class Committed(val receipt: ActReceipt) : ActCommitOutcome
    data class Refused(val segment: Int, val code: RefusalCode, val detail: Json?) : ActCommitOutcome
}

data class CommitReceipt(val gestureId: String, val stamp: Stamp, val localIds: List<String>, val ids: List<RecordID?>,
    val releaseAt: Long?, val retired: List<String>, val superseded: List<String> = emptyList())
enum class ViewMode { drawn, stored }
data class TextValue(val text: String, val merged: Boolean, val pending: Boolean)
data class Record(val type: String, val id: RecordID, val life: Life?, val born: Stamp?, val values: Map<String, Json>,
    val texts: Map<String, TextValue>, val serials: Map<String, Json>, val rc: Long?, val ru: Long?,
    val isVisible: Boolean, val isPending: Boolean, val isHeld: Boolean)
// A refused entry's content, kept whole: an opted command's projections by scope, and the scope each dependent part was committed in.
data class NoticeContent(var deltas: List<Delta> = emptyList(), var command: Command? = null, var dependents: List<NoticeContent> = emptyList(),
    var predictions: List<ScopedDeltas>? = null, var scope: ScopeRef? = null)
data class Notice(val id: String, val product: String, val scope: ScopeRef, val code: RefusalCode, val detail: Json?,
    val content: NoticeContent, val at: Long, val isDismissed: Boolean = false)
data class UndoOffer(val id: String, val scope: ScopeRef, val releaseAt: Long)

typealias IntentResultDeviceWrites = (Intent, PushResult, String, String, Map<String, Json>) -> List<DeviceWrite>
typealias PendingDeviceWork = (String, Map<String, Json>) -> List<String>
