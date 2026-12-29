import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import Testing

// K-3, undo.json and folders-undo.json: each scene played on the kit's harness over the model server with roadmap's rules, its acts and a note's
// draft saves, then their Undo and Redo, outcome for outcome as the corpus README's Undo section states them. A proposal is
// minted as a turn mints one, and an applied one undone as a surface undoes it.
struct UndoTests {
  @Test(arguments: try ["undo", "folders-undo"].flatMap { try Contract.vectors("roadmap/domain/\($0).json") })
  func scene(_ vector: Vector) throws {
    var scene = UndoScene(signedOut: vector.input["signedOut"] == true)
    let outcomes = try scene.play(try vector.input.member("steps").asArray())
    #expect(outcomes == vector.expect, "\(vector)\n  got    \(outcomes.jcsText)\n  expect \(vector.expect.jcsText)")
  }
}

// A scene's phones, `a` first, and the roles its steps name, in the order they were first named: what each act or save was
// given and answered, the Undo its receipt carries, or the Redo since, and the request of its latest Undo or Redo, which a
// Redo and a read name.
struct UndoScene {
  struct Role {
    let input: JSON
    let result: JSON
    var undo: UndoHandle?
    var requestId: String?
  }

  var phones: [String: Harness]
  var roles: [(name: String, role: Role)] = []

  init(signedOut: Bool = false) {
    phones = ["a": RoadmapsTests.phone(signedOut: signedOut)]
  }

  mutating func play(_ steps: [JSON]) throws -> JSON {
    var outcomes: [JSON] = []
    for step in steps {
      if let device = step["device"] {
        phones[try device.asString()] = try phone("a").device()
        continue
      }
      if let outcome = try play(step, on: try phone(try step["on"]?.asString() ?? "a")) { outcomes.append(outcome) }
    }
    return ["outcomes": .array(outcomes)]
  }

  // One step's outcome, nil for a sync or a move of the clock.
  mutating func play(_ step: JSON, on phone: Harness) throws -> JSON? {
    if let action = step["run"] {
      let input = try bound(step.member("input"))
      let (outcome, result, undo): (JSON, JSON, UndoHandle?) = switch try RoadmapAct(try action.asString(), input).run(phone.runner) {
      case .committed(let result, let receipt): ("committed", result, receipt.undo)
      case .unchanged(let result): ("unchanged", result, nil)
      case .refused(let refusal): (["refused": refusal.form], .null, nil)
      }
      try remember(step, Role(input: input, result: result, undo: undo))
      return outcome
    }
    if let saved = step["save"] {
      guard saved == "StepNote" else { throw ContractError("no draft \(saved) to save") }
      let input = try bound(step.member("input"))
      let (tree, note): (ID<RoadmapEntry>, ID<StepNote>) = (try input.id("tree"), try input.id("step"))
      var draft = try phone.runner.open(note, in: tree.overlay, orNew: StepNote(id: note))
      draft.current.text = try input.member("text").asString()
      let (outcome, undo): (JSON, UndoHandle?) = switch phone.runner.save(&draft, in: tree.overlay, SaveStepNote.self) {
      case .saved(let receipt): ("saved", receipt?.undo)
      case .refused: ("refused", nil)
      case .failed: ("failed", nil)
      }
      try remember(step, Role(input: input, result: .null, undo: undo))
      return outcome
    }
    if step["sync"] == true {
      try self.phone("a").sync()
      return nil
    }
    if let ms = step["advance"] {
      try self.phone("a").advance(ms: try ms.asInteger())
      return nil
    }
    if let name = step["undo"] {
      let (index, role) = try self.role(name)
      guard let act = role.undo else { throw ContractError("\(name) committed no act") }
      let undone = try phone.runner.undo(act)
      roles[index].role.requestId = undone.requestId ?? role.requestId
      return undone.form
    }
    if let name = step["redo"] {
      let (index, role) = try self.role(name)
      guard let requestId = role.requestId, let act = role.undo else { throw ContractError("\(name) was not undone") }
      let slots = step["subtree"] == true ? try Self.subtreeRedo(of: role, under: phone.runner.mint(RoadmapEntry.self)) : nil
      let redone = try phone.runner.redo(requestId, of: act, productSlots: slots)
      roles[index].role.requestId = redone.result.requestId ?? role.requestId
      if let undo = redone.undo { roles[index].role.undo = undo }
      return redone.result.form
    }
    if let propose = step["propose"] {
      let input = try bound(propose)
      let treeId = try input.member("treeId").asString()
      let tree = ID<RoadmapEntry>(RecordID(treeId))
      let answer = RoadmapProposals.answer(input, over: try StandingRoadmaps(reading: phone.runner), about: treeId, reads: nil) { (mint: ProposalMint) -> String in
        switch mint {
        case .coachProposal: phone.runner.mint(CoachProposal.self).description
        case .node: phone.runner.mint(RoadmapStep.self, in: tree.tree).description
        case .kind: phone.runner.mint(RoadmapKind.self, in: tree.tree).description
        }
      }
      guard case .minted(let proposal, let result) = answer else { throw ContractError("the scene's proposal is refused: \(answer)") }
      let id: ID<CoachProposal> = ID(RecordID(try result.member("proposalId").asString()))
      let mint = MintProposal(proposal: id, treeId: treeId, thread: ID(try RecordID(json: bound(step.member("thread")))),
                              message: ID(try RecordID(json: bound(step.member("message")))),
                              changes: proposal.changes, base: proposal.base.map(\.json))
      let outcome: JSON = switch try phone.runner.runAct(mint) {
      case .committed: "committed"
      case .unchanged: "unchanged"
      case .refused(let refusal): ["refused": refusal.form]
      }
      try remember(step, Role(input: input, result: ["proposal": id.json, "changes": .array(proposal.changes)], undo: nil))
      return outcome
    }
    if let name = step["undoProposal"] {
      let (index, role) = try self.role(name)
      guard let act = role.undo else { throw ContractError("\(name) applied no act") }
      let undone = try phone.runner.undo(act)
      roles[index].role.requestId = undone.requestId ?? role.requestId
      let marked: JSON = switch try phone.runner.runAct(ProposalUndone(try role.input.id("proposal"), undo: undone)) {
      case .committed(let outcome, _), .unchanged(let outcome): .string(outcome.rawValue)
      case .refused(let refusal): ["refused": refusal.form]
      }
      return ["inverse": undone.form, "outcome": marked]
    }
    if let name = step["read"] {
      guard let requestId = try self.role(name).role.requestId else { throw ContractError("\(name) was not undone") }
      return try phone.runner.inverseResult(requestId).form
    }
    if let name = step["cancelHeld"] {
      guard let act = try self.role(name).role.undo else { throw ContractError("\(name) committed no act") }
      return ["cancelHeld": .bool(try phone.runner.cancelHeld(act.actId))]
    }
    if let thread = step["conversation"] {
      let id: ID<CoachThread> = ID(try RecordID(json: try bound(thread)))
      let conversation = try phone.runner.read(CoachThread.scope) { try Conversation.read($0, thread: id) }
      return ["conversation": conversation.map { ["messages": .of($0.messages.count), "fates": .of($0.fates.count)] } ?? .null]
    }
    if step["made"] == true {
      let made = try phone.runner.read(RoadmapEntry.scope) { try $0.devices(prefix: "made:") }.members.map { JSON.string(String($0.key.dropFirst("made:".count))) }
      guard case .array(let names) = named(.array(made)) else { throw ContractError("the made rows name no roadmaps") }
      return ["made": .array(try names.sorted { try $0.asString().utf16.lexicographicallyPrecedes(try $1.asString().utf16) })]
    }
    if let inspect = step["inspect"] {
      let type = try inspect.member("t").asString()
      let fields = try inspect.member("fields").asArray().map { try $0.asString() }
      let records = try phone.runner.read(try ScopeRef(try bound(inspect.member("scope")).asString())) { try $0.records(in: .drawn) }
      let rows = records.filter { $0.isVisible && $0.type.utf8.elementsEqual(type.utf8) }.map { (record: Record) -> JSON in
        .object(JSON.Object(uniqueKeysWithValues: fields.map { (name: String) -> (String, JSON) in
          (name, name == "id" ? record.id.json : record.values[name] ?? record.texts[name].map { .string($0.text) } ?? .null)
        }))
      }
      return [type: .array(rows.map(named).sorted { $0.jcsPrecedes($1) })]
    }
    throw ContractError("no scene step \(step.jcsText)")
  }

  func phone(_ name: String) throws -> Harness {
    guard let phone = phones[name] else { throw ContractError("no phone \(name) in the scene") }
    return phone
  }

  func role(_ name: JSON) throws -> (index: Int, role: Role) {
    let name = try name.asString()
    guard let index = roles.firstIndex(where: { $0.name.utf8.elementsEqual(name.utf8) }) else { throw ContractError("no scene role \(name)") }
    return (index, roles[index].role)
  }

  // A role keeps the place it was first named in.
  mutating func remember(_ step: JSON, _ role: Role) throws {
    guard let name = try step["as"]?.asString() else { return }
    guard let index = roles.firstIndex(where: { $0.name.utf8.elementsEqual(name.utf8) }) else {
      roles.append((name, role))
      return
    }
    roles[index].role = role
  }

  // An input with each `$role` or `$role.path` it names replaced by that role's result, or the part of it the path names; a
  // name inside a longer text, as in a scope, by that text.
  func bound(_ value: JSON) throws -> JSON {
    switch value {
    case .array(let items): return .array(try items.map(bound))
    case .object(let object): return .object(JSON.Object(uniqueKeysWithValues: try object.members.map { ($0.key, try bound($0.value)) }))
    case .string(let text) where text.contains("$"):
      if let whole = text.wholeMatch(of: /\$([\w.]+)/) { return try lookup(String(whole.1)) }
      var replaced = ""
      var rest = text[...]
      for match in text.matches(of: /\$([\w.]+)/) {
        replaced += text[rest.startIndex..<match.range.lowerBound]
        replaced += try lookup(String(match.1)).asString()
        rest = text[match.range.upperBound...]
      }
      return .string(replaced + rest)
    default: return value
    }
  }

  func lookup(_ path: String) throws -> JSON {
    let keys = path.split(separator: ".").map(String.init)
    var found = try role(.string(keys[0])).role.result
    for key in keys.dropFirst() {
      guard let member = found[key] else { throw ContractError("$\(path) names nothing") }
      found = member
    }
    return found
  }

  // What a scene reads back, each minted id named by the first role holding it, any other minted id `<new>`.
  func named(_ value: JSON) -> JSON {
    let minted = /[tf]_[0-9a-f]{16}|[0-9a-z]{16}/
    var known: [(id: String, path: String)] = []
    func walk(_ found: JSON, _ path: String) {
      switch found {
      case .string(let text) where text.wholeMatch(of: minted) != nil && !known.contains(where: { $0.id.utf8.elementsEqual(text.utf8) }):
        known.append((text, path))
      case .array(let items): for (index, item) in items.enumerated() { walk(item, "\(path).\(index)") }
      case .object(let object): for member in object.members { walk(member.value, "\(path).\(member.key)") }
      default: break
      }
    }
    for (name, role) in roles { walk(role.result, "$\(name)") }
    func rename(_ item: JSON) -> JSON {
      switch item {
      case .string(let text):
        if let path = known.first(where: { $0.id.utf8.elementsEqual(text.utf8) })?.path { return .string(path) }
        return text.wholeMatch(of: minted) == nil ? item : "<new>"
      case .array(let items): return .array(items.map(rename))
      case .object(let object): return .object(JSON.Object(uniqueKeysWithValues: object.members.map { ($0.key, rename($0.value)) }))
      default: return item
      }
    }
    return rename(value)
  }

  // R-8: a Redo of a subtree's creation plants a fresh one, by the product's slots.
  static func subtreeRedo(of role: Role, under fresh: ID<RoadmapEntry>) throws -> [ProductSlot] {
    let creation = CreateSubtree(tree: try role.input.id("tree"), step: try role.input.id("step"))
    return creation.redo((root: try role.result.id("root"), revived: try role.result.member("revived").asBool()), under: fresh)
  }
}

extension InverseResult {
  // The result without its ids.
  var form: JSON {
    switch self {
    case .cancelled(_, _, let changed): ["kind": "cancelled", "changed": .bool(changed)]
    case .pending(_, _, let localChanged): ["kind": "pending", "localChanged": .bool(localChanged)]
    case .settled(_, _, let changed, let applied, let skipped):
      ["kind": "settled", "changed": .bool(changed), "appliedCount": JSON(applied), "skippedCount": JSON(skipped)]
    case .unavailable(_, let reason): ["kind": "unavailable", "reason": .string(reason)]
    }
  }

  // The request a Redo or a read names, none for an inverse that is unavailable.
  var requestId: String? {
    switch self {
    case .cancelled(let id, _, _), .pending(let id, _, _), .settled(let id, _, _, _, _): id
    case .unavailable: nil
    }
  }
}
