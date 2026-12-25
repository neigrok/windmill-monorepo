import SyncAPI
import SyncCore
import SyncReplica
import SyncStore
import Synchronization

// The corpus's client-step language (corpus/README.md "Client steps"): a device, queues of identities, and steps whose
// answers, ended entries and telemetry a vector expects. `ClientDevice` is what the steps drive: the planners over an
// in-memory device here, and the store's transactions in the store's tests.

public protocol ClientDevice {
  // A nil gesture is a read-and-commit that decides none: nothing is written and the outcome is nil.
  mutating func commit(_ gesture: Gesture?, in scope: ScopeRef, instance: Instance, identities: IdentitySource) throws -> CommitOutcome?
  mutating func commitAct(_ segments: [ScopedGesture]?, undo: ActUndo?, instance: Instance, identities: IdentitySource) throws -> ActCommitOutcome?
  // K-3 Undo of an act (§7.3): an inverse request, its result, and an act's release.
  mutating func requestInverse(_ actId: String, slots: [ActUndo.Segment]?, instance: Instance, identities: IdentitySource) throws -> InverseResult
  func readInverseResult(_ requestId: String) throws -> InverseResult
  mutating func releaseReversibleAct(_ actId: String) throws -> Bool
  mutating func release(_ localId: String) throws -> Bool
  mutating func releaseAll() throws
  mutating func releaseDue(at deviceNow: Int64) throws
  mutating func undo(_ gestureId: String) throws -> Bool
  // D-17: the active replica's notice takes `dismissed`, true; a notice the replica does not hold is left alone, false.
  mutating func dismiss(_ noticeId: String) throws -> Bool
  // §7.6: one product's notices in the active replica, and how many of its stored notices do not decode.
  func notices(of product: String) throws -> (notices: [Notice], unread: Int)
  mutating func push(limit: Int?, at deviceNow: Int64) throws -> PushRequest?
  // One transaction of a push answer, on the active replica.
  mutating func apply(_ step: PushStep, instance: inout Instance, timing: Timing, identities: IdentitySource) throws
  // A hello's answer on the active replica: nil, or why the replica stops, having applied nothing (§2.4 One registry a
  // product).
  mutating func hello(_ answer: Answer<HelloResponse>, timing: Timing) throws -> HelloStop?
  mutating func start(backup: BackupCopy, instance: inout Instance, identities: IdentitySource) throws -> EngineStart
  // Nil when no scope asked is pulled, so nothing is sent.
  mutating func pullRequest(_ scopes: [ScopeRef]) throws -> PullRequest?
  // One transaction of a pull answer on the active replica, against `subscribed`: a page's outcome, and slices to follow.
  mutating func apply(_ step: PullStep, subscribed: [ScopeRef], instance: inout Instance, timing: Timing,
                      identities: IdentitySource) throws -> (outcome: PageOutcome?, unsettled: Bool)
  // One settling slice of `scope` on the active replica: true while covered entries are left.
  mutating func settle(_ scope: ScopeRef, count: Int) throws -> Bool
  // §7.7 the puller's release of a joined scope whose pulls keep failing, on the active replica: true when it released one.
  mutating func releaseJoined(_ scope: ScopeRef) throws -> Bool
  // A frame and all its settling, in one transaction.
  mutating func apply(_ frame: LiveFrame, subscribed: [ScopeRef], instance: Instance) throws -> FrameOutcome
  mutating func subscribe(_ scope: ScopeRef) throws -> SubscribeOutcome
  // Unsubscribes what `set` leaves out; the set it read.
  mutating func reconcile(_ set: SubscriptionSet) throws -> [ScopeRef]
  mutating func signIn(account: String, holdsRecords: [String: Bool], decisions: [String: LineageAnswer],
                       counted: [String: [String]], identities: IdentitySource) throws -> SignIn
  mutating func beginSignIn(account: String) throws
  mutating func cancelSignIn(account: String) throws -> String
  mutating func signOut(choice: SignOutChoice?, counted: [String]?, identities: IdentitySource) throws -> SignOut
  mutating func discardUnsent(_ replica: String) throws
  mutating func reidentify(instance: inout Instance, identities: IdentitySource) throws
  mutating func changeEpoch(to epoch: String, instance: inout Instance, identities: IdentitySource) throws
  func anonCount(of product: String, in replica: String) throws -> [String: Int]
  // The active replica with every row loaded, which a `view` step folds.
  func activeReplica() throws -> LoadedReplica
  // The whole store in the corpus's device form, and every event since the device was built.
  func dump() throws -> JSON
  var events: [EngineEvent] { get }
}

// The client planners over one in-memory device: each step changes the loaded copy.
public struct PlannedDevice: ClientDevice {
  public private(set) var device: LoadedDevice
  let commits: CommitPlanner
  let hold: Hold
  let pushes: PushPlanner
  let pages: PageApplier
  let lifecycle: ReplicaLifecycle
  let inverses: Inverses

  public init(_ device: LoadedDevice, registry: Registry, limits: Limits, deviceHooks: DeviceHooks = .none) {
    self.device = device
    commits = CommitPlanner(registry: registry, limits: limits)
    hold = Hold(registry: registry)
    pushes = PushPlanner(registry: registry, limits: limits, hooks: deviceHooks)
    pages = PageApplier(registry: registry)
    lifecycle = ReplicaLifecycle(registry: registry, hooks: deviceHooks)
    inverses = Inverses(registry: registry)
  }

  public var events: [EngineEvent] { device.events }

  public mutating func commit(_ gesture: Gesture?, in scope: ScopeRef, instance: Instance, identities: IdentitySource) throws -> CommitOutcome? {
    let gestureIdTaken = gesture?.gestureId.map(device.carries(gestureId:)) ?? false
    let identities = UniqueGestureIDs(identities, carries: device.carries(gestureId:))
    return try device.modify(device.active) { replica in
      guard let gesture else {
        try commits.checkWritable(replica.meta)
        return nil
      }
      return try commits.commit(gesture, in: scope, to: &replica, as: instance, identities: identities, gestureIdTaken: gestureIdTaken)
    }
  }

  public mutating func commitAct(_ segments: [ScopedGesture]?, undo: ActUndo?, instance: Instance, identities: IdentitySource) throws -> ActCommitOutcome? {
    let identities = UniqueGestureIDs(identities, carries: device.carries(gestureId:))
    return try device.modify(device.active) { replica in
      try commits.checkWritable(replica.meta)
      guard let segments, !segments.isEmpty else { return nil }
      var working = replica
      let plan = try commits.undoPlan(undo, scopes: segments.map(\.scope), in: replica)
      let gestureId = try identities.gestureID()
      let firstOrder = replica.nextCommitOrder
      let held = segments.contains { $0.gesture.hold }
      var offset = 0
      var receipts: [ActSegmentReceipt] = []
      var retired: [String] = [], superseded: [String] = []
      var wrote = false
      var wroteRows: [String: String] = [:]
      for (index, item) in segments.enumerated() {
        var gesture = item.gesture
        gesture.gestureId = gestureId; gesture.hold = held
        let before = working
        let capture = plan?.opts(index) == true ? try commits.capture(for: gesture, in: item.scope) : nil
        switch try commits.commit(gesture, in: item.scope, to: &working, as: instance, identities: identities,
                                  gestureIdTaken: false, actOffset: offset, actFirstOrder: firstOrder, capture: capture) {
        case .refused(let code, let detail, _): return .refused(segment: index, code: code, detail: detail)
        case .committed(let receipt):
          let changed = !receipt.localIds.isEmpty || !receipt.retired.isEmpty || !receipt.superseded.isEmpty || !gesture.local.isEmpty
          if changed { wrote = true } else { working = before }
          if let product = commits.registry.product(of: item.scope) { for row in gesture.local { wroteRows[row.key] = product } }
          receipts.append(ActSegmentReceipt(scope: item.scope, stamp: changed ? receipt.stamp : nil, localIds: receipt.localIds, ids: receipt.ids))
          offset += receipt.localIds.count
          for id in receipt.retired where !retired.contains(id) { retired.append(id) }
          for id in receipt.superseded where !superseded.contains(id) { superseded.append(id) }
        }
      }
      guard wrote else { return nil }
      try commits.record(act: gestureId, plan: plan, receipts: receipts, wroteRows: wroteRows, in: &working)
      replica = working
      return .committed(ActReceipt(gestureId: gestureId, segments: receipts, retired: retired, superseded: superseded,
                                  releaseAt: held && offset > 0 ? instance.deviceNow + commits.limits.holdMs : nil))
    }
  }

  public mutating func requestInverse(_ actId: String, slots: [ActUndo.Segment]?, instance: Instance, identities: IdentitySource) throws -> InverseResult {
    let identities = UniqueGestureIDs(identities, carries: device.carries(gestureId:))
    return try device.modify(device.active) { try inverses.request(actId, replacing: slots, in: &$0, as: instance, identities: identities) }
  }

  public func readInverseResult(_ requestId: String) throws -> InverseResult {
    inverses.read(requestId, in: device.activeReplica)
  }

  public mutating func releaseReversibleAct(_ actId: String) throws -> Bool {
    device.modify(device.active) { inverses.release(actId, in: &$0) }
  }

  public mutating func release(_ localId: String) throws -> Bool {
    try device.modify(device.active) { try hold.release(localId, in: &$0) }
  }

  public mutating func releaseAll() throws {
    try device.modify(device.active) { try hold.releaseAll(in: &$0) }
  }

  public mutating func releaseDue(at deviceNow: Int64) throws {
    try device.modify(device.active) { try hold.releaseDue(at: deviceNow, in: &$0) }
  }

  public mutating func undo(_ gestureId: String) throws -> Bool {
    try device.modify(device.active) { try hold.undo(gestureId, in: &$0) }
  }

  public func notices(of product: String) throws -> (notices: [Notice], unread: Int) {
    (device.activeReplica.notices(of: product), device.activeReplica.unreadNotices.count)
  }

  public mutating func dismiss(_ noticeId: String) throws -> Bool {
    device.modify(device.active) { $0.dismiss(notice: noticeId) }
  }

  public mutating func push(limit: Int?, at deviceNow: Int64) throws -> PushRequest? {
    try device.modify(device.active) { try pushes.number(&$0, limit: limit, at: deviceNow) }
  }

  public mutating func apply(_ step: PushStep, instance: inout Instance, timing: Timing, identities: IdentitySource) throws {
    try device.modify(device.active) { try pushes.apply(step, to: &$0, instance: &instance, timing: timing, identities: identities) }
  }

  // The device holds no credential beside the vector's, so an answer handled as a 401 pauses the replica at once.
  public mutating func hello(_ answer: Answer<HelloResponse>, timing: Timing) throws -> HelloStop? {
    device.modify(device.active) { replica in
      switch lifecycle.receive(answer, in: &replica, timing: timing) {
      case .stopped(let stop):
        return stop
      case .unauthenticated:
        replica.update { $0.authPaused = true }
        return nil
      case .heard:
        return nil
      }
    }
  }

  public mutating func start(backup: BackupCopy, instance: inout Instance, identities: IdentitySource) throws -> EngineStart {
    try lifecycle.start(&device, backup: backup, instance: &instance, identities: identities)
  }

  public mutating func pullRequest(_ scopes: [ScopeRef]) throws -> PullRequest? {
    pages.plan(scopes, in: device.activeReplica).request
  }

  public mutating func apply(_ step: PullStep, subscribed: [ScopeRef], instance: inout Instance, timing: Timing,
                             identities: IdentitySource) throws -> (outcome: PageOutcome?, unsettled: Bool) {
    try device.modify(device.active) {
      try pages.apply(step, to: &$0, subscribed: Set(subscribed), instance: &instance, timing: timing, identities: identities)
    }
  }

  public mutating func settle(_ scope: ScopeRef, count: Int) throws -> Bool {
    try device.modify(device.active) { try pages.settle(scope, count: count, in: &$0).left }
  }

  public mutating func releaseJoined(_ scope: ScopeRef) throws -> Bool {
    try device.modify(device.active) { try pages.releaseJoined(scope, in: &$0) }
  }

  public mutating func apply(_ frame: LiveFrame, subscribed: [ScopeRef], instance: Instance) throws -> FrameOutcome {
    try device.modify(device.active) {
      try pages.apply(frame, to: &$0, subscribed: Set(subscribed), settling: .max, instance: instance).outcome
    }
  }

  public mutating func subscribe(_ scope: ScopeRef) throws -> SubscribeOutcome {
    device.modify(device.active) { lifecycle.subscribe(&$0, to: scope) }
  }

  public mutating func reconcile(_ set: SubscriptionSet) throws -> [ScopeRef] {
    try device.modify(device.active) { replica in
      try lifecycle.forgetClosedTrees(&replica, opened: set.opened)
      let scopes = try lifecycle.subscriptionSet(of: replica, set)
      try lifecycle.reconcile(&replica, subscribed: Set(scopes))
      return scopes
    }
  }

  public mutating func signIn(account: String, holdsRecords: [String: Bool], decisions: [String: LineageAnswer],
                              counted: [String: [String]], identities: IdentitySource) throws -> SignIn {
    try lifecycle.signIn(&device, account: account, holdsRecords: holdsRecords, decisions: decisions, counted: counted, identities: identities)
  }

  public mutating func beginSignIn(account: String) throws {
    try lifecycle.beginSignIn(&device, account: account)
  }

  public mutating func cancelSignIn(account: String) throws -> String {
    try lifecycle.cancelSignIn(&device, account: account)
  }

  public mutating func signOut(choice: SignOutChoice?, counted: [String]?, identities: IdentitySource) throws -> SignOut {
    try lifecycle.signOut(&device, choice: choice, counted: counted, identities: identities)
  }

  public mutating func discardUnsent(_ replica: String) throws {
    try lifecycle.discardUnsent(replica, in: &device)
  }

  public mutating func reidentify(instance: inout Instance, identities: IdentitySource) throws {
    try device.modify(device.active) { try lifecycle.reidentify(&$0, instance: &instance, identities: identities) }
  }

  public mutating func changeEpoch(to epoch: String, instance: inout Instance, identities: IdentitySource) throws {
    try device.modify(device.active) { try lifecycle.changeEpoch(to: epoch, in: &$0, instance: &instance, identities: identities) }
  }

  public func anonCount(of product: String, in replica: String) throws -> [String: Int] {
    guard let replica = device.replica(replica) else { throw VectorError("no replica \(replica)") }
    return lifecycle.anonCount(of: product, in: replica)
  }

  public func activeReplica() throws -> LoadedReplica { device.activeReplica }

  public func dump() throws -> JSON { device.json }
}

// MARK: - The runner

// What one device's steps share: the registry, its identity queues, the actor its instance holds, the requests awaiting
// answers with the replica a pull was made for, and the subscription set the last `reconcile` fixed.
public struct StepContext {
  public let registry: Registry
  public let identities: QueuedIdentities
  public var actor: Stamp.Actor
  var lastPush: PushRequest?
  var lastPull: (request: PullRequest?, replica: String)?
  var subscribed: [ScopeRef]?
  var opened: [ScopeRef] = []
  // §2.4 One registry a product: why a hello stopped the whole store, held in memory as the engine holds it; and whether an
  // engine start still waits for a hello that names the registry. While either holds, `push` and `pull` send nothing and
  // answer null; a 200 hello that names it ends both.
  var registryStop: HelloStop?
  var awaitsHello = false

  public init(registry: Registry, identities: QueuedIdentities, actor: Stamp.Actor) {
    self.registry = registry
    self.identities = identities
    self.actor = actor
  }

  var holdsRequests: Bool { registryStop != nil || awaitsHello }
}

public enum ClientSteps {
  public static let actor = "r_aaaaaaaaaaaa"

  // A vector's `renameDeviceKeys` table as the write map's key hook (corpus/README.md "Client steps"): each
  // `{product, type, key, to}` moves the row at `key` to `to`, or drops it where `to` is null, `{from}` and `{to}` in either
  // standing for the two ids. Without a table every row keeps its key.
  public static func deviceHooks(_ input: JSON) throws -> DeviceHooks {
    guard let table = try input["renameDeviceKeys"]?.asArray() else { return .none }
    let rules = try table.map { rule in
      (product: try rule.member("product").asString(), type: try rule.member("type").asString(), key: try rule.member("key").asString(),
       to: rule["to"] == .null ? nil : try rule.member("to").asString())
    }
    return DeviceHooks(renameKey: { product, key, type, from, to in
      let spelled = { (text: String) in text.replacing("{from}", with: from.description).replacing("{to}", with: to.description) }
      guard let rule = rules.first(where: { $0.product == product && $0.type == type && spelled($0.key) == key }) else { return key }
      return rule.to.map(spelled)
    })
  }

  // Runs a vector's steps on a device built from its input, answering `{returns, device, ended, telemetry?, events?}`. A
  // step that throws a commit or transition error answers `{throws: true}` and leaves everything as it was.
  public static func run<Device: ClientDevice>(_ input: JSON, registry: Registry,
                                               device makeDevice: (LoadedDevice, Registry, Limits, DeviceHooks) throws -> Device) throws -> JSON {
    let limits = Limits(
      pushMaxBytes: Int(try input["limits"]?["PUSH_MAX_BYTES"]?.asInteger() ?? Int64(Constants.pushMaxBytes)),
      effectMaxBytes: Int(try input["limits"]?["EFFECT_MAX_BYTES"]?.asInteger() ?? Int64(Constants.effectMaxBytes)))
    let loaded = try LoadedDevice(json: input.member("device"), registry: registry)
    var device = try makeDevice(loaded, registry, limits, try deviceHooks(input))
    var context = StepContext(
      registry: registry, identities: try QueuedIdentities(input), actor: try Stamp.Actor(input["actor"]?.asString() ?? ClientSteps.actor))
    var returns: [JSON] = []
    for step in try input.member("steps").asArray() {
      let before = (device: device, identities: context.identities.snapshot(), context: context)
      do {
        returns.append(try perform(step, on: &device, context: &context))
      } catch let error where error is CommitFailure || error is TransitionError || (error is JSONError && step["op"] == "pushResponse") {
        device = before.device
        context = before.context
        context.identities.restore(before.identities)
        returns.append(["throws": true])
      }
    }
    let events = device.events.filter(\.isContract)
    var expect: JSON.Object = [
      "returns": .array(returns), "device": try device.dump(), "ended": .array(events.filter(\.isEnded).map(\.json)),
    ]
    let telemetry = events.filter(\.isTelemetry)
    if !telemetry.isEmpty { expect["telemetry"] = .array(telemetry.map(\.json)) }
    let announced = events.filter { !$0.isEnded && !$0.isTelemetry }
    if !announced.isEmpty { expect["events"] = .array(announced.map(\.json)) }
    return .object(expect)
  }

  // One step `{op, deviceNow?, actor?, appVersion?, …}` on the device, answering its return value. A renewed actor
  // stays with the context; a step's own `actor` holds for that step only.
  public static func perform<Device: ClientDevice>(_ step: JSON, on device: inout Device, context: inout StepContext) throws -> JSON {
    let identities = context.identities
    let stepActor = try step["actor"].map { try Stamp.Actor($0.asString()) } ?? context.actor
    let deviceNow = try step["deviceNow"]?.asInteger() ?? 0
    var instance = Instance(actor: stepActor, deviceNow: deviceNow, appVersion: try step["appVersion"]?.asString() ?? "1")
    let timing = try timing(of: step, deviceNow: deviceNow)
    defer { if instance.actor != stepActor { context.actor = instance.actor } }
    switch try step.member("op").asString() {
    case "commit":
      let decided = step["changes"]?.isNull == true ? nil : try gesture(step)
      let outcome = try device.commit(decided, in: try ScopeRef(json: step.member("scope")), instance: instance, identities: identities)
      return outcome.map(json) ?? .null
    case "commitAct":
      let before = identities.snapshot()
      let segments = try step["segments"].flatMap { value in
        value.isNull ? nil : try value.asArray().map { item in ScopedGesture(scope: try ScopeRef(json: item.member("scope")), gesture: try gesture(item)) }
      }
      let undo = try step["opts"]?["undo"].map { (undo: JSON) throws -> ActUndo in try ActUndo(json: undo) }
      let outcome = try device.commitAct(segments, undo: undo, instance: instance, identities: identities)
      if outcome == nil { identities.restore(before) }
      if case .refused? = outcome { identities.restore(before) }
      return outcome.map(json) ?? .null
    case "release": return .bool(try device.release(step.member("localId").asString()))
    case "releaseAll":
      try device.releaseAll()
      return .null
    case "releaseDue":
      try device.releaseDue(at: deviceNow)
      return .null
    case "undo": return .bool(try device.undo(step.member("gestureId").asString()))
    case "requestInverse":
      let slots = try step["slots"].map { (slots: JSON) throws -> [ActUndo.Segment] in
        try ActUndo(json: ["version": 1, "segments": slots]).segments
      }
      return try device.requestInverse(step.member("actId").asString(), slots: slots, instance: instance, identities: identities).json
    case "readInverseResult": return try device.readInverseResult(step.member("requestId").asString()).json
    case "releaseReversibleAct": return .bool(try device.releaseReversibleAct(step.member("actId").asString()))
    case "dismiss": return .bool(try device.dismiss(step.member("id").asString()))
    case "notices":
      let read = try device.notices(of: step.member("product").asString())
      return ["notices": .array(read.notices.map(\.storedJSON)), "unread": JSON(Int64(read.unread))]
    case "push":
      guard !context.holdsRequests else {
        context.lastPush = nil
        return .null
      }

      context.lastPush = try device.push(limit: try step["limit"].map { Int(try $0.asInteger()) }, at: deviceNow)
      return context.lastPush?.json ?? .null
    case "pushResponse":
      guard let request = try context.lastPush ?? persistedPush(of: device.activeReplica()) else { throw VectorError("pushResponse without a push") }
      let limit = try receive(try answer(step, PushResponse.init(json:)), to: request, dieAfter: try step["dieAfter"]?.asInteger(),
                              on: &device, instance: &instance, timing: timing, context: context)
      return limit.map { ["limit": JSON($0)] } ?? .null
    case "hello":
      let hello = try answer(step, HelloResponse.init(json:))
      let stop = try device.hello(hello, timing: timing)
      if case .ok = hello {
        context.registryStop = stop
        if stop == nil { context.awaitsHello = false }
      }
      return stop.map(json) ?? .null
    case "engineStart":
      let backup: BackupCopy = try step["backupGuard"].map { $0.isNull ? .missing : .held(try $0.asString()) } ?? .notKept
      let start = try device.start(backup: backup, instance: &instance, identities: identities)
      context.awaitsHello = true
      return json(start)
    case "pull":
      guard !context.holdsRequests else {
        context.lastPull = nil
        return .null
      }

      let scopes: [ScopeRef]
      if let given = step["scopes"] { scopes = try given.asArray().map { try ScopeRef(json: $0) } }
      else {
        scopes = try device.reconcile(.own(Subscriptions(products: context.registry.products.map(\.name), opened: context.opened)))
        context.subscribed = scopes
      }
      let request = try device.pullRequest(scopes)
      context.lastPull = (request, try device.activeReplica().id)
      return request?.json ?? .null
    case "pullResponse":
      guard let (asked, pulledFor) = context.lastPull, let request = asked else { throw VectorError("pullResponse without a pull") }
      guard try device.activeReplica().id.utf8.elementsEqual(pulledFor.utf8) else { return .null }
      return try receive(try answer(step, PullResponse.init(json:)), to: request, chunkRows: try step["chunk"].map { Int(try $0.asInteger()) },
                         settles: try step["settle"].map { Int(try $0.asInteger()) }, dieAfter: try step["dieAfter"]?.asInteger(),
                         on: &device, instance: &instance, timing: timing, context: context)
    case "releaseJoined":
      return .bool(try device.releaseJoined(try ScopeRef(json: step.member("scope"))))
    case "frame":
      let frame = try LiveFrame(json: step.member("frame"))
      let subscribed = context.subscribed ?? frame.scope.map { [$0] } ?? []
      return .string(try device.apply(frame, subscribed: subscribed, instance: instance).rawValue)
    case "subscribe":
      let scope = try ScopeRef(json: step.member("scope"))
      let outcome = try device.subscribe(scope)
      if outcome == .subscribed {
        if !context.opened.contains(scope) { context.opened.append(scope) }
        if let subscribed = context.subscribed {
          let added = try ReplicaLifecycle(registry: context.registry).subscriptionSet(
            of: device.activeReplica(), .own(Subscriptions(products: [], opened: [scope])))
          context.subscribed = subscribed + added.filter { !subscribed.contains($0) }
        }
      }
      return outcome == .gone ? .string(outcome.rawValue) : .null
    case "unsubscribe":
      let scope = try ScopeRef(json: step.member("scope"))
      context.opened.removeAll { $0 == scope }
      context.subscribed = try device.reconcile(.own(Subscriptions(products: context.registry.products.map(\.name), opened: context.opened)))
      return .null
    case "subscriptions":
      return .array(try ReplicaLifecycle(registry: context.registry).subscriptionSet(
        of: device.activeReplica(), .own(Subscriptions(products: context.registry.products.map(\.name), opened: context.opened))).map(\.json))
    case "reconcile":
      if let scopes = step["scopes"] {
        let given = try scopes.asArray().map { try ScopeRef(json: $0) }
        _ = try device.reconcile(.given(given, opened: context.opened))
        context.subscribed = given
      } else {
        context.subscribed = try device.reconcile(.own(Subscriptions(products: context.registry.products.map(\.name), opened: context.opened)))
      }
      return .null
    case "signIn":
      let decisions = try JSON.map(step["decisions"]) { json -> LineageAnswer in
        guard let answer = LineageAnswer(rawValue: try json.asString()) else { throw VectorError("not a decision") }
        return answer
      }
      let account = try step.member("account").asString()
      let signIn = try device.signIn(
        account: account, holdsRecords: try JSON.map(step["holdsRecords"]) { try $0.asBool() },
        decisions: decisions, counted: try JSON.map(step["counted"]) { try $0.asArray().map { try $0.asString() } },
        identities: identities)
      if !signIn.complete { try device.beginSignIn(account: account) }
      return json(signIn)
    case "cancelSignIn":
      return ["credential": .string(try device.cancelSignIn(account: try step.member("account").asString()))]
    case "signOut":
      let choice = try step["choice"].map { json -> SignOutChoice in
        guard let choice = SignOutChoice(rawValue: try json.asString()) else { throw VectorError("not a choice") }
        return choice
      }
      let counted = try step["counted"].map { try $0.asArray().map { try $0.asString() } }
      return json(try device.signOut(choice: choice, counted: counted, identities: identities))
    case "discardUnsent":
      try device.discardUnsent(try step.member("replica").asString())
      return .null
    case "reidentify":
      try device.reidentify(instance: &instance, identities: identities)
      return .null
    case "epochChange":
      try device.changeEpoch(to: try step.member("epoch").asString(), instance: &instance, identities: identities)
      return .null
    case "anonCount":
      let counts = try device.anonCount(of: try step.member("product").asString(), in: try step.member("replica").asString())
      return JSON.object(from: counts) { JSON($0) } ?? [:]
    case "view":
      let scope = try ScopeRef(json: step.member("scope"))
      let replica = try device.activeReplica()
      let view = try ScopeView(replica, scope, try step.member("withHeld").asBool() ? .drawn : .stored, registry: context.registry)
      let stored = try ScopeView(replica, scope, .stored, registry: context.registry)
      let capped = context.registry.types.filter { $0.cap != nil && $0.scope == context.registry.scopeKind(of: scope) }
      return [
        "records": .array(view.all.map(\.json)),
        "capCount": .object(JSON.Object(uniqueKeysWithValues: capped.map { ($0.name, JSON(stored.visibleCount($0.name))) })),
      ]
    case let op:
      throw VectorError("unknown step \(op)")
    }
  }

  // The push a persisted queue's sent entries were numbered into before the steps began, which a first `pushResponse`
  // answers; nil when the replica holds none.
  static func persistedPush(of replica: LoadedReplica) -> PushRequest? {
    let sent = replica.outbox.filter { $0.state == .sent }.sorted { $0.n! < $1.n! }
    guard !sent.isEmpty, let account = replica.meta.account else { return nil }
    return PushRequest(replica: replica.meta.replica, account: account, ackThrough: replica.meta.ackThrough, intents: sent.map(\.intent))
  }

  // A push answer, one result a batch, the process dying once `dieAfter` results are recorded; answers a halved batch.
  static func receive<Device: ClientDevice>(_ answer: Answer<PushResponse>, to request: PushRequest, dieAfter: Int64?,
                                            on device: inout Device, instance: inout Instance, timing: Timing,
                                            context: StepContext) throws -> Int? {
    if case .failed(let failure) = answer, failure.status == 409,
       !answer.isUnauthenticated(for: request.account), !failure.isRecoveryConflict {
      throw JSONError.shape("a push conflict has no recovery envelope")
    }
    var left = dieAfter ?? .max
    var limit: Int?
    var steps = PushPlanner(registry: context.registry).steps(for: answer, to: request)
    while let step = steps.next(sizes: WriterSlices(.fixed(.init(resultsPerBatch: 1)))) {
      if case .halve(let half, _) = step { limit = half }
      if case .results(let batch) = step {
        let sent = Set(try device.activeReplica().outbox.filter { $0.state == .sent }.compactMap(\.n))
        let recording = Int64(batch.results.filter { sent.contains($0.n) }.count)
        if recording > 0 && left <= 0 { break }
        left -= recording
      }
      try device.apply(step, instance: &instance, timing: timing, identities: context.identities)
    }
    return limit
  }

  // A pull answer, each page in chunks then settling slices, dying after `dieAfter` of them (`partial`, `unsettled`).
  static func receive<Device: ClientDevice>(_ answer: Answer<PullResponse>, to request: PullRequest, chunkRows: Int?, settles: Int?,
                                            dieAfter: Int64?, on device: inout Device, instance: inout Instance, timing: Timing,
                                            context: StepContext) throws -> JSON {
    let account = try device.activeReplica().meta.account
    let subscribed = context.subscribed ?? request.scopes.map(\.scope)
    let settles = settles ?? .max
    var left = dieAfter ?? .max
    var outcomes: [JSON] = []
    let sizes = WriterSlices(.fixed(.init(chunkRows: chunkRows ?? .max)))
    var steps = PageApplier(registry: context.registry).steps(for: answer, to: request, account: account)
    while let step = steps.next(sizes: sizes, settles: settles) {
      if case .page(let page, _, let chunk) = step, left <= 0 {
        if !chunk.isFirst { outcomes.append(["scope": page.scope.json, "outcome": "partial"]) }
        break
      }
      let applied = try device.apply(step, subscribed: subscribed, instance: &instance, timing: timing, identities: context.identities)
      guard case .page(let page, _, let chunk) = step else { continue }
      guard let outcome = applied.outcome else {
        left -= 1
        continue
      }
      if [.applied, .reset, .gone, .notFound].contains(outcome) { left -= 1 }
      if !chunk.isLast { steps.skipRest(of: page.scope) }
      var unsettled = applied.unsettled
      while unsettled {
        guard left > 0 else { return .array(outcomes + [["scope": page.scope.json, "outcome": "unsettled"]]) }
        unsettled = try device.settle(page.scope, count: settles)
        left -= 1
      }
      outcomes.append(["scope": page.scope.json, "outcome": .string(outcome.rawValue)])
    }
    return .array(outcomes)
  }

  // MARK: The step language

  static func timing(of step: JSON, deviceNow: Int64) throws -> Timing {
    if let send = step["send"], let recv = step["recv"] { return Timing(send: try ClockReading(json: send), recv: try ClockReading(json: recv)) }
    return .steady(send: try step["tSend"]?.asInteger() ?? deviceNow, recv: try step["tRecv"]?.asInteger() ?? deviceNow)
  }

  static func answer<Body>(_ step: JSON, _ decode: (JSON) throws -> Body) throws -> Answer<Body> {
    let response = try step.member("response")
    let status = Int(try response.member("status").asInteger())
    guard status == 200 else { return .failed(try HTTPFailure(status: status, body: response["body"])) }
    return .ok(try decode(response.member("body")))
  }

  public static func gesture(_ step: JSON) throws -> Gesture {
    let opts = step["opts"] ?? [:]
    return Gesture(
      changes: try step["changes"]?.asArray().map { try change($0) } ?? [],
      atomic: try opts["atomic"]?.asBool() ?? false,
      hold: try opts["hold"]?.asBool() ?? false,
      guards: try opts["guard"]?.asArray().map { register in
        RegisterRef(type: try register.member("t").asString(), id: try RecordID(json: register.member("id")), field: try register.member("field").asString())
      } ?? [],
      retire: try opts["retire"]?.asArray().map { RecordRef(type: try $0.member("t").asString(), id: try RecordID(json: $0.member("id"))) } ?? [],
      supersede: try opts["supersede"]?.asArray().map { try $0.asString() } ?? [],
      command: try opts["cmd"].map { try Command(json: $0) },
      predict: try opts["predict"]?.asArray().map { try change($0, prediction: true) } ?? [],
      scopedPredict: try opts["scopedPredict"]?.asArray().map { group in
        try group.asObject().expectKeys(required: ["scope", "changes"])
        return ScopedPrediction(scope: try ScopeRef(json: group.member("scope")),
                                changes: try group.member("changes").asArray().map { try change($0, prediction: true) })
      } ?? [],
      local: try (opts["local"]?.asObject().members ?? []).map { DeviceWrite(key: $0.key, value: $0.value.isNull ? nil : $0.value) },
      gestureId: try opts["gestureId"]?.asString())
  }

  static func change(_ json: JSON, prediction: Bool = false) throws -> Change {
    let type = try json.member("t").asString()
    let id = try json["id"].map { try RecordID(json: $0) }
    let values = try JSON.map(json["f"]) { $0 }
    let serials = try JSON.map(prediction && json["v"]?.isNull != true ? json["v"] : nil) { $0 }
    let texts = try JSON.map(json["x"]) { edit -> TextEdit in
      if case .string(let text) = edit { return TextEdit(text: text) }
      return TextEdit(text: try edit.member("text").asString(), editedFrom: try edit["from"]?.asString())
    }
    let anchor = try json["anchor"].map { anchor in
      OrderAnchor(field: try anchor.member("field").asString(), below: try anchor.member("below").nullable { try RecordID(json: $0) })
    }
    let required = { () throws -> RecordID in
      guard let id else { throw VectorError("a \(type) change names its id") }
      return id
    }
    switch try json.member("op").asString() {
    case "create":
      let newID: NewID = if let id { .given(id) } else if let label = try json["label"]?.asString() { .derived(label: label) } else { .minted }
      return Change(type: type, operation: .create(newID), values: values, texts: texts, serials: serials, anchor: anchor)
    case "update": return Change(type: type, operation: .update(try required()), values: values, texts: texts, serials: serials)
    case "delete": return Change(type: type, operation: .delete(try required()), values: values, texts: texts, serials: serials)
    case "revive": return Change(type: type, operation: .revive(try required()), values: values)
    case "put": return Change(type: type, operation: .put(try required(), present: try json["present"]?.asBool() ?? (prediction ? nil : true)), values: values, texts: texts, serials: serials)
    case "write": return Change(type: type, operation: .write(try required()), values: values, texts: texts, serials: serials)
    case "move": return Change(type: type, operation: .move(try required()), anchor: anchor)
    case let op: throw VectorError("unknown change \(op)")
    }
  }

  // MARK: Answers in the corpus's form

  public static func json(_ outcome: ActCommitOutcome) -> JSON {
    switch outcome {
    case .refused(let segment, let code, let detail):
      var result: JSON.Object = ["refused": code.json, "segment": JSON(segment)]
      if let detail { result["detail"] = detail }
      return .object(result)
    case .committed(let receipt):
      return ["gestureId": .string(receipt.gestureId), "segments": .array(receipt.segments.map { item in
        ["scope": item.scope.json, "stamp": item.stamp?.json ?? .null, "localIds": .array(item.localIds.map(JSON.string)),
         "ids": .array(item.ids.map { $0?.json ?? .null })]
      }), "retired": .array(receipt.retired.map(JSON.string)), "superseded": .array(receipt.superseded.map(JSON.string)),
        "releaseAt": receipt.releaseAt.map(JSON.init) ?? .null]
    }
  }

  public static func json(_ outcome: CommitOutcome) -> JSON {
    switch outcome {
    case .committed(let receipt):
      var answer: JSON.Object = ["localIds": .array(receipt.localIds.map { .string($0) }), "retired": .array(receipt.retired.map { .string($0) }), "stamp": receipt.stamp.json]
      if !receipt.superseded.isEmpty { answer["superseded"] = .array(receipt.superseded.map(JSON.string)) }
      return .object(answer)
    case .refused(let code, let detail, _):
      var object: JSON.Object = ["refused": code.json]
      object["detail"] = detail
      return .object(object)
    }
  }

  static func json(_ stop: HelloStop) -> JSON {
    switch stop {
    case .registryMissing(let expected): ["stopped": .string(stop.reason), "expected": .string(expected)]
    case .registryMismatch(let expected, let served):
      ["stopped": .string(stop.reason), "expected": .string(expected), "served": .string(served)]
    }
  }

  static func json(_ start: EngineStart) -> JSON {
    var object: JSON.Object = ["actor": .string(start.actor.text), "reidentified": .bool(start.reidentified)]
    object["pendingSignIn"] = start.pendingSignIn.map { ["account": .string($0)] }
    return .object(object)
  }

  public static func json(_ signIn: SignIn) -> JSON {
    [
      "complete": .bool(signIn.complete),
      "due": .array(signIn.due.map { decision in
        [
          "kind": "signed-out", "product": .string(decision.product), "count": JSON.object(from: decision.counts) { JSON($0) } ?? [:],
          "counted": .array(decision.counted.map { .string($0) }),
        ]
      }),
    ]
  }

  public static func json(_ signOut: SignOut) -> JSON {
    var result: JSON.Object = [
      "complete": .bool(signOut.complete), "unsent": JSON(signOut.unsent), "ready": JSON(signOut.ready), "sent": JSON(signOut.sent),
      "counted": .array(signOut.counted.map { .string($0) }),
    ]
    if signOut.pending > 0 { result["pending"] = JSON(signOut.pending) }
    if signOut.refused > 0 { result["refused"] = JSON(signOut.refused) }
    return .object(result)
  }
}

// MARK: - Identity queues

// The vector's queues, each consumed in order: replica ids, actors, fork guards and CSPRNG draws; gesture ids count
// g1, g2, … within the vector.
public final class QueuedIdentities: IdentitySource, Sendable {
  public struct Snapshot: Sendable {
    let queues: Queues
    let gestures: Int
  }

  // The g1, g2, … count, which a transcript's devices share.
  public final class GestureCount: Sendable {
    let value = Mutex(0)

    public init() {}
  }

  struct Queues: Sendable {
    var ids: [String]
    var actors: [String]
    var forkGuards: [String]
    var draws: [Int]
    var lastActor: String?
  }

  let queues: Mutex<Queues>
  let gestures: GestureCount

  // `input`'s queues `ids`, `actors`, `forkGuards` and `draws`, each optional.
  public init(_ input: JSON, gestures: GestureCount = GestureCount()) throws {
    queues = Mutex(Queues(
      ids: try input["ids"]?.asArray().map { try $0.asString() } ?? [],
      actors: try input["actors"]?.asArray().map { try $0.asString() } ?? [],
      forkGuards: try input["forkGuards"]?.asArray().map { try $0.asString() } ?? [],
      draws: try input["draws"]?.asArray().map { Int(try $0.asInteger()) } ?? []))
    self.gestures = gestures
  }

  public func snapshot() -> Snapshot {
    Snapshot(queues: queues.withLock { $0 }, gestures: gestures.value.withLock { $0 })
  }

  public func restore(_ snapshot: Snapshot) {
    queues.withLock { $0 = snapshot.queues }
    gestures.value.withLock { $0 = snapshot.gestures }
  }

  // The actor handed out last is handed out again next: a store loaded under a running instance keeps its actor.
  public func reissueLastActor() {
    queues.withLock { queues in
      if let last = queues.lastActor { queues.actors.insert(last, at: 0) }
    }
  }

  public func draw(below bound: Int) throws -> Int {
    let index = try take(\.draws, "draws")
    guard index < bound else { throw VectorError("draw \(index) is not below \(bound)") }
    return index
  }

  public func gestureID() throws -> String {
    gestures.value.withLock { value in
      value += 1
      return "g\(value)"
    }
  }

  public func replicaID() throws -> String { try take(\.ids, "ids") }
  public func forkGuard() throws -> String { try take(\.forkGuards, "forkGuards") }

  public func actor() throws -> Stamp.Actor {
    let actor = try take(\.actors, "actors")
    queues.withLock { $0.lastActor = actor }
    return try Stamp.Actor(actor)
  }

  func take<Value: Sendable>(_ queue: WritableKeyPath<Queues, [Value]>, _ name: String) throws -> Value {
    try queues.withLock { queues in
      guard !queues[keyPath: queue].isEmpty else { throw VectorError("the vector uses more \(name) than it lists") }
      return queues[keyPath: queue].removeFirst()
    }
  }
}

// MARK: - A store holding a device

extension ReplicaBatch {
  // The writes that put `device` whole into an empty store, replicas in their order, as the corpus writes a device down.
  public init(building device: LoadedDevice) {
    let writes = device.replicas.flatMap { replica -> [StoreWrite] in
      var writes: [ReplicaWrite] = replica.outbox.map { .putEntry($0) }
      for (scope, rows) in replica.confirmed { writes += rows.all.map { .putRow(scope, $0) } }
      for (scope, record) in replica.cursors { writes.append(.putCursor(scope, record)) }
      for (scope, staging) in replica.staging {
        writes += [.beginStaging(scope)] + staging.rows.all.map { .putStagedRow(scope, $0) } + [.stagingDigest(scope, staging.digest)]
      }
      for (scope, ids) in replica.spent { writes += ids.values.map { .putSpent(scope, $0) } }
      for (scope, kind) in replica.known { writes.append(.putKnown(scope, kind)) }
      writes += (replica.storedNotices ?? []).map { stored in
        switch stored {
        case .read(let notice): .putNotice(notice)
        case .unread(let notice): .restoreUnreadNotice(notice)
        }
      }
      writes += replica.journal.acts.map { .putAct($0) } + replica.journal.inverses.map { .putInverse($0) }
        + replica.journal.cancellations.map { .putCancellation($0) }
      for (product, rows) in replica.deviceRows.all { writes += rows.members.map { .putDeviceRow(product: product, key: $0.key, $0.value) } }
      return [.createReplica(replica.meta)] + writes.map { .replica(replica.id, $0) }
    }
    self.init(writes: writes + [.device(device.meta, active: device.active)])
  }
}

extension Store {
  // An in-memory store holding `device` whole: a device restored from a backup, or one another was cloned into.
  public static func inMemory(holding device: LoadedDevice, registry: Registry, limits: Limits = Limits(),
                              crashPoints: CrashPoints = .none, deviceHooks: DeviceHooks = .none, restampWrite: RestampWrite? = nil) throws -> Store {
    let store = try Store.inMemory(registry: registry, limits: limits, crashPoints: crashPoints, deviceHooks: deviceHooks, restampWrite: restampWrite)
    _ = try store.write(.firstLaunch) { _ in Planned((), ReplicaBatch(building: device)) }
    return store
  }
}

public struct VectorError: Error, CustomStringConvertible {
  public let description: String

  public init(_ description: String) {
    self.description = description
  }
}
