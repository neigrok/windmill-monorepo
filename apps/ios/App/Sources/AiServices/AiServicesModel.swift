import Foundation
import Observation
import SyncCore
import SyncEngine
import WindmillPlatform

// Whether Coach, Talk and Echoes may use an AI service (docs/design/ios/ai-consent.md): the phone's copy of the three answers,
// kept in its preferences across every sign-in, sign-out and change of account, and, while an account is signed in, that
// account's on its door: read at sign-in and at every return to the foreground, merged as the contract says, and written at
// every answer. A write waits in the copy until its reply lands, across launches; the next read sends it again.
@Observable @MainActor
final class AiServicesModel {
  static let key = "aiServices"

  let door: any AiServicesDoor
  // Where the copy is kept; none for a model that keeps nothing, as the unit tests that compose no AI services make it.
  let preferences: UserDefaults?
  let clock: any WallClock
  let telemetry: any Telemetry

  private(set) var copy: AiDeviceCopy
  // Whether a read of the account's answers is in flight: the journal waits for it before it asks about Echoes, since the
  // account may have answered on another device.
  var reading: Bool { inFlight != nil }

  @ObservationIgnored private(set) var account: String?
  @ObservationIgnored private var inFlight: (account: String, task: Task<Void, Never>)?
  // The writes the last answer sent, for whoever must wait for their replies.
  @ObservationIgnored private(set) var delivery: Task<Void, Never>?

  init(door: any AiServicesDoor = UnreachableAiServicesDoor(), preferences: UserDefaults? = nil, clock: any WallClock = SystemClock(),
       telemetry: any Telemetry = NoopTelemetry()) {
    self.door = door
    self.preferences = preferences
    self.clock = clock
    self.telemetry = telemetry
    copy = .empty

    guard let kept = preferences?.string(forKey: Self.key) else { return }
    do {
      copy = try AiDeviceCopy(json: JSON(parsing: kept))
    } catch {
      telemetry.failure("ai_services_store", kind: "decode")
    }
  }

  var answers: AiServiceAnswers { copy.answers }

  // The ask a use raises now, none where the use may go on.
  func ask(at use: AiFeatureUse) -> AiAsk? {
    copy.answers.ask(at: use)
  }

  // MARK: - Answers

  func shown(_ ask: AiAsk) {
    telemetry.event("ai_consent_shown", properties: ["feature": ask.feature.rawValue])
  }

  // A choice in an ask's sheet: the answer it gives the feature, none for Not now and a swipe down, which record nothing.
  @discardableResult
  func answer(_ ask: AiAsk, with choice: AiAskChoice) -> AiSwitch? {
    telemetry.event("ai_consent_answered", properties: ["feature": ask.feature.rawValue, "answer": choice.rawValue])

    let position: AiSwitch?
    do {
      position = try ask.answer(for: choice)
    } catch {
      telemetry.failure("ai_consent_answer", kind: "unexpected", properties: ["feature": ask.feature.rawValue, "answer": choice.rawValue])
      return nil
    }

    guard let position else { return nil }
    record(ask.feature, position, from: "ask")
    return position
  }

  // A switch of Settings › AI services, turned.
  func turn(_ feature: AiFeature, on: Bool) {
    guard copy.answers.answer(feature).isOn != on else { return }
    record(feature, on ? .on : .off, from: "settings")
  }

  private func record(_ feature: AiFeature, _ position: AiSwitch, from place: String) {
    let change = copy.answering(feature, position, at: clock.nowMs(), account: account)
    keep(change.copy)
    telemetry.event("ai_consent_changed", properties: ["feature": feature.rawValue, "to": position.rawValue, "where": place])

    guard let account, !change.writes.isEmpty else { return }
    delivery = Task { await deliver(change.writes, for: account) }
  }

  // MARK: - The account's door

  // The account signed in now, none signed out. Signing out keeps the answers as they stand; a sign-in reads the account's.
  func accountChanged(to account: String?) {
    guard account != self.account else { return }
    self.account = account
    guard account != nil else { return }
    Task { await read() }
  }

  // A read of the account's answers, merged into the copy, and the answers the merge kept from the phone written. A read
  // that finds none, or that a change of account made stale, changes nothing; a read already in flight for the account is
  // the one this waits for.
  func read() async {
    guard let account else { return }
    if let inFlight, inFlight.account == account { return await inFlight.task.value }

    let task = Task { await merge(for: account) }
    inFlight = (account, task)
    await task.value
    if inFlight?.account == account { inFlight = nil }
  }

  private func merge(for account: String) async {
    let held: AiServiceAnswers
    do { held = try await door.read(for: account) } catch { return }
    guard self.account == account else { return }

    let change = copy.merging(held, of: account)
    keep(change.copy)
    await deliver(change.writes, for: account)
  }

  // Each write in turn, its reply adopted while its account is still the one signed in. A write that finds no answer stays
  // waiting in the copy, and the next read sends it again.
  private func deliver(_ writes: [AiWrite], for account: String) async {
    for write in writes {
      let reply: AiServiceAnswers
      do { reply = try await door.write(write, for: account) } catch { return }
      guard self.account == account else { return }

      keep(copy.adopting(reply, to: write, of: account))
    }
  }

  private func keep(_ copy: AiDeviceCopy) {
    self.copy = copy
    preferences?.set(copy.json.jcsText, forKey: Self.key)
  }
}

// A launch that draws a board or runs a scenario starts with every feature on, so a board drawn before the ask, and every
// flow that sends to Coach, Talk or Echoes, meets none; the features `-ai-services-unasked` names stay unasked for the ask's
// own flows. A launch again (`-restore-board`) keeps what the launch before it answered.
enum AiServicesFixture {
  static func prepare(_ settings: AppSettings, preferences: UserDefaults) {
    guard settings.automated, !settings.restoreBoard else { return }

    let answered = AiServiceAnswers { feature in
      settings.aiServicesUnasked.contains(feature) ? .unasked : .answered(.on, at: BoardClock().nowMs())
    }
    preferences.set(AiDeviceCopy(answers: answered, pending: nil).json.jcsText, forKey: AiServicesModel.key)
  }
}
