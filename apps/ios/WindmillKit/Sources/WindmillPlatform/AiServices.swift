import SyncCore

// Whether Coach, Talk and Echoes may use an AI service (docs/design/ios/ai-consent.md, "The answers"): each feature's
// answer, the phone's copy of the three with the answers that wait for the account, and the rules every client applies to
// them, which packages/api-contract/ai-services pins. Pure: no storage, no network, no clock.

// The features a person turns on before one of them uses an AI service, in the order every list of them keeps.
nonisolated public enum AiFeature: String, CaseIterable, Sendable {
  case coach, talk, echoes
}

// Where a person sets a feature: Turn on, Leave off, or a switch in Settings.
nonisolated public enum AiSwitch: String, Sendable {
  case on, off
}

// One feature's answer: unasked until a person answers, then on or off from `at`, in epoch milliseconds.
nonisolated public enum AiAnswer: Equatable, Sendable {
  case unasked
  case answered(AiSwitch, at: Int64)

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
    case (.unasked, _): false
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

// The choices an ask's sheet offers: Turn on, its refusal, and a swipe down. Each is its `ai_consent_answered` label.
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

// The ask a use raises: the one feature it names, and whether it can be put off (`ask`) or waits for an answer
// (`blocking`). Its answer touches that feature only.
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

  // The answer a choice gives the feature: on for Turn on, off for Leave off, and none for Not now or the ask dismissed.
  public func answer(for choice: AiAskChoice) throws(AiChoiceNotOffered) -> AiSwitch? {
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

  // The answers each feature's own rule gives.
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

  // The ask a use raises, none where the use goes ahead: Coach's send and Talk's press ask while their feature is not on,
  // unasked and off alike; the journal's open asks, blocking, while Echoes is unasked, so Echoes left off never asks again.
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

  // These answers against the account's `held`, feature by feature: where the account is unasked this answer stands;
  // an answer `waiting` for the account stands where it is newer; otherwise the account's stands, a tie included.
  func resolved(against held: AiServiceAnswers, waiting: [AiFeature]) -> AiServiceAnswers {
    AiServiceAnswers { feature in
      let here = answer(feature)
      let there = held.answer(feature)
      if there.isUnasked { return here }
      if waiting.contains(feature) && here.isNewer(than: there) { return here }
      return there
    }
  }
}

// A `PUT /v1/me/ai-services/{feature}`: the answer it sends for its feature.
nonisolated public struct AiWrite: Equatable, Sendable {
  public let feature: AiFeature
  public let answer: AiSwitch
  public let answeredAt: Int64

  public init(feature: AiFeature, answer: AiSwitch, answeredAt: Int64) {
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

// The phone's copy of the answers, which outlives every sign-in and sign-out, and what of it waits for an account.
nonisolated public struct AiDeviceCopy: Equatable, Sendable {
  // The features whose answer here was given while `account` was signed in and has not landed on it, in feature order;
  // never none, since a copy waiting for nothing holds no `Pending`.
  nonisolated public struct Pending: Equatable, Sendable {
    public let account: String
    public let features: [AiFeature]

    // What waits for `account`, none where no feature does.
    public static func waiting(_ features: [AiFeature], for account: String) -> Pending? {
      let ordered = AiFeature.allCases.filter(features.contains)
      return ordered.isEmpty ? nil : Pending(account: account, features: ordered)
    }
  }

  // What an answer, a read of the account or a reply leaves: the copy to keep, and the writes to send, each waiting in
  // the copy until its reply lands.
  nonisolated public struct Change: Equatable, Sendable {
    public let copy: AiDeviceCopy
    public let writes: [AiWrite]
  }

  public static let empty = AiDeviceCopy(answers: .unasked, pending: nil)

  public let answers: AiServiceAnswers
  public let pending: Pending?

  public init(answers: AiServiceAnswers, pending: Pending?) {
    self.answers = answers
    self.pending = pending
  }

  // A person's answer, at `now` or a millisecond after the answer it replaces where the clock reads earlier, so the later
  // answer is always the newer. Signed in, it waits for that account and is the write to send, replacing what waits for
  // another account; signed out (`account` none), it is the phone's alone and takes its feature out of what waits.
  public func answering(_ feature: AiFeature, _ position: AiSwitch, at now: Int64, account: String?) -> Change {
    let answeredAt = answers.answer(feature).answeredAt.map { max(now, $0 + 1) } ?? now
    let write = AiWrite(feature: feature, answer: position, answeredAt: answeredAt)
    let answered = answers.with(feature, write.answered)
    let othersWaiting = pending?.features.filter { $0 != feature } ?? []

    guard let account else {
      let stillWaiting = pending.flatMap { Pending.waiting(othersWaiting, for: $0.account) }
      return Change(copy: AiDeviceCopy(answers: answered, pending: stillWaiting), writes: [])
    }

    let waitingForAccount = pending?.account == account ? othersWaiting : []
    let waiting = Pending.waiting(waitingForAccount + [feature], for: account)
    return Change(copy: AiDeviceCopy(answers: answered, pending: waiting), writes: [write])
  }

  // The account's answers `held`, read while `account` is signed in, at sign-in and at every read after: the copy follows
  // them where `resolved(against:waiting:)` says, and every feature it keeps from the phone that the account does not hold
  // is written, and waits until its reply lands. An answer waiting for another account merges as the phone's own.
  public func merging(_ held: AiServiceAnswers, of account: String) -> Change {
    let waitingHere = pending?.account == account ? pending?.features ?? [] : []
    let kept = answers.resolved(against: held, waiting: waitingHere)
    let writes = AiFeature.allCases
      .filter { kept.answer($0) != held.answer($0) }
      .compactMap { AiWrite(feature: $0, answered: kept.answer($0)) }

    let waiting = Pending.waiting(writes.map(\.feature), for: account)
    return Change(copy: AiDeviceCopy(answers: kept, pending: waiting), writes: writes)
  }

  // The account's answers a write's `reply` carries, after `written` was sent for `account`: the written feature waits no
  // more unless it was answered again since, and every feature then resolves as a read's merge does, with nothing
  // written. A reply for an account other than the one waiting changes nothing.
  public func adopting(_ reply: AiServiceAnswers, to written: AiWrite, of account: String) -> AiDeviceCopy {
    if let pending, pending.account != account { return self }

    let landed = answers.answer(written.feature) == written.answered
    let waiting = (pending?.features ?? []).filter { !(landed && $0 == written.feature) }
    return AiDeviceCopy(answers: answers.resolved(against: reply, waiting: waiting), pending: Pending.waiting(waiting, for: account))
  }
}

// MARK: - The contract's forms

// The JSON the account's door, the phone's store and the shared vectors write (packages/api-contract/ai-services/README.md,
// "Forms"): an answer `{answer, answeredAt}`, the answers `{coach, talk, echoes}`, the device copy `{answers, pending}` and
// a write `{feature, answer, answeredAt}`, whose body is `{answer, answeredAt}`.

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
  public init(json: JSON) throws(JSONError) {
    let object = try json.asObject()
    try object.expectKeys(required: AiFeature.allCases.map(\.rawValue))
    self.init(coach: try AiAnswer(json: object.member("coach")), talk: try AiAnswer(json: object.member("talk")),
              echoes: try AiAnswer(json: object.member("echoes")))
  }

  public var json: JSON {
    .object(JSON.Object(uniqueKeysWithValues: AiFeature.allCases.map { ($0.rawValue, answer($0).json) }))
  }
}

nonisolated extension AiDeviceCopy {
  public init(json: JSON) throws(JSONError) {
    let object = try json.asObject()
    try object.expectKeys(required: ["answers", "pending"])
    let answers = try AiServiceAnswers(json: object.member("answers"))
    let pending = try object.member("pending")
    guard !pending.isNull else {
      self.init(answers: answers, pending: nil)
      return
    }

    let waiting = try pending.asObject()
    try waiting.expectKeys(required: ["account", "features"])
    let features = try waiting.member("features").asDistinctStrings().map { name throws(JSONError) in
      guard let feature = AiFeature(rawValue: name) else { throw .shape("no AI feature is \(name)") }
      return feature
    }
    guard let held = Pending.waiting(features, for: try waiting.member("account").asString()) else {
      throw .shape("a pending answer names the features that wait")
    }
    self.init(answers: answers, pending: held)
  }

  public var json: JSON {
    let pending: JSON = self.pending.map { ["account": .string($0.account), "features": .array($0.features.map { .string($0.rawValue) })] } ?? .null
    return ["answers": answers.json, "pending": pending]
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
