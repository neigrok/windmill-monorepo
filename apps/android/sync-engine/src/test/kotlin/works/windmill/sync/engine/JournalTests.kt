package works.windmill.sync.engine

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import works.windmill.sync.core.*

// engine.md §7.8 Downgrades: a record that never leaves the device is read with unknown keys ignored, so a build rolled back
// reads the journal a newer one wrote, but not one of another version; a wire record stays strict, and one carrying an
// unknown key is refused.
class JournalTests {
    @Test fun aJournaledActAndACancellationReceiptCarryingUnknownKeysDecodeAsWithoutThem() {
        val target = """{"scope": "self/probe", "t": "card", "id": "card0001", "slot": {"kind": "field", "name": "title"}}"""
        val act = { later: String ->
            """{"version": 1, "actId": "a", "retained": true$later, "local": [{"product": "probe", "key": "k", "before": null, "written": 1$later}],
              "sourceEntries": [{"localId": "a/0", "originScope": "self/probe", "attempts": [{"epoch": "ep-1", "n": 1, "outcome": "ok"$later}]$later,
                "recipes": [{"kind": "fields", "restoreCommand": "probe.restore", "targets": [{"target": $target}]}],
                "preimages": [{"target": $target, "value": "Old"$later}], "written": [{"target": $target, "value": "New"$later}]}]}"""
        }
        val receipt = { later: String ->
            """{"version": 1, "inverseActId": "i", "cancelledActId": "a"$later, "local": [{"product": "probe", "key": "k", "before": 1, "written": null}],
              "sourceEntries": [{"localId": "a/0", "originScope": "self/probe"$later}],
              "units": [{"kind": "field", "ownerLocalId": "a/0", "target": $target, "redoValue": "New"$later,
                "restored": {"kind": "accepted", "epoch": "ep-1", "version": {"kind": "stamp", "stamp": "1:0:r_aaaaaaaaaaaa"}}}]}"""
        }
        val later = """, "later": {"from": "a newer build"}"""
        assertEquals(ReversibleAct(Json.parse(act(""))).json, ReversibleAct(Json.parse(act(later))).json)
        assertEquals(CancellationReceipt(Json.parse(receipt(""))).json, CancellationReceipt(Json.parse(receipt(later))).json)
        val newer = { record: String -> Json.parse(record.replaceFirst(""""version": 1""", """"version": 2""")) }
        assertThrows(JsonError::class.java) { ReversibleAct(newer(act(""))) }
        assertThrows(JsonError::class.java) { CancellationReceipt(newer(receipt(""))) }
    }

    @Test fun aScopedReceiptOnTheWireCarryingAnUnknownKeyIsRefused() {
        val registry = Registry(Json.parse(File(System.getProperty("windmill.contract"), "sync/probe.registry.json").readBytes()))
        val origin = ScopeRef.product("probe")
        val detail = { later: String -> Json.parse("""{"windmillKit": {"v": 1, "effects": [{"scope": "self/probe", "beforeSeq": 1, "seq": 2, "rows": []$later}]}}""") }
        assertEquals(listOf(EffectReceipt(origin, 1, 2, emptyList())), EffectReceipt.read(registry, origin, listOf(origin), 2, detail("")))
        assertThrows(JsonError::class.java) { EffectReceipt.read(registry, origin, listOf(origin), 2, detail(""", "later": 1""")) }
    }
}
