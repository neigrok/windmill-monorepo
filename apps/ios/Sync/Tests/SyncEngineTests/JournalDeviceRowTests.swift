import SyncAPI
import SyncCore
import SyncEngine
import SyncSchema
import Testing

// Talk's mark (Journal Talk D-5) through the engine: the journal's device row `talkTake`, kept on this device alone. It
// rides in the gesture of the save beside it and never in a push, and the next launch reads it.
struct JournalDeviceRowTests {
  static let scope = ScopeRef.product("journal")
  static let mark: JSON = ["day": "2026-11-28", "bytesBefore": 120, "pageDigest": "9dd9da01856b9b41",
                           "sessions": [["callId": "talkSessionOne-0000001", "bytesSaved": 48, "heardAt": 1_795_824_000_000]]]

  @Test func theTalkMarkStaysOnTheDevice() async throws {
    let mark = { (replica: any Replica) in try replica.read(Self.scope) { try $0.device("talkTake") } }

    let rig = try Rig(account: "A", registry: Journal.registry)
    _ = try rig.engine.commit(Self.scope, Gesture(changes: [.write("journalState", "journalState", ["placeholder": "retired"])],
      local: [DeviceWrite(key: "talkTake", value: Self.mark)]))
    #expect(try mark(rig.engine) == Self.mark)
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 1)]))
    #expect(await rig.engine.sender.step() == .again)
    let pushes = rig.transport.pushes
    #expect(pushes.map { $0.intents.map { $0.deltas.map { [$0.key.type] + $0.lattice.fields.keys.sorted() } } } == [[[["journalState", "placeholder"]]]])
    #expect(!pushes.contains { push in ["talkTake", "pageDigest", "talkSessionOne"].contains { push.json.jcsText.contains($0) } })

    #expect(try mark(rig.relaunch()) == Self.mark)
  }
}
