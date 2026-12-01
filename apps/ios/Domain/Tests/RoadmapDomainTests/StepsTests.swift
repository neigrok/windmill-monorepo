import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncTesting
import Testing

// A roadmap's steps and links: each case of steps-actions.json by its complete decision, and, over the real engine, a
// change made against another phone's delete (INV-1), as the web's harness tells it (harness.test.js).
struct StepsTests {
  @Test(arguments: try Contract.vectors("roadmap/domain/steps-actions.json"))
  func action(_ vector: Vector) throws {
    for scene in [vector, vector.withRecordsReversed] {
      let actual = try RoadmapAct.decision(scene)
      #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
    }
  }

  // An import places its steps as it always has, over random imports whose links run against the import's order, repeat
  // and give a step several prerequisites: the first step that waits for no step before it first, each followed by the
  // links that lead to it in the order the import names them, and keyed after the steps before it under its trunk
  // parent, the first of them, or at the roadmap's root. So the steps and links it creates are in the order of a walk
  // that looks for that step afresh each time, the steps under each parent take keys that rise in that order, and the
  // n-th step under each new parent takes the same key.
  @Test func anImportPlacesItsStepsFirstReadyFirst() throws {
    var random = SeededRandom.fromEnvironment()
    let paste = try #require(try Contract.vectors("roadmap/domain/steps-actions.json").first { $0.input["action"] == .string("ImportSteps") })
    for round in 0..<40 {
      let count = Int.random(in: 1...160, using: &random)
      let rank = (0..<count).shuffled(using: &random)
      var links: [(from: Int, to: Int)] = []
      for to in 0..<count {
        let earlier = (0..<count).filter { rank[$0] < rank[to] }
        for _ in 0..<min(earlier.count, Int.random(in: 0...3, using: &random)) { links.append((earlier.randomElement(using: &random)!, to)) }
      }
      let parents = (0..<count).map { step in
        links.filter { $0.to == step }.map(\.from).reduce(into: [Int]()) { found, from in if !found.contains(from) { found.append(from) } }
      }
      var waiting = parents.map(\.count)
      var placed: [Int] = []
      while let next = waiting.firstIndex(of: 0) {
        waiting[next] = -1
        for to in Set(links.filter { $0.from == next }.map(\.to)) { waiting[to] -= 1 }
        placed.append(next)
      }
      var input = try paste.input.asObject()
      var act = try input.member("input").asObject()
      act["imported"] = [
        "steps": .array((0..<count).map { ["key": .string("k\($0)"), "label": .string("Step \($0)")] }),
        "links": .array(links.map { .array([.string("k\($0.from)"), .string("k\($0.to)")]) }),
      ]
      act["under"] = nil
      input["input"] = .object(act)
      input["ids"] = .array((0..<count).map { .string("m\($0)") })
      let decision = try RoadmapAct.decision(Vector(file: paste.file, name: "import \(round)", input: .object(input), expect: .null))
      let created = try decision.member("decision").member("write").member("segments").asArray().flatMap { segment in
        try segment.member("gesture").member("changes").asArray().filter { $0["t"] == .string("node") || $0["t"] == .string("edge") }
      }
      let id = { (step: Int) -> JSON in .string("m\(step)") }
      let expected: [JSON] = placed.flatMap { step in [["node", id(step)]] + parents[step].map { ["edge", .array([id($0), id(step)])] } }
      #expect(try created.map { .array([try $0.member("t"), try $0.member("id")]) } == expected, "seed \(random.seed), round \(round)")
      let ords = try Dictionary(uniqueKeysWithValues: created.filter { $0["t"] == .string("node") }.map { node in
        (try node.member("id"), try node.member("f").member("ord").asString())
      })
      var under: [Int?: [String]] = [:]
      for step in placed { under[parents[step].first, default: []].append(try #require(ords[id(step)])) }
      for (parent, keys) in under {
        #expect(zip(keys, keys.dropFirst()).allSatisfy { $0.utf8.lexicographicallyPrecedes($1.utf8) }, "seed \(random.seed), round \(round), under \(String(describing: parent))")
      }
      let newParents = under.filter { $0.key != nil }.values
      for place in 0..<(newParents.map(\.count).max() ?? 0) {
        #expect(Set(newParents.compactMap { $0.count > place ? $0[place] : nil }).count == 1, "seed \(random.seed), round \(round), place \(place)")
      }
    }
  }

  // A roadmap of the steps named, each following the one before it, made on the phone and taken by the server, which a
  // tablet of the same account then holds too.
  static func chained(_ labels: [String]) throws -> (phone: Harness, tablet: Harness, tree: ID<RoadmapEntry>, steps: [ID<RoadmapStep>]) {
    let phone = RoadmapsTests.phone()
    guard case .committed(let created, _) = try phone.runner.runAct(CreateRoadmap(title: "Learn Rust")) else {
      throw ContractError("the roadmap was not created")
    }
    var steps: [ID<RoadmapStep>] = []
    for label in labels {
      let act = CreateStep(tree: created.tree, step: RoadmapStep.Changes(label: label, icon: "book"), prerequisites: steps.suffix(1))
      guard case .committed(let step, _) = try phone.runner.runAct(act) else { throw ContractError("the step \(label) was not created") }
      steps.append(step)
    }
    phone.sync()
    let tablet = phone.device()
    phone.sync()
    return (phone, tablet, created.tree, steps)
  }

  // The device's note of a roadmap, as its row holds it.
  static func note(of tree: ID<RoadmapEntry>, on phone: Harness) throws -> JSON {
    try phone.runner.read(tree.tree) { (scope: Reader) throws -> JSON in try scope.device("landing:\(tree)") ?? .null }
  }

  static func drawn(_ tree: ID<RoadmapEntry>, on phone: Harness) throws -> [[JSON]] {
    try phone.drawn(RoadmapStep.self, in: tree.tree).map { (step: RoadmapStep) -> [JSON] in [step.id.json, .string(step.label), .string(step.icon)] }
  }

  // §5 A step's delete is held: Undo during the hold brings the step back, and once the hold ends the delete stands.
  @Test func aStepsDeleteIsHeldAndAnUndoInItsHoldBringsTheStepBack() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    guard case .committed(_, let held) = try phone.runner.runAct(DeleteStep(tree: tree, step: basics)) else {
      Issue.record("the step was not deleted")
      return
    }
    #expect(held.releaseAt == phone.clock.nowMs() + Constants.holdMs)
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).isEmpty)
    #expect(try phone.stored(RoadmapStep.self, in: tree.tree).map(\.id) == [basics])
    #expect(try phone.runner.cancelHeld(held.gestureId))
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.id) == [basics])
    guard case .committed(_, let again) = try phone.runner.runAct(DeleteStep(tree: tree, step: basics)) else {
      Issue.record("the step was not deleted again")
      return
    }
    phone.advance(ms: Constants.holdMs)
    #expect(try !phone.runner.cancelHeld(again.gestureId))
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).isEmpty)
  }

  // INV-1, the change made before the delete arrived. The tablet deletes the step and leaves the app, so its hold is
  // released and sent: the server holds the step dead, and the phone, which has not heard, still draws it. The phone's
  // change carries the step's life, the server admits it and revives the step, and both draw it changed. The phone never
  // found the step absent, so its note is the one its create left.
  @Test func aChangeMadeBeforeAnotherPhonesDeleteArrivedIsAdmittedAndTheStepIsPresentOnBoth() throws {
    let (phone, tablet, tree, steps) = try Self.chained(["Basics"])
    let basics = steps[0]
    guard case .committed = try tablet.runner.runAct(DeleteStep(tree: tree, step: basics)) else {
      Issue.record("the step was not deleted")
      return
    }
    tablet.leave()
    let scope = try #require(ScopeKey(tree.tree, account: "acct-1"))
    #expect(phone.server.state.rows[scope]?[RecordKey(RoadmapStep.type, basics.record)]?.lattice.life?.isAlive == false)
    #expect(try Self.drawn(tree, on: phone) == [[basics.json, "Basics", "book"]])
    guard case .committed = try phone.runner.runAct(ChangeStep(tree: tree, step: basics, changes: RoadmapStep.Changes(label: "The basics"))) else {
      Issue.record("the step was not changed")
      return
    }
    phone.sync()
    #expect(try Self.drawn(tree, on: phone) == [[basics.json, "The basics", "book"]])
    #expect(try Self.drawn(tree, on: tablet) == [[basics.json, "The basics", "book"]])
    #expect(try Self.note(of: tree, on: phone) == ["nodes": [basics.json], "edges": [], "revived": [], "names": []])
    #expect(try phone.notices(RoadmapRefusal.self).isEmpty && tablet.notices(RoadmapRefusal.self).isEmpty)
  }

  // INV-1, the change made after. Once the tablet's delete has reached the phone it holds no record of the step, only its
  // spent id. A change revives the step with the field it names, and the server's revival keeps the others, so both draw
  // the step with its icon. The phone notes the step it brought back, and that write lets go of the step its create
  // noted, which had landed and said nothing.
  @Test func aChangeMadeWhenThePhoneKeepsOnlyTheStepsSpentIdBringsItBackWithEveryFieldTheServerKept() throws {
    let (phone, tablet, tree, steps) = try Self.chained(["Basics"])
    let basics = steps[0]
    guard case .committed = try tablet.runner.runAct(DeleteStep(tree: tree, step: basics)) else {
      Issue.record("the step was not deleted")
      return
    }
    phone.advance(ms: Constants.holdMs)
    phone.sync()
    let held = try phone.runner.read(tree.tree) { (scope: Reader) throws -> [Bool] in
      let steps = scope.repository(RoadmapStep.self)
      return [try steps.record(basics, in: .drawn) == nil, try steps.spentBorn(basics) != nil]
    }
    #expect(held == [true, true])
    guard case .committed = try phone.runner.runAct(ChangeStep(tree: tree, step: basics, changes: RoadmapStep.Changes(label: "The basics"))) else {
      Issue.record("the step was not changed")
      return
    }
    #expect(try Self.note(of: tree, on: phone) == ["nodes": [], "edges": [], "revived": [basics.json], "names": []])
    phone.sync()
    #expect(try Self.drawn(tree, on: phone) == [[basics.json, "The basics", "book"]])
    #expect(try Self.drawn(tree, on: tablet) == [[basics.json, "The basics", "book"]])
    #expect(try phone.notices(RoadmapRefusal.self).isEmpty && tablet.notices(RoadmapRefusal.self).isEmpty)
  }
}
