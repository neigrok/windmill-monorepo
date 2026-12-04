import Foundation
import GRDB
import SyncCore
import SyncReplica

// A build of v6, as TestFlight shipped it (f1e62f246), writing an outbox entry over a store a newer build migrated
// (engine.md §7.8 Downgrades): its own statements, copied from that build's `BatchWriter.put`, frozen. It knows no table
// after v6, so it writes no guard rows and never clears a mark in `outbox_reindex`; the outbox's triggers, which a newer
// schema keeps, run under its statements as they would on a phone.
enum BuildOfV6 {
  static func put(_ entry: OutboxEntry, replica: Int64, in db: Database) throws {
    let baseTexts = JSON.object(from: Dictionary(uniqueKeysWithValues: entry.baseTexts.map { ($0.key.text, $0.value) })) { .string($0) }
    let blob = { (json: JSON) in Data(json.jcs) }
    let digest = entry.digest.map { hex in
      let digits = Array(hex.utf8)
      return Data(stride(from: 0, to: digits.count - 1, by: 2).compactMap { UInt8(String(decoding: digits[$0...$0 + 1], as: UTF8.self), radix: 16) })
    }
    try db.execute(sql: """
      INSERT INTO outbox (replica, local_id, gesture_id, lineage, scope, state, commit_order, release_at, stamp, intent,
        predict, predictions, accepted_effects, base_texts, n, digest, result_seq, result_epoch, orphan_of, write_targets, inverse_of)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT (local_id) DO UPDATE SET gesture_id = excluded.gesture_id, lineage = excluded.lineage,
        scope = excluded.scope, state = excluded.state, commit_order = excluded.commit_order, release_at = excluded.release_at,
        stamp = excluded.stamp, intent = excluded.intent, predict = excluded.predict, predictions = excluded.predictions,
        accepted_effects = excluded.accepted_effects, base_texts = excluded.base_texts, n = excluded.n, digest = excluded.digest,
        result_seq = excluded.result_seq, result_epoch = excluded.result_epoch, orphan_of = excluded.orphan_of,
        write_targets = excluded.write_targets, inverse_of = excluded.inverse_of
      WHERE outbox.replica = excluded.replica AND outbox.commit_order = excluded.commit_order
      """, arguments: [
        replica, entry.localId, entry.gestureId, entry.lineage, entry.scope.text, entry.state.rawValue, entry.commitOrder,
        entry.releaseAt, entry.stamp.text, blob(entry.intent.json),
        entry.predict.isEmpty ? nil : blob(.array(entry.predict.map(\.json))),
        entry.predictions.map { blob(.array($0.map(\.json))) }, entry.acceptedEffects.map { blob(.array($0.map(\.json))) },
        baseTexts.map(blob), entry.n, digest, entry.resultSeq, entry.resultEpoch,
        entry.orphanOf, entry.writeTargets.map { blob(.array($0.map(\.json))) }, entry.inverseOf,
      ])
    try db.execute(sql: "DELETE FROM outbox_touch WHERE local_id = ?", arguments: [entry.localId])
    for effect in entry.effects() {
      for key in Set(effect.deltas.map(\.key)) {
        try db.execute(sql: "INSERT INTO outbox_touch (local_id, scope, type, id) VALUES (?, ?, ?, ?)",
                       arguments: [entry.localId, effect.scope.text, key.type, key.id.text])
      }
    }
    try db.execute(sql: "DELETE FROM outbox_projection WHERE local_id = ?", arguments: [entry.localId])
    for projection in entry.predictions ?? [] {
      try db.execute(sql: "INSERT INTO outbox_projection (local_id, scope, result_seq, covered) VALUES (?, ?, ?, ?)",
                     arguments: [entry.localId, projection.scope.text, projection.resultSeq, projection.covered])
    }
  }
}
