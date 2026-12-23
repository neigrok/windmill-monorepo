import SyncCore
import SyncModelServer
import SyncTesting
import Testing

// Server-role vectors use their product's rules; protocol transcripts use the probe.

enum ServerHandlers {
  static let probe = try! Corpus.probeRegistry()
  static let journal = try! Registry(json: Corpus.registryFile("journal"))
  static let gym = try! Registry(json: Corpus.registryFile("gym"))
  static let roadmap = try! Registry(json: Corpus.registryFile("roadmap"))

  static let table: [String: @Sendable (JSON) throws -> JSON] = files.merging(admitFiles) { $1 }

  static let files: [String: @Sendable (JSON) throws -> JSON] = [
    "identity/table.json": { try identityTable($0) },
    "machine/scope.json": { try scopeMachine($0) },
    "text/tokens.json": { input in ["tokens": .array(TextMerge.tokens(try input.member("text").asString()).map(JSON.string))] },
    "text/script.json": { input in
      let script = TextMerge.script(
        TextMerge.tokens(try input.member("a").asString()), TextMerge.tokens(try input.member("b").asString()))
      return ["script": .array(script.map { [.string($0.0.rawValue), .string($0.1)] })]
    },
    "text/diff3.json": { input in
      let merged = TextMerge.diff3(
        base: try input.member("base").asString(), head: try input.member("head").asString(),
        mine: try input.member("mine").asString(), workCells: Constants.mergeWorkCells)
      return ["text": .string(merged.text), "conflict": .bool(merged.conflict)]
    },
    "text/merge.json": { try textMerge($0) },
    "envelope/bodies.json": { input in
      let body = try input.member("body").asString()
      return ["malformed": .bool((try? JSON(parsingBody: Array(body.utf8))) == nil)]
    },
    "envelope/credentials.json": { try credentials($0) },
    "envelope/versions.json": { input in
      let version = try input.member("version").nullable { try $0.asString() }
      let refusal = VersionRefusal(version: version, minSchema: try input.member("minSchema").asInteger())
      return ["refusal": refusal.map { .string($0.rawValue) } ?? .null]
    },
    "admit/requests.json": { try requests($0) },
    "journal/admit.json": { try admit($0, registry: journal, rules: JournalServerRules()) },
    "journal/revisions.json": { input in
      let rows = try input.member("revisions").asArray().map { row in
        Revision(key: RecordKey("page", RecordID(try row.member("day").asString())), field: "body",
          rev: try row.member("rev").asInteger(), text: String(repeating: "x", count: Int(try row.member("bytes").asInteger())),
          metadata: ["archivedAt": try row.member("archivedAt")])
      }
      let days = try Set(input.member("days").asArray().map { RecordID(try $0.asString()) })
      let emptied = try Set(input.member("emptied").asArray().map { RecordID(try $0.asString()) })
      return ["kept": .array(JournalServerRules.prune(rows, days: days, emptied: emptied, serverNow: try input.member("serverNow").asInteger()).map { JSON($0.rev) })]
    },
    "gym/admit.json": { try admit($0, registry: gym, rules: GymServerRules()) },
    "roadmap/admit.json": { try admit($0, registry: roadmap, rules: RoadmapServerRules()) },
    "push/serve.json": { try push($0) },
    "push/response-bound.json": { try push($0) },
    "pull/serve.json": { try pull($0) },
    "live/death.json": { input in
      let server = try makeServer(input)
      return ["frame": server.deathFrame(of: try ScopeRef(json: input.member("scope")), for: try account(input)) ?? .null]
    },
    "pull/hello.json": { input in
      var server = try makeServer(input)
      return ["response": server.hello(credential: try credential(input), at: try input.member("serverTime").asInteger()).json]
    },
  ]

  // Server-internal admission rules added after 2026-12-17 (corpus/README.md), which the Rust library and the JS reference
  // claim: each file claimed with the reason it is not run.
  static let pending: [String: String] = [
    "admit/replays.json": "§6.1 steps 7 and 8's replay answered under its call's locks, and probe.sprout reviving its step: the model server is a test double for client tests, and no client depends on this rule",
  ]

  // Every admit/*.json but requests.json and the pending files is one intent through §6.1.
  static let admitFiles: [String: @Sendable (JSON) throws -> JSON] = Dictionary(uniqueKeysWithValues: try! Corpus.paths()
    .filter { $0.hasPrefix("admit/") && $0 != "admit/requests.json" && pending[$0] == nil }.map { file in
      let run: @Sendable (JSON) throws -> JSON = { try admit($0) }
      return (file, run)
    })

  // The server over the vector's state and limits: the composition its `composition` names, with each product's rules,
  // or else the probe's at its `version`.
  static func makeServer(_ input: JSON) throws -> ModelServer {
    let state = try ServerState(json: input.member("state"))
    let limits = try ServerLimits(json: input["limits"])
    if let name = try input["composition"]?.asString() {
      let composition = try Corpus.composition(name)
      return ModelServer(registry: composition, rules: ComposedServerRules.windmill(registry: composition), state: state, limits: limits)
    }
    return ModelServer(registry: try probe.composed(atVersionOf: input), rules: ProbeServerRules(), state: state, limits: limits)
  }

  static func account(_ input: JSON) throws -> String? {
    let account = try input.member("account")
    return account.isNull ? nil : try account.asString()
  }

  // `account`, the principal a request is served as (null: it carries no credential), or `credential: 'unresolved'`, one
  // sent that resolves to no account.
  static func credential(_ input: JSON) throws -> Credential {
    if try input["credential"]?.asString() == "unresolved" { return .unresolved }
    return try account(input).map(Credential.account) ?? .absent
  }

  // `{headers: [[name, value], …], sessions: {token: account}}`: the principal the raw headers are served as, in the shape
  // `credential(_:)` reads.
  static func credentials(_ input: JSON) throws -> JSON {
    let headers = try input.member("headers").asArray().map { header in
      let pair = try header.asArray()
      guard pair.count == 2 else { throw ServerVectorError("a header is [name, value]") }
      return (name: try pair[0].asString(), value: try pair[1].asString())
    }
    let sessions = try Dictionary(uniqueKeysWithValues: input.member("sessions").asObject().members.map { ($0.key, try $0.value.asString()) })
    switch Credential(headers: headers, sessions: sessions) {
    case .absent: return ["principal": ["account": .null]]
    case .account(let account): return ["principal": ["account": .string(account)]]
    case .unresolved: return ["principal": ["account": .null, "credential": "unresolved"]]
    }
  }

  // `{type, delta: {life?, born?}, idState: {state, born?}}` answers the §4.1 op and the §4.3 verdict.
  static func identityTable(_ input: JSON) throws -> JSON {
    guard let type = probe.type(try input.member("type").asString()) else { throw ServerVectorError("not a probe type") }
    let delta = try input.member("delta")
    let life = try delta["life"].map { json in try Life(json: json) }.map { PlannedLife($0.state, .given($0.stamp)) }
    let born = try delta["born"].map { StampSlot.given(try Stamp(json: $0)) }
    guard let op = IdentityRules.op(of: type, life: life, born: born) else {
      return ["op": "invalid", "verdict": "refuse", "code": "invalid"]
    }
    let idState = try input.member("idState")
    let row = Row(key: RecordKey(type.name, "x"), lattice: Lattice(born: try idState["born"].map { try Stamp(json: $0) }), seq: 0)
    let state: IdState = switch try idState.member("state").asString() {
    case "alive": .alive(row)
    case "dead": .dead(row)
    case "foreign": .foreign
    default: .none
    }
    switch IdentityRules.verdict(op, on: state, born: born, revivable: type.revivable == true) {
    case .apply: return ["op": .string(op.rawValue), "verdict": "apply"]
    case .ok: return ["op": .string(op.rawValue), "verdict": "ok"]
    case .refuse(let code): return ["op": .string(op.rawValue), "verdict": "refuse", "code": code.json]
    }
  }

  // `{from, event, to?}`: the §8.3 target, or the named one iff the table allows it.
  static func scopeMachine(_ input: JSON) throws -> JSON {
    guard let from = ScopeLife(rawValue: try input.member("from").asString()),
          let event = ScopeLife.Event(rawValue: try input.member("event").asString()) else { throw ServerVectorError("not a scope transition") }
    guard let to = from.after(event) else { throw ServerVectorError("no \(event) from \(from)") }
    if let named = try input["to"]?.asString(), named != to.rawValue { throw ServerVectorError("\(event) from \(from) goes to \(to)") }
    return ["to": .string(to.rawValue)]
  }

  static func textMerge(_ input: JSON) throws -> JSON {
    let stored = TextHead(try TextState(json: input.member("stored")))
    let base = try TextBase(json: input.member("base"))
    let mine = try input.member("mine").asString()
    let revisions = try input.member("revisions").asArray().map { (try $0.member("rev").asInteger(), try $0.member("text").asString()) }
    do throws(Refusal) {
      let merged = try TextMerge.merge(head: stored, base: base, mine: mine, workCells: Constants.mergeWorkCells) { rev in
        revisions.first { $0.0 == rev }?.1
      }
      return ["text": .string(merged.text), "conflict": .bool(merged.conflict), "merged": .bool(merged.merged), "baseText": .string(merged.baseText)]
    } catch let refusal {
      return ["refuse": refusal.code.json]
    }
  }

  // `{state, origin, intent, serverNow, limits?}`: §6.1 for one intent, no push bookkeeping.
  static func admit(_ input: JSON, registry: Registry = probe, rules: any ServerRules = ProbeServerRules()) throws -> JSON {
    var state = try ServerState(json: input.member("state"))
    let origin = try input.member("origin")
    let account = try origin.member("account").asString()
    let from: IntentOrigin = try origin.member("kind").asString() == "replica"
      ? .replica(account: account, replica: try origin.member("replica").asString(), n: try origin.member("n").asInteger())
      : .server(account: account, requestId: nil)
    let rules = input["effectPlan"].map { EffectPlanRules(plan: $0) as any ServerRules } ?? rules
    let admission = Admission(registry: registry, rules: rules, limits: try ServerLimits(json: input["limits"]))
    do {
      let admitted = try admission.admit(input.member("intent"), from: from, at: try input.member("serverNow").asInteger(), in: &state)
      return ["result": admitted.result.json, "state": state.json]
    } catch is AdmissionFault where input["effectPlan"]?["fault"] == true {
      return ["fault": true, "state": state.json]
    }
  }

  // `{state, calls}`: §6.3 for each call in order; a call ended by `crashAfter` or `transientAt` answers null, and
  // `faultAt` faults that admit.
  static func requests(_ input: JSON) throws -> JSON {
    var server = try makeServer(input)
    var results: [JSON] = []
    for call in try input.member("calls").asArray() {
      let serverCall = ServerCall(
        account: try call.member("account").asString(), requestId: try call["requestId"]?.asString(),
        tool: try call.member("tool").asString(), args: try call.member("args"), intents: try call.member("intents").asArray())
      let faults = CallFaults(
        crashAfter: try call["crashAfter"].map { Int(try $0.asInteger()) },
        transientAt: try call["transientAt"].map { Int(try $0.asInteger()) },
        faultAt: try call["faultAt"].map { Int(try $0.asInteger()) })
      results.append(server.call(serverCall, at: try call.member("serverNow").asInteger(), faults: faults) ?? .null)
    }
    return ["results": .array(results), "state": server.state.json]
  }

  static func push(_ input: JSON) throws -> JSON {
    var server = try makeServer(input)
    let faults = try input["faults"]?.asArray().map { fault throws -> (Int64, PushFaults.Kind) in
      guard let kind = PushFaults.Kind(rawValue: try fault.member("kind").asString()) else { throw ServerVectorError("not a fault") }
      return (try fault.member("n").asInteger(), kind)
    } ?? []
    let reply = server.push(
      try input.member("request"), credential: try credential(input), at: try input.member("serverNow").asInteger(),
      faults: PushFaults(budget: try input["budget"].map { Int(try $0.asInteger()) }, byN: Dictionary(uniqueKeysWithValues: faults)))
    return ["response": reply.json, "state": server.state.json, "frames": .array(reply.events.map(\.json))]
  }

  // `state` and `live` appear when a `beforePull` admission changed the tables.
  static func pull(_ input: JSON) throws -> JSON {
    var server = try makeServer(input)
    let before = server.state
    let reply = server.pull(try input.member("request"), credential: try credential(input), at: try input.member("serverNow").asInteger())
    var answer: JSON.Object = ["response": reply.json]
    if server.state != before {
      answer["state"] = server.state.json
      answer["live"] = .array(reply.events.map(\.json))
    }
    return .object(answer)
  }

  // protocol/*.jsonl from the server's side: every exchange replayed with its principal, time and injected faults
  // and its response checked, loads applied, every frame a device receives one the server published, and the end
  // state checked.
  static func transcriptDifferences(_ lines: [JSON]) throws -> [String] {
    guard let header = lines.first else { throw ServerVectorError("a transcript starts with its header") }
    var server = ModelServer(registry: probe, rules: ProbeServerRules(), state: try ServerState(json: header.member("server")))
    var published: [LiveEvent] = []
    var accounts: [String: String] = [:]
    var differences: [String] = []
    for line in lines.dropFirst() {
      let place = "step \(line["step"]?.jcsText ?? "?")"
      if line["end"] != nil {
        if server.state.json != line["server"] { differences.append("\(place): the server ends as \(server.state.json.jcsText)") }
      } else if line["server"] == "load" {
        server.restore(try ServerState(json: line.member("state")))
      } else if let http = try line["http"]?.asString() {
        let credential = try self.credential(line)
        let serverNow = try line.member("serverNow").asInteger()
        let inject = line["inject"]
        let reply: Reply
        switch http {
        case "push":
          let faults = try inject?["fault"]?.asArray().map { (try $0.asInteger(), PushFaults.Kind.fault) } ?? []
          reply = server.push(
            try line.member("request"), credential: credential, at: serverNow,
            faults: PushFaults(budget: try inject?["budget"].map { Int(try $0.asInteger()) }, byN: Dictionary(uniqueKeysWithValues: faults)))
        case "pull": reply = server.pull(try line.member("request"), credential: credential, at: serverNow)
        case "hello": reply = server.hello(credential: credential, at: serverNow)
        case let other: throw ServerVectorError("unknown exchange \(other)")
        }
        if reply.json != line["response"] { differences.append("\(place): \(http) answered \(reply.json.jcsText)") }
        published += reply.events
        if let device = try line["device"]?.asString(), let account = credential.account { accounts[device] = account }
      } else if let frame = line["frame"] {
        let device = try line.member("device").asString()
        if !isPublished(frame, to: accounts[device], among: published, by: server) {
          differences.append("\(place): the server never sent \(frame.jcsText)")
        }
      }
    }
    return differences
  }

  // A frame a socket served as `account` received is one of the events, as the server frames it for that socket; a
  // death reaches only a socket whose reference names the dying scope.
  static func isPublished(_ frame: JSON, to account: String?, among events: [LiveEvent], by server: ModelServer) -> Bool {
    events.contains { event in
      if case .death(let key) = event, ScopeKey(key.ref, account: account) != key { return false }
      return server.frame(for: event, to: account) == frame
    }
  }
}

struct ServerVectorError: Error, CustomStringConvertible {
  let description: String

  init(_ description: String) {
    self.description = description
  }
}

struct EffectPlanRules: ServerRules {
  let plan: JSON
  let probe = ProbeServerRules()
  var localCheckTypes: Set<String>? {
    if let types = try? plan["legacyTypes"]?.asArray().map({ try $0.asString() }) { return Set(types) }
    return probe.localCheckTypes
  }

  func check(_ changes: [RecordChange], in context: inout RuleContext) throws(Refusal) -> [PlannedDelta] {
    try probe.check(changes, in: &context)
  }

  func replays(_ command: CheckedCommand, in context: RuleContext) -> Bool { probe.replays(command, in: context) }

  func discoverEffectScopes(in context: RuleContext, command: CheckedCommand?) throws(Refusal) -> Set<ScopeKey> {
    guard let declared = try? (plan["declared"] ?? []).asArray(),
          let scopes = try? declared.map({ try ScopeKey(parsing: $0.asString()) }) else { throw Refusal(.invalid) }
    return probe.discoverEffectScopes(in: context, command: command).union(scopes)
  }

  func run(_ command: CheckedCommand, in context: RuleContext) throws -> CommandOutcome {
    var result = try probe.run(command, in: context)
    for (scope, deltas) in try effects("command", context: context, source: .command) {
      result.into[scope, default: []] += deltas
    }
    if let detail = plan["detail"] { result.detail = detail }
    return result
  }

  func effects(_ changes: [RecordChange], in context: inout RuleContext) throws -> Effects {
    var byScope = try localEffects(changes, in: &context).byScope
    for (scope, deltas) in try effects("check", context: context, source: .check) { byScope[scope, default: []] += deltas }
    return Effects(byScope: byScope)
  }

  func effects(_ stage: String, context: RuleContext, source: ChangeSource) throws(Refusal) -> [ScopeKey: [PlannedDelta]] {
    guard let groups = try? (plan[stage] ?? [:]).asObject() else { throw Refusal(.invalid) }
    var byScope: [ScopeKey: [PlannedDelta]] = [:]
    for (key, values) in groups.members {
      guard let scope = try? ScopeKey(parsing: key), let deltas = try? values.asArray() else { throw Refusal(.invalid) }
      byScope[scope] = try deltas.map { delta throws(Refusal) in
        if let shaped = try? IntentShape.effect(delta, in: scope, source: source, registry: context.registry) { return shaped }
        return try Self.unshaped(delta)
      }
    }
    return byScope
  }

  // A delta that does not shape, as written, for the engine to refuse in admission order; one no planned delta holds is `invalid`.
  static func unshaped(_ json: JSON) throws(Refusal) -> PlannedDelta {
    func slot(_ json: JSON) throws(Refusal) -> StampSlot {
      if json.isNull { return .server }
      guard case .string(let text) = json, let stamp = try? Stamp(text) else { throw Refusal(.invalid) }
      return .given(stamp)
    }

    guard case .object(let object) = json, object.members.allSatisfy({ ["t", "id", "life", "born", "f", "x", "v"].contains($0.key) }),
          case .string(let type)? = object["t"], let id = try? RecordID(json: object["id"] ?? .null)
    else { throw Refusal(.invalid) }
    var delta = PlannedDelta(key: RecordKey(type, id), op: .create)
    if let life = object["life"] {
      guard case .array(let pair) = life, pair.count == 2, case .string(let state) = pair[0],
            let state = Life.State(rawValue: state) else { throw Refusal(.invalid) }
      delta.life = PlannedLife(state, try slot(pair[1]))
    }
    if let born = object["born"] { delta.born = try slot(born) }
    guard case .object(let fields) = object["f"] ?? [:], case .object(let texts) = object["x"] ?? [:],
          case .object(let serials) = object["v"] ?? [:] else { throw Refusal(.invalid) }
    for (name, register) in fields.members {
      guard case .array(let pair) = register, pair.count == 2 else { throw Refusal(.invalid) }
      delta.fields[name] = PlannedRegister(pair[0], try slot(pair[1]))
    }
    for (name, write) in texts.members {
      guard case .object(let parts) = write, parts.members.count == 2, case .string(let text)? = parts["text"],
            let base = try? TextBase(json: parts["base"] ?? .null) else { throw Refusal(.invalid) }
      delta.texts[name] = TextWrite(text: text, base: base)
    }
    for (name, value) in serials.members { delta.serials[name] = value }
    return delta
  }

  func keptRevisions(_ revisions: [Revision]) -> [Revision] { probe.keptRevisions(revisions) }
}
