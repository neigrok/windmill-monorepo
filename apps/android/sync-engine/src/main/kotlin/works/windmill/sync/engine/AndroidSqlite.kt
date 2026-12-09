package works.windmill.sync.engine

import android.content.ContentValues
import android.database.DatabaseErrorHandler
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteException
import android.os.Build
import java.io.File
import works.windmill.sync.core.*

internal class AndroidSqliteStore(private val db: SQLiteDatabase, private val registry: Registry) : EngineStore {
    init {
        db.setForeignKeyConstraintsEnabled(true)
        if (Build.VERSION.SDK_INT >= 30) db.execPerConnectionSQL("PRAGMA synchronous=FULL", null)
        else {
            if (Build.VERSION.SDK_INT < 28) {
                db.disableWriteAheadLogging()
                db.rawQuery("PRAGMA journal_mode=DELETE", null).use { if (!it.moveToFirst() || it.getString(0) != "delete") throw StoreFailure() }
            }
            db.execSQL("PRAGMA synchronous=FULL")
        }
        db.rawQuery("PRAGMA busy_timeout=5000", null).use { it.moveToFirst() }
        if (db.version !in 0..2) throw StoreFailure()
        if (db.version == 0) transaction {
            if (scalar("SELECT 1 FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name<>'android_metadata' LIMIT 1") != null) throw StoreFailure()
            for (sql in schema + journalSchema) db.execSQL(sql)
            db.version = 2
        }
        // Version 2 adds the journal of reversible acts (K-3) beside an unchanged version 1 store: it starts empty.
        if (db.version == 1) transaction {
            for (sql in journalSchema) db.execSQL(sql)
            db.version = 2
        }
        val version = scalar("SELECT ref_index_version FROM device WHERE id=1")?.toLong()
        if (version != null && version != registry.version) transaction {
            db.execSQL("DELETE FROM set_ref")
            db.rawQuery("SELECT row_set,payload FROM set_row", null).use { rows ->
                while (rows.moveToNext()) {
                    val row = Row(Json.parse(rows.getString(1)))
                    index(rows.getLong(0), row)
                    db.update("set_row", values("visible" to isVisible(registry.type(row.key.type), row.lattice,
                        row.texts.mapValues { TextValueState(it.value.text, it.value.merged, false) })), "row_set=? AND type=? AND id=?",
                        arrayOf(rows.getLong(0).toString(), row.key.type, row.key.id.text))
                }
            }
            db.execSQL("UPDATE device SET ref_index_version=? WHERE id=1", arrayOf(registry.version))
        }
    }
    private fun scalar(sql: String, args: Array<String> = emptyArray()): String? = db.rawQuery(sql, args).use { cursor ->
        if (cursor.moveToFirst() && !cursor.isNull(0)) cursor.getString(0) else null
    }
    private fun parsed(text: String): Json? = try { Json.parse(text) } catch (_: IllegalArgumentException) { null }
    private fun decode(sql: String, args: Array<String> = emptyArray()): List<Json> = guarded {
        db.rawQuery(sql, args).use { cursor -> buildList { while (cursor.moveToNext()) add(Json.parse(cursor.getString(0))) } }
    }
    private inline fun <T> guarded(body: () -> T): T = try { body() }
        catch (failure: SQLiteException) { throw StoreFailure(failure) }
        catch (failure: IllegalArgumentException) { throw StoreFailure(failure) }
    private fun handle(replica: String): Long = scalar("SELECT handle FROM replica WHERE id=?", arrayOf(replica))?.toLong() ?: throw StoreFailure()
    private fun values(vararg fields: Pair<String, Any?>): ContentValues = ContentValues().apply {
        for ((key, value) in fields) when (value) {
            null -> putNull(key)
            is String -> put(key, value)
            is Long -> put(key, value)
            is Int -> put(key, value)
            is Boolean -> put(key, if (value) 1 else 0)
            is ByteArray -> put(key, value)
            else -> error("sqlite-value")
        }
    }
    private fun insert(table: String, value: ContentValues) { if (db.insertOrThrow(table, null, value) == -1L) throw StoreFailure() }
    override fun metadata(): Json = guarded {
        val device = decode("SELECT payload FROM device WHERE id=1").singleOrNull() ?: throw StoreFailure()
        val active = scalar("SELECT r.id FROM device d JOIN replica r ON d.active_replica=r.handle WHERE d.id=1")
        val replicas = buildList {
            db.rawQuery("SELECT handle FROM replica ORDER BY id", null).use { cursor -> while (cursor.moveToNext()) add(stored(cursor.getLong(0))) }
        }
        Json.Obj(buildList {
            if (device.obj().isNotEmpty()) add("meta" to device)
            add("active" to (active?.let(Json::of) ?: Json.Null)); add("replicas" to Json.Arr(replicas))
        })
    }
    // The replica of `handle` as the store holds it, in its JSON.
    private fun stored(handle: Long): Json {
        val id = handle.toString()
        val parts = mutableListOf("meta" to (decode("SELECT payload FROM replica WHERE handle=?", arrayOf(id)).singleOrNull() ?: throw StoreFailure()))
        val outbox = decode("SELECT payload FROM outbox WHERE replica=? ORDER BY commit_order", arrayOf(id))
        // A notice whose payload does not parse stands in the replica as its id beside that payload's text, which decodes as no
        // notice (engine.md §7.6); its row is written only as stored (`syncNotices`).
        val notices = buildList {
            db.rawQuery("SELECT id,payload FROM notice WHERE replica=? ORDER BY rowid", arrayOf(id)).use { rows ->
                while (rows.moveToNext()) add(parsed(rows.getString(1))
                    ?: Json.objectOf("id" to Json.of(rows.getString(0)), "unparsed" to Json.of(rows.getString(1))))
            }
        }
        if (outbox.isNotEmpty()) parts.add("outbox" to Json.Arr(outbox))
        if (notices.isNotEmpty()) parts.add("notices" to Json.Arr(notices))
        for ((name, table) in listOf("cursors" to "cursor", "known" to "known_scope")) {
            val entries = buildList {
                db.rawQuery("SELECT scope,payload FROM $table WHERE replica=? ORDER BY scope", arrayOf(id)).use { rows ->
                    while (rows.moveToNext()) add(rows.getString(0) to Json.parse(rows.getString(1)))
                }
            }
            if (entries.isNotEmpty()) parts.add(name to Json.Obj(entries))
        }
        val spent = buildMap<String, MutableList<Json>> {
            db.rawQuery("SELECT scope,payload FROM spent WHERE replica=? ORDER BY scope,type,id", arrayOf(id)).use { rows ->
                while (rows.moveToNext()) getOrPut(rows.getString(0)) { mutableListOf() }.add(Json.parse(rows.getString(1)))
            }
        }
        if (spent.isNotEmpty()) parts.add("spentIds" to Json.Obj(spent.map { it.key to Json.Arr(it.value) }))
        val local = buildMap<String, MutableList<Pair<String, Json>>> {
            db.rawQuery("SELECT product,key,value FROM device_row WHERE replica=? ORDER BY product,key", arrayOf(id)).use { rows ->
                while (rows.moveToNext()) getOrPut(rows.getString(0)) { mutableListOf() }.add(rows.getString(1) to Json.parse(rows.getString(2)))
            }
        }
        if (local.isNotEmpty()) parts.add("device" to Json.Obj(local.map { it.key to Json.Obj(it.value) }))
        val staging = buildList {
            db.rawQuery("SELECT scope,payload FROM row_set WHERE replica=? AND role='staging' ORDER BY scope", arrayOf(id)).use { sets ->
                while (sets.moveToNext()) {
                    val payload = if (sets.isNull(1)) Json.objectOf() else Json.parse(sets.getString(1))
                    add(sets.getString(0) to payload)
                }
            }
        }
        if (staging.isNotEmpty()) parts.add("staging" to Json.Obj(staging))
        for (journal in journalTables) {
            val records = decode("SELECT payload FROM ${journal.table} WHERE replica=? ORDER BY ${journal.column}", arrayOf(id))
            if (records.isNotEmpty()) parts.add(journal.member to Json.Arr(records))
        }
        return Json.Obj(parts)
    }
    // Writes the replica's rows of `table`, keyed by `key`, that `changes` names: those gone are deleted; with `vacated`, every changed row the
    // store holds then takes those columns, so a unique index over some of the rows never meets two on one value mid-write, whatever order
    // they change in; and then each changed row is written.
    private fun <T> write(table: String, replica: Long, key: String, changes: Map<String, Changed<T>>, vacated: ContentValues? = null,
        put: (String, T) -> ContentValues) {
        fun where(id: String) = arrayOf(replica.toString(), id)
        for ((id, change) in changes) if (change.next == null) db.delete(table, "replica=? AND $key=?", where(id))
        if (vacated != null) for ((id, change) in changes) if (change.previous != null && change.next != null) db.update(table, vacated, "replica=? AND $key=?", where(id))
        for ((id, change) in changes) {
            val columns = put(id, change.next ?: continue)
            if (change.previous == null) insert(table, columns) else db.update(table, columns, "replica=? AND $key=?", where(id))
        }
    }
    // Writes the replica's notice rows as `notices` holds them (engine.md §7.6). A notice that decodes is written from its parts where it
    // changed. A row that does not decode is never rewritten or deleted: a stored one stays as it is, one a leaving replica stored is
    // written as it stored it, and one only the replica holds is written as it holds it, its columns read where they are of their type.
    // A notice with no string id names no row and is passed over.
    private fun syncNotices(replica: Long, notices: List<Json>, leaving: Map<String, ContentValues>) {
        val stored = buildMap {
            db.rawQuery("SELECT id,payload FROM notice WHERE replica=?", arrayOf(replica.toString())).use { rows ->
                while (rows.moveToNext()) put(rows.getString(0), rows.getString(1))
            }
        }
        val wanted = notices.mapNotNull { notice -> (notice["id"] as? Json.Str)?.let { it.value to notice } }.toMap()
        val decodes = { payload: String -> parsed(payload)?.let { StoredNotice.decode(it, registry) } != null }
        for ((id, payload) in stored) if (id !in wanted && decodes(payload)) db.delete("notice", "replica=? AND id=?", arrayOf(replica.toString(), id))
        for ((id, notice) in wanted) {
            val decoded = StoredNotice.decode(notice, registry)
            if (decoded == null) {
                if (id in stored) continue
                val text = { key: String -> (notice[key] as? Json.Str)?.value ?: "" }
                insert("notice", leaving[id]?.let { row -> ContentValues(row).apply { put("replica", replica) } } ?: values("id" to id, "replica" to replica,
                    "scope" to text("scope"), "code" to text("code"), "at" to ((notice["at"] as? Json.Num)?.value?.toLong() ?: 0L),
                    "dismissed" to ((notice["dismissed"] as? Json.Bool)?.value ?: false), "payload" to notice.jcs))
                continue
            }
            if (stored[id] == notice.jcs || stored[id]?.let(decodes) == false) continue
            val columns = values("id" to id, "replica" to replica, "scope" to decoded.scope.text, "code" to decoded.code.text, "at" to decoded.at,
                "dismissed" to decoded.dismissed, "payload" to notice.jcs)
            if (stored[id] == null) insert("notice", columns) else db.update("notice", columns, "replica=? AND id=?", arrayOf(replica.toString(), id))
        }
    }
    override fun metadata(value: Json) = guarded { metadata(DeviceChange(DeviceState(Json.objectOf("active" to Json.Null)), DeviceState(value))) }
    override fun metadata(change: DeviceChange) = guarded {
        val ids = change.replicas.map { it.replica.id }.toSet()
        val held = buildMap {
            db.rawQuery("SELECT id,handle FROM replica", null).use { rows -> while (rows.moveToNext()) put(rows.getString(0), rows.getLong(1)) }
        }
        // The notice rows of a replica that goes, as stored: one a staying replica now holds (a sign-in adopts the anon replica's) is
        // written to it byte for byte, whether or not it decodes.
        val leaving = buildMap {
            for ((id, number) in held) if (id !in ids) db.rawQuery("SELECT id,scope,code,at,dismissed,payload FROM notice WHERE replica=?",
                arrayOf(number.toString())).use { rows ->
                while (rows.moveToNext()) put(rows.getString(0), values("id" to rows.getString(0), "scope" to rows.getString(1), "code" to rows.getString(2),
                    "at" to rows.getLong(3), "dismissed" to (rows.getLong(4) == 1L), "payload" to rows.getString(5)))
            }
        }
        for ((id, number) in held) if (id !in ids) {
            purgeReplica(id)
            db.delete("replica", "handle=?", arrayOf(number.toString()))
        }
        for (written in change.replicas) {
            val replica = written.replica
            val id = replica.id
            val number = held[id]
            // A replica the transaction did not start with that the store holds, a re-identified one under its new id, changed against what the store holds of it.
            val parts = if (written.previous == null && number != null) ReplicaChange(ReplicaState(stored(number)), replica) else written
            val columns = values("id" to id, "state" to replica.state, "account" to replica.account, "payload" to replica.meta.jcs)
            if (number == null) insert("replica", columns) else db.update("replica", columns, "handle=?", arrayOf(number.toString()))
            val selected = number ?: handle(id)
            // A changed entry first leaves outbox_n, holding no n and no result as `ready` must: sent entries a transaction numbers again
            // (§7.4) then never meet on one n mid-write.
            write("outbox", selected, "local_id", parts.outbox, vacated = values("state" to "ready", "n" to null, "result_seq" to null)) { localId, entry ->
                db.delete("outbox_touch", "local_id=?", arrayOf(localId))
                val json = entry.json
                values("local_id" to localId, "replica" to selected, "gesture_id" to json.member("gestureId").str(), "lineage" to json.member("lineage").str(),
                    "scope" to json.member("scope").str(), "state" to json.member("state").str(), "commit_order" to json.member("commitOrder").long(),
                    "release_at" to json.member("releaseAt").long(), "n" to json["n"]?.long(), "result_seq" to json["resultSeq"]?.long(), "payload" to json.jcs)
            }
            for ((localId, entry) in parts.outbox) for (effect in (entry.next ?: continue).effects) for (key in effect.deltas.map { it.key }.distinct())
                db.insertWithOnConflict("outbox_touch", null, values("local_id" to localId, "scope" to effect.scope.text, "type" to key.type, "id" to key.id.text), SQLiteDatabase.CONFLICT_IGNORE)
            if (parts.notices) syncNotices(selected, replica.notices, leaving)
            for (journal in journalTables) write(journal.table, selected, journal.column, journal.changes(parts)) { record, payload ->
                values("replica" to selected, journal.column to record, "payload" to payload.jcs)
            }
            write("cursor", selected, "scope", parts.cursors) { scope, payload -> values("replica" to selected, "scope" to scope, "payload" to payload.jcs) }
            write("known_scope", selected, "scope", parts.known) { scope, payload -> values("replica" to selected, "scope" to scope, "kind" to payload.str(), "payload" to payload.jcs) }
            // A spent id is a row of its own, keyed by its scope and record.
            fun spent(scope: String, rows: Json?) = rows?.arr().orEmpty().associateBy { row -> Json.array(Json.of(scope), row.recordKey.json).jcs }
            val spentIds = buildMap { for ((scope, rows) in parts.spent) putAll(ReplicaChange.changed(spent(scope, rows.previous), spent(scope, rows.next))) }
            write("spent", selected, "key", spentIds) { key, row ->
                values("replica" to selected, "key" to key, "scope" to Json.parse(key).arr().first().str(), "type" to row.recordKey.type,
                    "id" to row.recordKey.id.text, "payload" to row.jcs)
            }
            // Device rows have arbitrary JSON values, not an entry envelope; each is a row of its own, keyed by its product and key.
            for ((product, rows) in parts.device) for ((key, row) in ReplicaChange.changed(rows.previous?.obj().orEmpty(), rows.next?.obj().orEmpty())) {
                val where = arrayOf(selected.toString(), product, key)
                val next = row.next
                if (next == null) db.delete("device_row", "replica=? AND product=? AND key=?", where)
                else if (row.previous == null) insert("device_row", values("replica" to selected, "product" to product, "key" to key, "value" to next.jcs))
                else db.update("device_row", values("replica" to selected, "product" to product, "key" to key, "value" to next.jcs), "replica=? AND product=? AND key=?", where)
            }
            // The store's own staging calls begin and drop staging row sets inside the transaction, so each replica's are written as it holds them.
            val oldStaged = buildSet {
                db.rawQuery("SELECT scope FROM row_set WHERE replica=? AND role='staging'", arrayOf(selected.toString())).use { rows -> while (rows.moveToNext()) add(rows.getString(0)) }
            }
            for (scope in oldStaged) if (scope !in replica.staging) dropStaging(id, ScopeRef(scope))
            for ((scopeText, stage) in replica.staging) {
                val scope = ScopeRef(scopeText)
                val set = rowSet(id, scope, true, true)!!
                db.update("row_set", values("payload" to stage.with("rows" to null).jcs), "id=?", arrayOf(set.toString()))
                if (stage["rows"] == null) continue
                val current = setRows(set).associateBy { it.key }
                val wanted = stage.items("rows").map(::Row).associateBy { it.key }
                for (key in current.keys) if (key !in wanted) removeIn(set, key)
                for ((key, row) in wanted) if (current[key] != row) putIn(set, row)
            }
        }
        val active = change.after.active?.let(::handle) ?: throw StoreFailure()
        val columns = values("id" to 1, "active_replica" to active, "payload" to change.after.meta.jcs, "ref_index_version" to registry.version)
        // The replace is a single statement, so aborts cannot publish a partially changed active replica.
        if (db.insertWithOnConflict("device", null, columns, SQLiteDatabase.CONFLICT_REPLACE) == -1L) throw StoreFailure()
    }
    private fun rowSet(replica: String, scope: ScopeRef, staging: Boolean = false, create: Boolean = false): Long? {
        val selected = handle(replica)
        val role = if (staging) "staging" else "confirmed"
        val found = scalar("SELECT id FROM row_set WHERE replica=? AND scope=? AND role=?", arrayOf(selected.toString(), scope.text, role))?.toLong()
        if (found != null || !create) return found
        return db.insertOrThrow("row_set", null, values("replica" to selected, "scope" to scope.text, "role" to role))
    }
    // A row's key is its type and its id's JCS, and RecordKey orders both by their UTF-8 bytes, as SQLite's BINARY collation orders text: the
    // primary key gives a set's rows in key order.
    private fun setRows(set: Long, type: String? = null): List<Row> = if (type == null)
        decode("SELECT payload FROM set_row WHERE row_set=? ORDER BY type,id", arrayOf(set.toString())).map(::Row)
        else decode("SELECT payload FROM set_row WHERE row_set=? AND type=? ORDER BY id", arrayOf(set.toString(), type)).map(::Row)
    override fun row(replica: String, scope: ScopeRef, key: RecordKey): Row? = guarded {
        rowSet(replica, scope)?.let { set -> decode("SELECT payload FROM set_row WHERE row_set=? AND type=? AND id=?", arrayOf(set.toString(), key.type, key.id.text)).firstOrNull()?.let(::Row) }
    }
    override fun rows(replica: String, scope: ScopeRef, type: String?) = guarded { rowSet(replica, scope)?.let { setRows(it, type) } ?: emptyList() }
    override fun matching(replica: String, scope: ScopeRef, type: String, field: String, value: RecordID): List<Row> = guarded {
        rowSet(replica, scope)?.let { set -> decode(
            "SELECT r.payload FROM set_ref i JOIN set_row r ON r.row_set=i.row_set AND r.type=i.type AND r.id=i.id WHERE i.row_set=? AND i.type=? AND i.field=? AND i.target=? ORDER BY i.id",
            arrayOf(set.toString(), type, field, value.text)).map(::Row) } ?: emptyList()
    }
    override fun scopes(replica: String): Set<ScopeRef> = guarded {
        db.rawQuery("SELECT DISTINCT s.scope FROM row_set s JOIN set_row r ON r.row_set=s.id WHERE s.replica=? AND s.role='confirmed'", arrayOf(handle(replica).toString())).use { cursor ->
            buildSet { while (cursor.moveToNext()) add(ScopeRef(cursor.getString(0))) }
        }
    }
    override fun holdsScope(replica: String, scope: ScopeRef): Boolean = guarded { rowSet(replica, scope) != null || rowSet(replica, scope, staging = true) != null }
    override fun hasRows(replica: String, scope: ScopeRef): Boolean = guarded {
        rowSet(replica, scope)?.let { scalar("SELECT 1 FROM set_row WHERE row_set=? LIMIT 1", arrayOf(it.toString())) != null } ?: false
    }
    private fun index(set: Long, row: Row) {
        for ((name, field) in registry.type(row.key.type)?.fields.orEmpty()) {
            if (field.ref == null) continue
            val value = row.lattice.fields[name]?.value as? Json.Str ?: continue
            insert("set_ref", values("row_set" to set, "type" to row.key.type, "field" to name, "target" to value.jcs, "id" to row.key.id.text))
        }
    }
    private fun putIn(set: Long, row: Row) {
        removeIn(set, row.key)
        val visible = isVisible(registry.type(row.key.type), row.lattice, row.texts.mapValues { TextValueState(it.value.text, it.value.merged, false) })
        val json = row.json
        insert("set_row", values("row_set" to set, "type" to row.key.type, "id" to row.key.id.text, "seq" to row.seq, "visible" to visible,
            "payload" to json.jcs, "hash" to ScopeDigest.row(json).bytes))
        index(set, row)
    }
    private fun removeIn(set: Long, key: RecordKey) {
        val args = arrayOf(set.toString(), key.type, key.id.text)
        db.delete("set_ref", "row_set=? AND type=? AND id=?", args)
        db.delete("set_row", "row_set=? AND type=? AND id=?", args)
    }
    override fun put(replica: String, scope: ScopeRef, row: Row) = guarded { putIn(rowSet(replica, scope, create = true)!!, row) }
    override fun remove(replica: String, scope: ScopeRef, key: RecordKey) = guarded { rowSet(replica, scope)?.let { removeIn(it, key) }; Unit }
    override fun reidentify(oldId: String, newId: String) = guarded {
        val number = handle(oldId)
        val meta = decode("SELECT payload FROM replica WHERE handle=?", arrayOf(number.toString())).single().with("replica" to Json.of(newId))
        if (db.update("replica", values("id" to newId, "payload" to meta.jcs), "handle=?", arrayOf(number.toString())) != 1) throw StoreFailure()
    }
    override fun forgetScope(replica: String, scope: ScopeRef) = guarded {
        db.execSQL("UPDATE row_set SET role=NULL WHERE replica=? AND scope=? AND role IS NOT NULL", arrayOf<Any>(handle(replica), scope.text))
    }
    override fun purgeReplica(replica: String) = guarded {
        db.execSQL("UPDATE row_set SET role=NULL WHERE replica=? AND role IS NOT NULL", arrayOf(handle(replica)))
    }
    override fun beginStaging(replica: String, scope: ScopeRef) = guarded { dropStaging(replica, scope); rowSet(replica, scope, true, true); Unit }
    override fun putStaging(replica: String, scope: ScopeRef, row: Row) = guarded { putIn(rowSet(replica, scope, true) ?: throw StoreFailure(), row) }
    override fun removeStaging(replica: String, scope: ScopeRef, key: RecordKey) = guarded { removeIn(rowSet(replica, scope, true) ?: throw StoreFailure(), key) }
    override fun stagingRows(replica: String, scope: ScopeRef): List<Row> = guarded { rowSet(replica, scope, true)?.let(::setRows) ?: emptyList() }
    override fun stagingRow(replica: String, scope: ScopeRef, key: RecordKey): Row? = guarded {
        rowSet(replica, scope, true)?.let { decode("SELECT payload FROM set_row WHERE row_set=? AND type=? AND id=?", arrayOf(it.toString(), key.type, key.id.text)).firstOrNull()?.let(::Row) }
    }
    override fun swapStaging(replica: String, scope: ScopeRef) = guarded {
        val selected = handle(replica)
        val next = rowSet(replica, scope, true) ?: throw StoreFailure()
        db.execSQL("UPDATE row_set SET role=NULL WHERE replica=? AND scope=? AND role='confirmed'", arrayOf<Any>(selected, scope.text))
        db.execSQL("UPDATE row_set SET role='confirmed',payload=NULL WHERE id=?", arrayOf(next))
    }
    override fun dropStaging(replica: String, scope: ScopeRef) = guarded {
        db.execSQL("UPDATE row_set SET role=NULL WHERE replica=? AND scope=? AND role='staging'", arrayOf<Any>(handle(replica), scope.text))
    }
    override fun releasedRows(): Int = guarded { scalar("SELECT COUNT(*) FROM set_row r JOIN row_set s ON s.id=r.row_set WHERE s.role IS NULL")!!.toInt() }
    override fun sweepReleased(limit: Int): Boolean = guarded {
        require(limit > 0)
        var left = limit
        var setsLeft = limit
        while (left > 0 && setsLeft-- > 0) {
            val set = scalar("SELECT id FROM row_set WHERE role IS NULL ORDER BY id LIMIT 1")?.toLong() ?: return@guarded false
            val keys = buildList {
                db.rawQuery("SELECT type,id FROM set_row WHERE row_set=? ORDER BY type,id LIMIT ?", arrayOf(set.toString(), left.toString())).use { rows ->
                    while (rows.moveToNext()) add(RecordKey(rows.getString(0), RecordID.fromText(rows.getString(1))))
                }
            }
            for (key in keys) removeIn(set, key)
            left -= keys.size
            if (scalar("SELECT 1 FROM set_row WHERE row_set=? LIMIT 1", arrayOf(set.toString())) == null) db.delete("row_set", "id=?", arrayOf(set.toString()))
        }
        scalar("SELECT 1 FROM row_set WHERE role IS NULL LIMIT 1") != null
    }
    override fun <T> transaction(body: () -> T): T = guarded {
        if (db.inTransaction()) throw StoreFailure()
        db.beginTransaction()
        try { body().also { db.setTransactionSuccessful() } } finally { db.endTransaction() }
    }
    override fun <T> read(body: () -> T): T = if (db.inTransaction()) guarded(body) else transaction(body)
    override fun close() = db.close()
    companion object {
        private val schema = listOf(
            "CREATE TABLE replica(handle INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,state TEXT NOT NULL CHECK(state IN ('anon','bound','dormant')),account TEXT,payload TEXT NOT NULL,CHECK((state='anon')=(account IS NULL)))",
            "CREATE UNIQUE INDEX replica_one_anon ON replica(state) WHERE state='anon'",
            "CREATE UNIQUE INDEX replica_one_bound ON replica(state) WHERE state='bound'",
            "CREATE UNIQUE INDEX replica_per_account ON replica(account) WHERE account IS NOT NULL",
            "CREATE TABLE device(id INTEGER PRIMARY KEY CHECK(id=1),active_replica INTEGER NOT NULL REFERENCES replica DEFERRABLE INITIALLY DEFERRED,payload TEXT NOT NULL,ref_index_version INTEGER NOT NULL)",
            "CREATE TABLE row_set(id INTEGER PRIMARY KEY AUTOINCREMENT,replica INTEGER REFERENCES replica ON DELETE SET NULL,scope TEXT NOT NULL,role TEXT CHECK(role IN ('confirmed','staging')),payload TEXT)",
            "CREATE UNIQUE INDEX row_set_role ON row_set(replica,scope,role) WHERE role IS NOT NULL",
            "CREATE INDEX row_set_released ON row_set(id) WHERE role IS NULL",
            "CREATE TABLE set_row(row_set INTEGER NOT NULL REFERENCES row_set,type TEXT NOT NULL,id TEXT NOT NULL,seq INTEGER NOT NULL,visible INTEGER NOT NULL,payload TEXT NOT NULL,hash BLOB NOT NULL,PRIMARY KEY(row_set,type,id)) WITHOUT ROWID",
            "CREATE TABLE set_ref(row_set INTEGER NOT NULL REFERENCES row_set,type TEXT NOT NULL,field TEXT NOT NULL,target TEXT NOT NULL,id TEXT NOT NULL,PRIMARY KEY(row_set,type,field,target,id)) WITHOUT ROWID",
            "CREATE INDEX set_ref_record ON set_ref(row_set,type,id)",
            "CREATE TABLE spent(replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,key TEXT NOT NULL,scope TEXT NOT NULL,type TEXT NOT NULL,id TEXT NOT NULL,payload TEXT NOT NULL,PRIMARY KEY(replica,key)) WITHOUT ROWID",
            "CREATE TABLE cursor(replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,scope TEXT NOT NULL,payload TEXT NOT NULL,PRIMARY KEY(replica,scope)) WITHOUT ROWID",
            "CREATE TABLE known_scope(replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,scope TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN ('gone','not-found')),payload TEXT NOT NULL,PRIMARY KEY(replica,scope)) WITHOUT ROWID",
            "CREATE TABLE outbox(local_id TEXT PRIMARY KEY,replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,gesture_id TEXT NOT NULL,lineage TEXT NOT NULL,scope TEXT NOT NULL,state TEXT NOT NULL CHECK(state IN ('held','ready','sent','acked')),commit_order INTEGER NOT NULL,release_at INTEGER NOT NULL,n INTEGER,result_seq INTEGER,payload TEXT NOT NULL,UNIQUE(replica,commit_order),CHECK((n IS NULL)=(state IN ('held','ready'))),CHECK((state='acked')=(result_seq IS NOT NULL)))",
            "CREATE UNIQUE INDEX outbox_n ON outbox(replica,n) WHERE state='sent'",
            "CREATE INDEX outbox_scope ON outbox(replica,scope,commit_order)",
            "CREATE INDEX outbox_state ON outbox(replica,state,commit_order)",
            "CREATE INDEX outbox_gesture ON outbox(gesture_id)",
            "CREATE TABLE outbox_touch(local_id TEXT NOT NULL REFERENCES outbox ON DELETE CASCADE,scope TEXT NOT NULL,type TEXT NOT NULL,id TEXT NOT NULL,PRIMARY KEY(scope,type,id,local_id)) WITHOUT ROWID",
            "CREATE INDEX outbox_touch_entry ON outbox_touch(local_id)",
            "CREATE TABLE notice(id TEXT PRIMARY KEY,replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,scope TEXT NOT NULL,code TEXT NOT NULL,at INTEGER NOT NULL,dismissed INTEGER NOT NULL CHECK(dismissed IN (0,1)),payload TEXT NOT NULL)",
            "CREATE TABLE device_row(replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,product TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(replica,product,key)) WITHOUT ROWID"
        )
        private val journalTables = listOf(JournalTable("journal", "reversible_act", "act_id") { it.journal },
            JournalTable("inverses", "inverse_request", "request_id") { it.inverses }, JournalTable("cancellations", "cancellation", "inverse_act_id") { it.cancellations })
        private val journalSchema = journalTables.map { it.schema }
    }
}

// K-3: each reversible act, inverse request and cancellation receipt is one row of its replica, keyed by its id and written only when it
// changes: the replica JSON's `member` array, one record a row of `table`, and `changes` the records of it a transaction changed.
private class JournalTable(val member: String, val table: String, val column: String, val changes: (ReplicaChange) -> Map<String, Changed<Json>>) {
    val schema: String get() = "CREATE TABLE $table(replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,$column TEXT NOT NULL,payload TEXT NOT NULL,PRIMARY KEY(replica,$column)) WITHOUT ROWID"
}

object AndroidSqlite {
    fun open(file: File, registry: Registry, initial: Json, clock: EngineClock, identities: IdentitySource, actor: String,
        telemetry: EngineTelemetry = NoEngineTelemetry,
        deviceHooks: DeviceHooks = DeviceHooks.none,
        writerObserver: WriterObserver? = null): Engine {
        val db = try {
            val handler = DatabaseErrorHandler { }
            if (Build.VERSION.SDK_INT >= 28) SQLiteDatabase.openDatabase(file, SQLiteDatabase.OpenParams.Builder()
                .addOpenFlags(SQLiteDatabase.CREATE_IF_NECESSARY).setErrorHandler(handler).setJournalMode("WAL").setSynchronousMode("FULL").build())
            else if (Build.VERSION.SDK_INT == 27) SQLiteDatabase.openDatabase(file, SQLiteDatabase.OpenParams.Builder()
                .addOpenFlags(SQLiteDatabase.CREATE_IF_NECESSARY).setErrorHandler(handler).setIdleConnectionTimeout(Long.MAX_VALUE).build())
            else SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.CREATE_IF_NECESSARY, handler)
        } catch (_: Exception) {
            BoundaryTelemetry.offer(telemetry, EngineOperation.storage, "store-failure")
            throw works.windmill.sync.api.CommitFailure(works.windmill.sync.api.CommitFailure.Kind.storeFailure, "open")
        }
        try {
            if (Build.VERSION.SDK_INT >= 28) db.enableWriteAheadLogging()
            val store = AndroidSqliteStore(db, registry)
            db.rawQuery("SELECT 1 FROM device WHERE id=1", null).use { cursor ->
                if (!cursor.moveToFirst()) store.transaction {
                    store.metadata(initial.with("replicas" to Json.Arr(initial.items("replicas").map { it.with("confirmed" to null) })))
                    for (replica in initial.items("replicas")) for ((scope, rows) in replica.fields("confirmed")) {
                        for (row in rows.arr()) store.put(replica.member("meta").member("replica").str(), ScopeRef(scope), Row(row))
                    }
                }
            }
            return Engine(registry, store, clock, identities, actor, telemetry = telemetry, deviceHooks = deviceHooks, writerObserver = writerObserver)
        } catch (failure: Throwable) {
            db.close()
            if (failure is StoreFailure || failure is SQLiteException || failure is IllegalArgumentException) {
                BoundaryTelemetry.offer(telemetry, EngineOperation.storage, "store-failure")
                throw works.windmill.sync.api.CommitFailure(works.windmill.sync.api.CommitFailure.Kind.storeFailure, "open")
            }
            throw failure
        }
    }
}
