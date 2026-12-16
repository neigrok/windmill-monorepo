import SyncCore
import SyncModelServer
import SyncTesting
import Testing

// §6.1 step 2 rules the corpus pins only in part: the integers of an intent, and the clamp on a revival's times.

struct ShapeTests {
  // §9.1 Integers: a number of an `integer` domain, a time field, a time or instant argument and a text base's rev are
  // safe integers, so 2^53 − 1 passes and 2^53 or 1e300 is invalid; a serial is the server's to number (§4.4), so an
  // intent carrying one is invalid, safe or not. The skew bound here lies past 2^53, so only the safe bound refuses.
  @Test func everyIntegerOfAnIntentIsASafeInteger_9_1() throws {
    let registry = try Corpus.probeRegistry()
    let serverNow: Int64 = 9_007_199_254_740_991 - 1_000
    let stamp: JSON = "10:0:r_aaaaaaaaaaaa"
    let intents = { (value: JSON) -> [(intent: JSON, isReplica: Bool)] in
      [
        (["scope": "self/probe", "d": [["t": "run", "id": "run00001", "born": stamp, "f": ["endedAt": [value, .null]]]]], false),
        (["scope": "self/probe", "d": [["t": "lap", "id": "lap00001", "born": stamp, "life": ["alive", stamp],
                                        "f": ["runId": ["run00001", stamp], "at": [value, stamp]]]]], true),
        (["scope": "self/probe", "cmd": ["name": "probe.start", "args": ["id": "run00001", "startedAt": value, "join": false]]], true),
        (["scope": "self/probe", "cmd": ["name": "probe.end", "args": ["runId": "run00001", "endedAt": value]]], true),
        (["scope": "self/overlay/b_00000001", "d": [["t": "mark", "id": "oak", "x": ["memo": ["text": "red", "base": ["rev": value]]]]]],
         true),
        (["scope": "self/probe", "d": [["t": "lap", "id": "lap00001", "born": stamp, "v": ["no": value]]]], false),
      ]
    }
    let refusals = { (value: JSON) -> [RefusalCode?] in
      intents(value).map { intent, isReplica in
        do throws(Refusal) {
          _ = try IntentShape.check(intent, isReplica: isReplica, registry: registry, serverNow: serverNow)
          return nil
        } catch {
          return error.code
        }
      }
    }
    #expect(refusals(9_007_199_254_740_991) == [nil, nil, nil, nil, nil, .invalid])
    #expect(refusals(9_007_199_254_740_992) == [.invalid, .invalid, .invalid, .invalid, .invalid, .invalid])
    #expect(refusals(1e300) == [.invalid, .invalid, .invalid, .invalid, .invalid, .invalid])
  }

  // §6.4: no registry keeps a `time` on a keyed type yet, so the probe's day is given one here.
  @Test func theTimesARestoreCreatesAndRevivesARecordWithAreClampedPastTheSkewBound_6_4() throws {
    guard case .object(var document) = try Corpus.registryFile("probe") else { throw CorpusError.notFound }
    document["types"] = .array(try document.member("types").asArray().map { type in
      guard case .object(var day) = type, day["type"] == "day", case .object(var fields)? = day["fields"] else { return type }
      fields["wokeAt"] = ["kind": "time", "writer": "client"]
      day["fields"] = .object(fields)
      return .object(day)
    })
    let registry = try Registry(json: .object(document))
    let create = { (id: JSON, startedAt: JSON) -> JSON in
      ["kind": "createRecord", "t": "run", "id": id, "values": ["f": ["startedAt": startedAt]]]
    }
    let revive = { (id: JSON, wokeAt: JSON) -> JSON in
      ["kind": "field", "t": "day", "id": id, "slot": ["kind": "life"], "expected": ["kind": "stamp", "stamp": "1000:0:srv"],
       "before": "alive", "values": ["f": ["wokeAt": wokeAt]]]
    }
    let operations = { (late: JSON) -> JSON in
      [create("run00001", 1_300_000), create("run00002", late), revive("2000-01-01", 1_300_000), revive("2000-01-02", late)]
    }
    let intent: JSON = ["scope": "self/probe", "cmd": ["name": "probe.restore", "args": ["expectedEpoch": "ep-1", "operations": operations(1_300_001)]]]

    let checked = try IntentShape.check(intent, isReplica: true, registry: registry, serverNow: 1_000_000)

    #expect(checked.command?.args["operations"] == operations(1_000_000))
  }
}
