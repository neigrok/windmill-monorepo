import SyncAPI
import SyncCore
import SyncReplica
import SyncTesting
import Testing

// One handler per corpus file: it runs a vector's input and answers in the shape of its `expect`.

enum Handlers {
  typealias Handler = @Sendable (JSON) async throws -> JSON

  static let table: [String: Handler] = core.merging(clientSteps) { $1 }.merging(ServerHandlers.table) { $1 }
    .mapValues { handler -> Handler in handler }.merging(transcripts) { $1 }

  // Every file claimed and not run, with its reason: the engine's own and the model server's.
  static let pending: [String: String] = clientPending.merging(ServerHandlers.pending) { $1 }

  // Client files that run what the JS reference alone holds as pure steps (corpus/README.md, engine.md §11.1). This engine
  // is alone on its store; it claims them with the client library (docs/foundation/sync-client.md §12).
  static let clientPending: [String: String] = [
    "lineage/signout-session.json": "§2.5 A shared store: this engine keeps an open sign-out in memory, and the steps beginSignOut, flushSignOut and cancelSignOut are not in its runner",
    "lineage/session.json": "§2.5 A host's variants: DeviceMeta.session is the browser's form, and this store keeps pendingSignIn",
    "lineage/binding.json": "§7.12: this engine's binding counts changes in one instance and is not read from the store, which gives a deleted replica's row to the next one",
    "refusal/server-wait.json": "§7.4 The server's wait: this engine keeps the wait in memory and stores no pushRetryAt",
    "refusal/upgrade.json": "§2.5 A shared store: this engine keeps the upgrade stop in memory and stores no DeviceMeta.upgradeStop",
    "refusal/undecodable.json": "§2.5 A stored row that does not decode: this engine holds neither rule yet, and its runner reads a device strictly, so such a row never reaches the store",
    "write/push-answers.json": "§7.4 A product's hook: this engine takes hooks as callbacks (DeviceHooks) and its runner reads no pushAnswers table; an answer it cannot apply is reported as a malformed admission",
  ]

  static let core: [String: @Sendable (JSON) throws -> JSON] = [
    "refusal/pull-faults.json": { input in
      var faults = PullFaults()
      return ["returns": .array(try input.member("events").asArray().map { event -> JSON in
        switch try event.member("op").asString() {
        case "failed":
          let scopes = try event.member("scopes").asArray().map { try ScopeRef(json: $0) }
          return faults.failed(scopes, status: Int(try event.member("status").asInteger()), at: try event.member("now").asInteger())?.json ?? .null
        case "served":
          faults.served(at: try event.member("now").asInteger())
          return .null
        default:
          faults.ended(try ScopeRef(json: event.member("scope")))
          return .null
        }
      })]
    },
    "constants.json": { _ in
      [
        "HOLD_MS": JSON(Constants.holdMs), "LEAVE_DEBOUNCE_MS": JSON(Constants.leaveDebounceMs),
        "SIGNOUT_FLUSH_MS": JSON(Constants.signoutFlushMs), "CLOCK_JUMP_MS": JSON(Constants.clockJumpMs),
        "PULL_MAX_SCOPES": JSON(Constants.pullMaxScopes), "PULL_MAX_BYTES": JSON(Constants.pullMaxBytes),
        "MAX_SKEW_MS": JSON(Constants.maxSkewMs), "K_POISON": JSON(Constants.kPoison),
        "LOCK_TIMEOUT_MS": JSON(Constants.lockTimeoutMs), "PULL_FALLBACK_MS": JSON(Constants.pullFallbackMs),
        "JOINED_PULL_FAULT_MS": JSON(Constants.joinedPullFaultMs), "JOINED_PULL_GAP_MS": JSON(Constants.joinedPullGapMs),
        "BACKOFF_BASE_MS": JSON(Constants.backoffBaseMs), "BACKOFF_CEILING_MS": JSON(Constants.backoffCeilingMs),
        "BACKOFF_LIVE_CEILING_MS": JSON(Constants.backoffLiveCeilingMs), "LIVE_PING_MS": JSON(Constants.livePingMs),
        "LIVE_PONG_MS": JSON(Constants.livePongMs), "REQUEST_TIMEOUT_MS": JSON(Constants.requestTimeoutMs),
        "OFFSET_SAMPLES": JSON(Constants.offsetSamples),
        "REQUEST_LEASE_MS": JSON(Constants.requestLeaseMs), "SCOPE_HORIZON_DAYS": JSON(Constants.scopeHorizonDays),
        "REPLICA_GC_DAYS": JSON(Constants.replicaGcDays), "REQUEST_RETENTION_DAYS": JSON(Constants.requestRetentionDays),
        "MAX_RECORD_BYTES": JSON(Constants.maxRecordBytes), "PUSH_MAX_INTENTS": JSON(Constants.pushMaxIntents),
        "PUSH_MAX_BYTES": JSON(Constants.pushMaxBytes), "EFFECT_MAX_BYTES": JSON(Constants.effectMaxBytes),
        "RECEIPT_MAX_BYTES": JSON(Constants.receiptMaxBytes), "SCOPED_RESPONSE_MAX_BYTES": JSON(Constants.scopedResponseMaxBytes),
        "PUSH_RESPONSE_MAX_BYTES": JSON(Constants.pushResponseMaxBytes), "HELLO_RESPONSE_MAX_BYTES": JSON(Constants.helloResponseMaxBytes),
        "PUSH_WORK_MS": JSON(Constants.pushWorkMs), "WRITER_SLICE_MS": JSON(Constants.writerSliceMs),
        "PULL_PAGE_BYTES": JSON(Constants.pullPageBytes), "LIVE_FRAME_BYTES": JSON(Constants.liveFrameBytes),
        "LIVE_INLINE_BYTES": JSON(Constants.liveInlineBytes), "KEEPALIVE_BYTES": JSON(Constants.keepaliveBytes),
        "MERGE_CHANGES": JSON(Constants.mergeChanges), "ACCOUNT_ID_BYTES": JSON(Constants.accountIdBytes),
        "REQUEST_ID_MAX_BYTES": JSON(Constants.requestIdMaxBytes),
      ]
    },

    "text/tokens.json": { input in
      ["tokens": .array(TextMerge.tokens(try input.member("text").asString()).map(JSON.string))]
    },
    "text/script.json": { input in
      let from = TextMerge.tokens(try input.member("a").asString()).filter { !TextWhitespace.isBlank($0) }
      let to = TextMerge.tokens(try input.member("b").asString()).filter { !TextWhitespace.isBlank($0) }
      return ["script": .array(EditScript(from: from, to: to).steps.map { [.string($0.change.rawValue), .string($0.word)] })]
    },
    "text/diff3.json": { input in
      let merged = TextMerge.diff3(
        base: try input.member("base").asString(), head: try input.member("head").asString(), mine: try input.member("mine").asString())
      return ["text": .string(merged.text), "conflict": .bool(merged.conflict)]
    },

    "stamp/order.json": { input in
      let a = try Stamp(json: input.member("a"))
      let b = try Stamp(json: input.member("b"))
      return ["order": a < b ? -1 : a == b ? 0 : 1]
    },
    "stamp/codec.json": { input in
      let text = try input.member("text").asString()
      guard let stamp = try? Stamp(text) else { return ["valid": false] }
      #expect(stamp.text == text, "encoding the parsed parts of \(text) gives it back")
      return ["valid": true, "ms": JSON(stamp.ms), "counter": JSON(stamp.counter), "actor": .string(stamp.actor)]
    },

    "hlc/tick.json": { input in
      let actor = try Stamp.Actor(input.member("actor").asString())
      var clock = try HLC(json: input.member("clock"))
      let stamps = try input.member("physNow").asArray().map { clock.tick(physNow: try $0.asInteger(), actor: actor).json }
      return ["stamps": .array(stamps), "clock": clock.json]
    },
    "hlc/observe.json": { input in
      let actor = try Stamp.Actor(input.member("actor").asString())
      var clock = try HLC(json: input.member("clock"))
      var stamps: [JSON] = []
      for op in try input.member("ops").asArray() {
        if let observed = op["observe"] {
          clock.observe(try Stamp(json: observed))
        } else {
          stamps.append(clock.tick(physNow: try op.member("tick").asInteger(), actor: actor).json)
        }
      }
      return ["stamps": .array(stamps), "clock": clock.json]
    },
    "hlc/offset.json": { input in
      var offset = ServerOffset()
      for response in try input.member("responses").asArray() {
        offset.take(
          serverTime: try response.member("serverTime").asInteger(),
          send: try ClockReading(json: response.member("send")), recv: try ClockReading(json: response.member("recv")))
      }
      return [
        "samples": .array(offset.samples.map(\.json)), "serverOffsetMs": JSON(offset.ms),
        "clockReading": offset.clockReading?.json ?? .null,
      ]
    },

    "hlc/jump.json": { input in
      let before = try ClockReading(json: input.member("before"))
      let after = try ClockReading(json: input.member("after"))
      return ["jumped": .bool(after.jumped(since: before))]
    },

    "jcs/values.json": { input in
      if let bits = input["bits"] {
        guard let pattern = UInt64(try bits.asString(), radix: 16) else { throw VectorError("bits are 16 hex digits") }
        guard let number = JSON.Number(Double(bitPattern: pattern)) else { throw VectorError("a non-finite double is not JSON") }
        return ["jcs": .string(JSON.number(number).jcsText)]
      }
      return ["jcs": .string(try JSON(parsing: input.member("json").asString()).jcsText)]
    },

    "join/lww.json": { input in try commutative(input, Register.init(json:), \.json, Join.lww) },
    "join/fww.json": { input in try commutative(input, Register.init(json:), \.json, Join.fww) },
    "join/life.json": { input in try commutative(input, Life.init(json:), \.json, Join.life) },
    "join/born.json": { input in try commutative(input, Stamp.init(json:), \.json, Join.born) },
    "join/ranked.json": { input in
      let rank = Rank(try input.member("rank").asObject().members.map { (value: $0.key, rank: Int(try $0.value.asInteger())) })
      return try commutative(input, Register.init(json:), \.json) { a, b in try Join.ranked(a, b, rank: rank) }
    },
    "join/record.json": { input in
      let type = try Corpus.probeRegistry().type(input.member("type").asString())
      let a = try Lattice(json: input.member("a"))
      let b = try Lattice(json: input.member("b"))
      let joined = try Join.record(type, a, b)
      #expect(try Join.record(type, b, a) == joined, "joinRecord is commutative")
      return ["join": joined.json]
    },

    "derive/bounded.json": { input in
      let id = try DerivedID.from(label: input.member("label").asString(), fallback: input.member("fallback").asString(),
                                  taken: input.member("taken").asArray().map { try $0.asString() },
                                  maxChars: Int(input.member("maxChars").asInteger()))
      return ["id": .string(id)]
    },
    "derive/slug.json": { input in
      let taken = try input.member("taken").asArray().map { try $0.asString() }
      let label = try input.member("label").asString()
      let id = try DerivedID.from(label: label, fallback: try input.member("fallback").asString(), taken: taken)
      return ["id": .string(id)]
    },
    "registry/refusals.json": { input in
      do {
        _ = try Registry(json: input.member("registry"))
        return ["admitted": true]
      } catch {
        return ["admitted": false]
      }
    },
    "registry/references.json": { input in
      guard let registry = try? Registry(json: input.member("registry")) else { return ["admitted": false] }
      if let field = input["field"] {
        guard let type = registry.type(try field.member("type").asString()), let definition = type.field(try field.member("name").asString()) else {
          throw VectorError("no such field")
        }
        return ["admitted": .bool(registry.admits(try field.member("value"), for: definition, of: type))]
      }
      if let command = input["command"] {
        guard let definition = registry.command(try command.member("name").asString()) else { throw VectorError("no such command") }
        return ["admitted": .bool(registry.admits(arguments: try command.member("args").asObject(), of: definition))]
      }
      return ["admitted": true]
    },
    "refs/traversal.json": { try traversal($0) },
    "registry/ids.json": { input in
      let registry = try Registry(json: input.member("registry"))
      let name = try input.member("type").asString()
      guard let type = registry.type(name) else { throw VectorError("no such ID type") }
      guard let id = try? JSON(parsing: input.member("idJson").asString()) else {
        return ["id": false, "field": false, "argument": false, "key": .null]
      }
      let refs = try Registry(json: [
        "registry": "refs", "version": 1, "minVersion": 1, "products": ["p": [:]],
        "types": .array(try input.member("registry").member("types").asArray() + [[
          "type": "holder", "scope": "tree", "identity": "keyed", "idPattern": "^holder$", "life": false,
          "origins": ["replica"], "fields": ["target": ["kind": "lww", "writer": "client", "ref": .string(name)]],
        ]]),
        "commands": [["name": "p.check", "scope": "tree", "origins": ["replica"], "serverInternal": false,
                      "args": ["target": ["type": .string("ref<\(name)>")]]]],
      ])
      return ["id": .bool(registry.isID(id, of: type)),
              "field": .bool(refs.admits(id, for: refs.type("holder")!.field("target")!, of: refs.type("holder")!)),
              "argument": .bool(refs.admits(id, for: refs.command("p.check")!.args[0])),
              "key": registry.isID(id, of: type) ? .string(try RecordID(json: id).text) : .null]
    },
    "identity/seeded.json": { input in
      guard try input.member("op").asString() == "make" else {
        let parsed = SeededID(parsing: try input.member("id").asString())
        return ["parsed": parsed.map { ["seed": .string($0.seed), "n": JSON($0.ordinal)] } ?? .null]
      }
      guard let type = try Corpus.probeRegistry().type(input.member("type").asString()) else {
        throw VectorError("no such probe type")
      }
      let seeded = try SeededID(seed: input.member("seed").asString(), ordinal: Int(input.member("n").asInteger()), for: type)
      return ["id": .string(seeded.id)]
    },

    "fracindex/between.json": { input in
      let a = try input.member("a").nullable { try FractionalKey($0.asString()) }
      let b = try input.member("b").nullable { try FractionalKey($0.asString()) }
      return ["key": .string(try FractionalKey(between: a, and: b).text)]
    },
    "fracindex/drop.json": { input in
      let members = { (list: JSON) in
        try list.asArray().map { ListMember(id: try $0.member("id"), key: try FractionalKey($0.member("key").asString())) }
      }
      let stored = try members(input.member("stored"))
      let drawn = try members(input.member("drawn"))
      let moved = try input.member("moved")
      let key = try FractionalKey(dropping: moved, below: input.member("above").nullable { $0 }, stored: stored, drawn: drawn)
      let order = { (list: [ListMember]) in
        JSON.array(list.map { $0.id == moved ? ListMember(id: moved, key: key) : $0 }.sorted().map(\.id))
      }
      let drawnAfter = drawn.contains { $0.id == moved } ? drawn : drawn + [ListMember(id: moved, key: key)]
      return ["key": .string(key.text), "drawn": order(drawnAfter), "stored": order(stored)]
    },

    "view/drawn.json": { input in try view(input, .drawn) },
    "view/stored.json": { input in try view(input, .stored) },

    "machine/intent.json": { input in
      let from = try input.member("from").nullable { json -> EntryState in
        guard let state = EntryState(rawValue: try json.asString()) else { throw VectorError("no intent leaves an outcome") }
        return state
      }
      guard let event = IntentEvent(rawValue: try input.member("event").asString()) else { throw VectorError("not an intent event") }
      let to = try input["to"].map { json -> IntentNode in
        guard let node = IntentNode(rawValue: try json.asString()) else { throw VectorError("not an intent node") }
        return node
      }
      return ["to": .string(try Machines.intent.transition(from: from, event, to: to).description)]
    },
    "machine/replica.json": { input in
      let node = { (json: JSON) throws -> ReplicaNode in
        guard let node = ReplicaNode(rawValue: try json.asString()) else { throw VectorError("not a replica node") }
        return node
      }
      guard let event = ReplicaEvent(rawValue: try input.member("event").asString()) else { throw VectorError("not a replica event") }
      let to = try input["to"].map(node)
      return ["to": .string(try Machines.replica.transition(from: try input.member("from").nullable(node), event, to: to).rawValue)]
    },

    "digest/row.json": { input in
      ["hash": .string(ScopeDigest(row: try input.member("row")).hex)]
    },
    "digest/scope.json": { input in
      if let rows = input["rows"] { return ["digest": .string(ScopeDigest(rows: try rows.asArray()).hex)] }
      var digest = try ScopeDigest(hex: input.member("start").asString())
      for change in try input.member("changes").asArray() {
        digest = digest.replacing(try change.member("before").nullable { $0 }, with: try change.member("after").nullable { $0 })
      }
      return ["digest": .string(digest.hex)]
    },
  ]

  static let probe = try! Corpus.probeRegistry()

  // corpus/README.md "Client steps": every client step file runs through the planners over an in-memory device, the
  // engine's against the probe and a product's against its own registry.
  static let clientSteps: [String: @Sendable (JSON) throws -> JSON] = Dictionary(
    uniqueKeysWithValues: Corpus.clientStepFiles.map { ($0, clientSteps(against: probe)) } + [
      ("journal/client.json", clientSteps(against: ServerHandlers.journal)),
      ("roadmap/client.json", clientSteps(against: ServerHandlers.roadmap)),
    ])

  static func clientSteps(against registry: Registry) -> @Sendable (JSON) throws -> JSON {
    { input in try ClientSteps.run(input, registry: registry) { PlannedDevice($0, registry: $1, limits: $2, deviceHooks: $3) } }
  }

  // protocol/*.jsonl: the client half runs through the engine, the server half through ModelServer.
  static let transcripts: [String: Handler] = Dictionary(uniqueKeysWithValues: try! Corpus.paths()
    .filter { $0.hasPrefix("protocol/") }.map { file in
      let run: Handler = { input in
        let client = try await Transcripts.differences(input.asArray(), registry: probe)
        let server = try ServerHandlers.transcriptDifferences(input.asArray())
        #expect(client == [], "\(file): the client half")
        #expect(server == [], "\(file): the server half")
        return .null
      }
      return (file, run)
    })

  // `{scope, record? | cmd?, maps}`: every identity the compiled traversal resolves in the holder before any map, sorted by
  // its JCS, and the holder once each map applied in order.
  static func traversal(_ input: JSON) throws -> JSON {
    let scope = try ScopeRef(json: input.member("scope"))
    let mappingOf = { (mapping: JSON) throws -> RecordMap.Mapping in
      let scope: ScopeRef? = try mapping["scope"].map { (scope: JSON) throws -> ScopeRef in try ScopeRef(json: scope) }
      return RecordMap.Mapping(
        type: try mapping.member("t").asString(), from: try RecordID(json: mapping.member("from")), to: try RecordID(json: mapping.member("id")),
        scope: scope)
    }
    let maps: [RecordMap] = try input.member("maps").asArray().map { (mappings: JSON) throws -> RecordMap in
      RecordMap(registry: probe, mappings: try mappings.asArray().map(mappingOf))
    }
    let shown = { (references: [ResolvedReference]) -> JSON in
      let rows: [JSON] = references.map { (reference: ResolvedReference) -> JSON in
        ["role": .string(reference.leaf.role.rawValue), "scope": reference.scope.json, "t": .string(reference.key.type), "id": reference.key.id.json]
      }
      return .array(rows.sorted { (left: JSON, right: JSON) -> Bool in left.jcsPrecedes(right) })
    }
    if let record = input["record"] {
      var delta = try Delta(json: record)
      let references = probe.resolve(probe.references.leaves(ofType: delta.key.type), in: ReferenceHolder(delta), holderScope: scope)
      for map in maps { probe.remap(&delta, in: scope, by: map) }
      return ["references": shown(references), "after": delta.json]
    }
    var command = try Command(json: input.member("cmd"))
    let references = probe.resolve(probe.references.leaves(ofCommand: command.name), in: ReferenceHolder(args: command.args), holderScope: scope)
    for map in maps { probe.remap(&command, in: scope, by: map) }
    return ["references": shown(references), "after": command.json]
  }

  // `{replica, scope}`: the view's records in record order, the visible ones, and for stored the cap counts.
  static func view(_ input: JSON, _ mode: ViewMode) throws -> JSON {
    let replica = try LoadedReplica(json: input.member("replica"), registry: probe)
    let scope = try ScopeRef(json: input.member("scope"))
    let view = try ScopeView(replica, scope, mode, registry: probe)
    let records = view.all
    var answer: JSON.Object = [
      "records": .array(records.map(\.json)),
      "visible": .array(records.filter(view.isVisible).map(\.key.json)),
    ]
    if mode == .stored {
      let capped = probe.types.filter { $0.cap != nil && probe.scopeKind(of: scope) == $0.scope }
      answer["capCount"] = .object(JSON.Object(uniqueKeysWithValues: capped.map { ($0.name, JSON(view.visibleCount($0.name))) }))
    }
    return .object(answer)
  }

  // A join vector `{a, b}` answers `{join}`, null being absent, and must answer the same both ways round.
  static func commutative<Value: Equatable>(
    _ input: JSON, _ decode: (JSON) throws -> Value, _ encode: (Value) -> JSON, _ join: (Value?, Value?) throws -> Value?
  ) throws -> JSON {
    let a = try input.member("a").nullable(decode)
    let b = try input.member("b").nullable(decode)
    let joined = try join(a, b)
    #expect(try join(b, a) == joined, "the join is commutative")
    return ["join": joined.map(encode) ?? .null]
  }
}

