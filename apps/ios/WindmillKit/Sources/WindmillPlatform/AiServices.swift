import SyncCore

// Whether Coach, Talk and Echoes may use an AI service, as packages/api-contract/ai-services pins it: pure, no I/O, no clock.

// The features a person turns on before one of them uses an AI service, in the order every list of them keeps.
nonisolated public enum AiFeature: String, CaseIterable, Sendable {
  case coach, talk, echoes
}

// Where a person puts a feature: on or off.
nonisolated public enum AiPosition: String, Sendable {
  case on, off
}

// One feature's answer: unasked until a person answers, then on or off from `at`, in epoch milliseconds.
nonisolated public enum AiAnswer: Equatable, Sendable {
  case unasked
  case answered(AiPosition, at: Int64)

  public var isOn: Bool {
    switch self {
    case .answered(.on, _): true
    case .answered(.off, _), .unasked: false
    }
  }

  public var isUnasked: Bool {
    switch self {
    case .unasked: true
    case .answered: false
    }
  }

  public var answeredAt: Int64? {
    switch self {
    case .unasked: nil
    case .answered(_, let at): at
    }
  }

  // Last writer wins: an answer is newer than one given before it, and than none at all.
  public func isNewer(than other: AiAnswer) -> Bool {
    switch (self, other) {
    case (.unasked, .unasked), (.unasked, .answered): false
    case (.answered, .unasked): true
    case (.answered(_, let here), .answered(_, let there)): here > there
    }
  }
}

// What asks a feature's question: a Coach send (a photo send among them), a press of Talk, and the journal opening.
nonisolated public enum AiFeatureUse: String, CaseIterable, Sendable {
  case sendToCoach = "send-to-coach"
  case pressTalk = "press-talk"
  case openJournal = "open-journal"
}

// The choices an ask's sheet offers: Turn on, its refusal, and a swipe down; each is its `ai_consent_answered` label.
nonisolated public enum AiAskChoice: String, CaseIterable, Sendable {
  case turnOn = "turn_on"
  case notNow = "not_now"
  case dismissed
  case leaveOff = "leave_off"
}

// A choice the ask on screen does not offer: a defect of whoever made it.
nonisolated public struct AiChoiceNotOffered: Error, Equatable, Sendable {
  public let ask: AiAsk
  public let choice: AiAskChoice
}

// The ask a use raises: its one feature, and whether it can be put off (`ask`) or waits for an answer (`blocking`).
nonisolated public struct AiAsk: Equatable, Hashable, Sendable, Identifiable {
  nonisolated public enum Kind: String, Sendable {
    case ask, blocking

    // The refusal the sheet offers last, nearest the thumb: Not now, which records nothing, or Leave off.
    public var refusal: AiAskChoice {
      switch self {
      case .ask: .notNow
      case .blocking: .leaveOff
      }
    }
  }

  public let feature: AiFeature
  public let kind: Kind

  public init(feature: AiFeature, kind: Kind) {
    self.feature = feature
    self.kind = kind
  }

  public var id: AiFeature { feature }

  // The position a choice puts the feature in: on for Turn on, off for Leave off, none for Not now or a dismissal.
  public func answer(for choice: AiAskChoice) throws(AiChoiceNotOffered) -> AiPosition? {
    switch (kind, choice) {
    case (.ask, .turnOn), (.blocking, .turnOn): return .on
    case (.blocking, .leaveOff): return .off
    case (.ask, .notNow), (.ask, .dismissed): return nil
    case (.ask, .leaveOff), (.blocking, .notNow), (.blocking, .dismissed): throw AiChoiceNotOffered(ask: self, choice: choice)
    }
  }
}

// One switch of Settings › AI services: its feature, and whether it stands on.
nonisolated public struct AiServiceSwitch: Equatable, Sendable, Identifiable {
  public let feature: AiFeature
  public let on: Bool

  public var id: AiFeature { feature }
}

// The three answers together, as the account's door and the phone's copy hold them.
nonisolated public struct AiServiceAnswers: Equatable, Sendable {
  public static let unasked = AiServiceAnswers(coach: .unasked, talk: .unasked, echoes: .unasked)

  public let coach: AiAnswer
  public let talk: AiAnswer
  public let echoes: AiAnswer

  public init(coach: AiAnswer, talk: AiAnswer, echoes: AiAnswer) {
    self.coach = coach
    self.talk = talk
    self.echoes = echoes
  }

  public init(_ answer: (AiFeature) -> AiAnswer) {
    self.init(coach: answer(.coach), talk: answer(.talk), echoes: answer(.echoes))
  }

  public func answer(_ feature: AiFeature) -> AiAnswer {
    switch feature {
    case .coach: coach
    case .talk: talk
    case .echoes: echoes
    }
  }

  public func with(_ feature: AiFeature, _ answer: AiAnswer) -> AiServiceAnswers {
    AiServiceAnswers { $0 == feature ? answer : self.answer($0) }
  }

  // Coach's send and Talk's press ask while their feature is not on; the journal asks, blocking, while Echoes is unasked.
  public func ask(at use: AiFeatureUse) -> AiAsk? {
    switch use {
    case .sendToCoach: coach.isOn ? nil : AiAsk(feature: .coach, kind: .ask)
    case .pressTalk: talk.isOn ? nil : AiAsk(feature: .talk, kind: .ask)
    case .openJournal: echoes.isUnasked ? AiAsk(feature: .echoes, kind: .blocking) : nil
    }
  }

  // What Settings draws: a switch per feature, in feature order, on only where the feature is on.
  public var switches: [AiServiceSwitch] {
    AiFeature.allCases.map { AiServiceSwitch(feature: $0, on: answer($0).isOn) }
  }
}

// Whoever holds the answers as they stand: a Coach turn reads Coach's before each new round to the AI service.
@MainActor public protocol AiServiceAnswersSource: AnyObject {
  var answers: AiServiceAnswers { get }
}

// A `PUT /v1/me/ai-services/{feature}`: the answer it sends for its feature.
nonisolated public struct AiWrite: Equatable, Sendable {
  public let feature: AiFeature
  public let answer: AiPosition
  public let answeredAt: Int64

  public init(feature: AiFeature, answer: AiPosition, answeredAt: Int64) {
    self.feature = feature
    self.answer = answer
    self.answeredAt = answeredAt
  }

  // The write that sends `answered`; none for an unasked feature, which is never sent.
  public init?(feature: AiFeature, answered: AiAnswer) {
    switch answered {
    case .unasked: return nil
    case .answered(let answer, let at): self.init(feature: feature, answer: answer, answeredAt: at)
    }
  }

  public var answered: AiAnswer { .answered(answer, at: answeredAt) }
}

// The phone's copy of the answers, which outlives every sign-in and sign-out, with where each answer came from.
nonisolated public struct AiDeviceCopy: Equatable, Sendable {
  // The features answered under `account` that have not landed on it, in feature order; never none.
  nonisolated public struct Pending: Equatable, Sendable {
    public let account: String
    public let features: [AiFeature]

    public init?(features: [AiFeature], account: String) {
      let ordered = AiFeature.allCases.filter(features.contains)
      guard !ordered.isEmpty else { return nil }

      self.account = account
      self.features = ordered
    }
  }

  // What an answer or a read leaves: the copy to keep, the writes to send, and the answers let go unwritten (`dropped`).
  nonisolated public struct Change: Equatable, Sendable {
    public let copy: AiDeviceCopy
    public let writes: [AiWrite]
    public let dropped: [AiFeature]
  }

  public static let empty = AiDeviceCopy(answers: .unasked, givenSignedOut: [], pending: nil)

  public let answers: AiServiceAnswers
  // The features this phone's person answered signed out; every other answer was mirrored from an account or waits for one.
  public let givenSignedOut: [AiFeature]
  public let pending: Pending?

  public init(answers: AiServiceAnswers, givenSignedOut: [AiFeature], pending: Pending?) {
    self.answers = answers
    self.givenSignedOut = AiFeature.allCases.filter(givenSignedOut.contains)
    self.pending = pending
  }

  // The answers waiting for `account`, each as it stands now: what the phone still owes the account's door.
  public func writes(owedTo account: String) -> [AiWrite] {
    guard let pending, pending.account == account else { return [] }

    return pending.features.compactMap { AiWrite(feature: $0, answered: answers.answer($0)) }
  }

  // A person's answer, after the one it replaces: signed out the phone's own; signed in written, dropping another account's.
  public func answer(_ feature: AiFeature, _ position: AiPosition, at now: Int64, account: String?) -> Change {
    let answeredAt = answers.answer(feature).answeredAt.map { max(now, $0 + 1) } ?? now
    let write = AiWrite(feature: feature, answer: position, answeredAt: answeredAt)
    let answered = answers.with(feature, write.answered)
    let othersWaiting = pending?.features.filter { $0 != feature } ?? []

    guard let account else {
      let stillWaiting = pending.flatMap { Pending(features: othersWaiting, account: $0.account) }
      let copy = AiDeviceCopy(answers: answered, givenSignedOut: givenSignedOut + [feature], pending: stillWaiting)
      return Change(copy: copy, writes: [], dropped: [])
    }

    let othersGivenSignedOut = givenSignedOut.filter { $0 != feature }
    if let pending, pending.account != account {
      let copy = AiDeviceCopy(answers: answered, givenSignedOut: othersGivenSignedOut, pending: Pending(features: [feature], account: account))
      return Change(copy: copy, writes: [write], dropped: pending.features)
    }

    let waiting = Pending(features: othersWaiting + [feature], account: account)
    let copy = AiDeviceCopy(answers: answered, givenSignedOut: othersGivenSignedOut, pending: waiting)
    return Change(copy: copy, writes: [write], dropped: [])
  }

  // An account signing in, before its answers are read: only what was given signed out, and what waits for this account, stands; the rest is unasked.
  public func signIn(_ account: String) -> Change {
    let waitsForAccount = pending?.account == account
    let waitingHere = waitsForAccount ? pending?.features ?? [] : []
    let dropped = waitsForAccount ? [] : pending?.features ?? []

    let standing = AiServiceAnswers { feature in
      givenSignedOut.contains(feature) || waitingHere.contains(feature) ? answers.answer(feature) : .unasked
    }
    let copy = AiDeviceCopy(answers: standing, givenSignedOut: givenSignedOut, pending: Pending(features: waitingHere, account: account))
    return Change(copy: copy, writes: copy.writes(owedTo: account), dropped: dropped)
  }

  // The account's answers read: the phone follows them but for what `resolve` keeps, which is written and waits.
  public func merge(_ held: AiServiceAnswers, of account: String) -> Change {
    let waitsForAccount = pending?.account == account
    let waitingHere = waitsForAccount ? pending?.features ?? [] : []
    let dropped = waitsForAccount ? [] : pending?.features ?? []

    let kept = resolve(against: held, waiting: waitingHere)
    let writes = AiFeature.allCases
      .filter { kept.answers.answer($0) != held.answer($0) }
      .compactMap { AiWrite(feature: $0, answered: kept.answers.answer($0)) }

    let copy = AiDeviceCopy(answers: kept.answers, givenSignedOut: [], pending: Pending(features: writes.map(\.feature), account: account))
    return Change(copy: copy, writes: writes, dropped: dropped)
  }

  // A write's reply: the written feature waits no more unless answered since; the rest resolves as a merge, unwritten.
  public func adopt(_ reply: AiServiceAnswers, to written: AiWrite, of account: String) -> AiDeviceCopy {
    if let pending, pending.account != account { return self }

    let landed = answers.answer(written.feature) == written.answered
    let waiting = (pending?.features ?? []).filter { !(landed && $0 == written.feature) }
    let kept = resolve(against: reply, waiting: waiting)
    return AiDeviceCopy(answers: kept.answers, givenSignedOut: kept.givenSignedOut, pending: Pending(features: waiting, account: account))
  }

  // Per feature: a waiting answer stands where newer, one given signed out where `held` is unasked, else `held`'s.
  func resolve(against held: AiServiceAnswers, waiting: [AiFeature]) -> AiDeviceCopy {
    let keptHere = AiFeature.allCases.filter { feature in
      let here = answers.answer(feature)
      let there = held.answer(feature)
      if waiting.contains(feature) && here.isNewer(than: there) { return true }
      return there.isUnasked && givenSignedOut.contains(feature)
    }

    let followed = AiServiceAnswers { keptHere.contains($0) ? answers.answer($0) : held.answer($0) }
    let stillGivenSignedOut = givenSignedOut.filter { keptHere.contains($0) && !waiting.contains($0) }
    return AiDeviceCopy(answers: followed, givenSignedOut: stillGivenSignedOut, pending: nil)
  }
}

// MARK: - The contract's forms

nonisolated extension AiFeature {
  public init(json: JSON) throws(JSONError) {
    let name = try json.asString()
    guard let feature = AiFeature(rawValue: name) else { throw .shape("no AI feature is \(name)") }
    self = feature
  }
}

nonisolated extension AiAnswer {
  public init(json: JSON) throws(JSONError) {
    let object = try json.asObject()
    try object.expectKeys(required: ["answer", "answeredAt"])
    let answer = try object.member("answer").asString()
    let answeredAt = try object.member("answeredAt")

    switch (answer, answeredAt) {
    case ("unasked", .null): self = .unasked
    case ("on", _): self = .answered(.on, at: try answeredAt.asInteger(atLeast: 0))
    case ("off", _): self = .answered(.off, at: try answeredAt.asInteger(atLeast: 0))
    default: throw .shape("an answer is unasked with no time, or on or off at one: \(json.jcsText)")
    }
  }

  public var json: JSON {
    switch self {
    case .unasked: ["answer": "unasked", "answeredAt": .null]
    case .answered(let position, let at): ["answer": .string(position.rawValue), "answeredAt": JSON(at)]
    }
  }
}

nonisolated extension AiServiceAnswers {
  // A feature this build does not know is passed over, so a newer account's answers still read.
  public init(json: JSON) throws(JSONError) {
    let object = try json.asObject()
    try object.expectKeys(required: AiFeature.allCases.map(\.rawValue), unknown: .ignored)
    self.init(coach: try AiAnswer(json: object.member("coach")), talk: try AiAnswer(json: object.member("talk")),
              echoes: try AiAnswer(json: object.member("echoes")))
  }

  public var json: JSON {
    .object(JSON.Object(uniqueKeysWithValues: AiFeature.allCases.map { ($0.rawValue, answer($0).json) }))
  }
}

nonisolated extension AiDeviceCopy {
  // A copy kept before answers recorded where they came from holds none given signed out: each reads as mirrored.
  public init(json: JSON) throws(JSONError) {
    let object = try json.asObject()
    try object.expectKeys(required: ["answers", "pending"], optional: ["givenSignedOut"], unknown: .ignored)
    let answers = try AiServiceAnswers(json: object.member("answers"))
    let givenSignedOut = try (object["givenSignedOut"] ?? .array([])).asArray().map { item throws(JSONError) in try AiFeature(json: item) }
    guard givenSignedOut.allSatisfy({ !answers.answer($0).isUnasked }) else { throw .shape("an answer given signed out is answered") }

    let pending = try object.member("pending")
    guard !pending.isNull else {
      self.init(answers: answers, givenSignedOut: givenSignedOut, pending: nil)
      return
    }

    let waiting = try pending.asObject()
    try waiting.expectKeys(required: ["account", "features"])
    let features = try waiting.member("features").asArray().map { item throws(JSONError) in try AiFeature(json: item) }
    guard let held = Pending(features: features, account: try waiting.member("account").asString()) else {
      throw .shape("a pending answer names the features that wait")
    }
    guard !held.features.contains(where: givenSignedOut.contains) else { throw .shape("a waiting answer was not given signed out") }

    self.init(answers: answers, givenSignedOut: givenSignedOut, pending: held)
  }

  public var json: JSON {
    let pending: JSON = self.pending.map { ["account": .string($0.account), "features": .array($0.features.map { .string($0.rawValue) })] } ?? .null
    let givenSignedOut: JSON = .array(self.givenSignedOut.map { .string($0.rawValue) })
    return ["answers": answers.json, "givenSignedOut": givenSignedOut, "pending": pending]
  }
}

nonisolated extension AiWrite {
  public var json: JSON {
    ["feature": .string(feature.rawValue), "answer": .string(answer.rawValue), "answeredAt": JSON(answeredAt)]
  }

  // The body of its `PUT`.
  public var body: JSON {
    ["answer": .string(answer.rawValue), "answeredAt": JSON(answeredAt)]
  }
}
