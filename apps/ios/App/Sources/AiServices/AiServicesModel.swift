import Foundation
import Observation
import SyncCore
import SyncEngine
import SyncObservation
import WindmillPlatform

// Where an answer was given, as `ai_consent_changed` names it.
enum AiChangePlace: String {
  case ask, settings
}

// Whether Coach, Talk and Echoes may use an AI service (ai-consent.md): the phone's copy, kept across every account change, merged with the account's door.
@Observable @MainActor
final class AiServicesModel: AiServiceAnswersSource {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  static let key = "aiServices"

  let door: any AiServicesDoor
  let preferences: UserDefaults
  let clock: any WallClock
  let telemetry: any Telemetry

  private(set) var copy: AiDeviceCopy {
    didSet { preferences.set(copy.json.jcsText, forKey: Self.key) }
  }
  // A read of the account's answers owed or on its way, while the door can be reached: the journal holds its ask about Echoes for it.
  private(set) var readInFlight = false

  @ObservationIgnored private(set) var account: String?
  // The run that makes the door's requests one at a time; none while nothing is owed to it.
  @ObservationIgnored private var run: Task<Void, Never>?
  // Writes the account refused in this launch: their answers wait in the copy, unsent again until they change.
  @ObservationIgnored private var refused: [AiWrite] = []

  // `account` is the one the phone launched signed in as: its answers kept here stand until its read lands, unlike a sign-in's.
  init(door: any AiServicesDoor, preferences: UserDefaults, account: String?, clock: any WallClock, telemetry: any Telemetry) {
    self.door = door
    self.preferences = preferences
    self.account = account
    self.clock = clock
    self.telemetry = telemetry
    copy = .empty

    if let kept = preferences.string(forKey: Self.key) {
      do {
        copy = try AiDeviceCopy(json: JSON(parsing: kept))
      } catch {
        telemetry.failure("ai_services_store", kind: "decode")
      }
    }

    followDoor()
    readInFlight = account != nil && door.reachable
    if account != nil { run = Task { await exchange() } }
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
  func answer(_ ask: AiAsk, with choice: AiAskChoice) -> AiPosition? {
    telemetry.event("ai_consent_answered", properties: ["feature": ask.feature.rawValue, "answer": choice.rawValue])

    let position: AiPosition?
    do {
      position = try ask.answer(for: choice)
    } catch {
      telemetry.failure("ai_consent_answer", kind: "unexpected", properties: ["feature": ask.feature.rawValue, "answer": choice.rawValue])
      return nil
    }

    guard let position else { return nil }
    change(ask.feature, to: position, from: .ask)
    return position
  }

  // An answer given in an ask or Settings: kept at once, another account's waiting answers told as dropped, and written signed in.
  func change(_ feature: AiFeature, to position: AiPosition, from place: AiChangePlace) {
    if case .answered(let current, _) = copy.answers.answer(feature), current == position { return }

    let change = copy.answer(feature, position, at: clock.nowMs(), account: account)
    copy = change.copy

    telemetry.event("ai_consent_changed", properties: ["feature": feature.rawValue, "to": position.rawValue, "where": place.rawValue])
    for dropped in change.dropped {
      telemetry.event("ai_consent_dropped", properties: ["feature": dropped.rawValue])
    }

    if account != nil, run == nil { run = Task { await exchange() } }
  }

  // MARK: - The account's door

  // The account signed in now, none signed out: a sign-out keeps the answers, a sign-in keeps only its own and those given signed out, then reads.
  func accountChanged(to account: String?) {
    guard account != self.account else { return }
    self.account = account
    refused = []

    if let account {
      let change = copy.signIn(account)
      copy = change.copy
      for dropped in change.dropped {
        telemetry.event("ai_consent_dropped", properties: ["feature": dropped.rawValue])
      }
    }

    readInFlight = account != nil && door.reachable
    if account != nil, run == nil { run = Task { await exchange() } }
  }

  // A read of the account's answers owed and waited for: the copy merges them, and what it kept from the phone is written.
  func read() async {
    guard account != nil, door.reachable else { return }

    readInFlight = true
    await settle()
  }

  // Each return of the door's reach, a connection or a session after a pause, followed by a read: a launch offline included.
  func followDoor() {
    withObservationTracking {
      _ = door.reachable
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }

        followDoor()
        if door.reachable { await read() }
      }
    }
  }

  // The run waited for, started where none is: it ends once the door is owed nothing, or cannot be reached.
  func settle() async {
    if run == nil { run = Task { await exchange() } }
    await run?.value
  }

  // The door's requests one at a time, the read owed first, then each waiting answer as it stands; private, so no second run reorders replies.
  private func exchange() async {
    defer { run = nil }

    while let account {
      if readInFlight {
        let held: AiServiceAnswers
        do {
          held = try await door.read(for: account)
        } catch {
          guard self.account == account else { continue }
          readInFlight = false
          return
        }
        guard self.account == account else { continue }

        let change = copy.merge(held, of: account)
        copy = change.copy
        readInFlight = false
        for dropped in change.dropped {
          telemetry.event("ai_consent_dropped", properties: ["feature": dropped.rawValue])
        }
        continue
      }

      guard let write = copy.writes(owedTo: account).first(where: { !refused.contains($0) }) else { return }
      do {
        let reply = try await door.write(write, for: account)
        guard self.account == account else { continue }

        copy = copy.adopt(reply, to: write, of: account)
      } catch AiServicesFailure.refused {
        refused.append(write)
      } catch {
        guard self.account == account else { continue }
        return
      }
    }
  }
}
