import Foundation
import SwiftUI
import SyncCore
import WindmillPlatform

// Simulator fixtures for the shell go through the launch policy, the journal actions and the real sign-in door.
enum OnboardingFixture {
  // A board named `onboarding-…` decides the introduction as a launch without a board does, on the launch that seeds it and
  // on each one that restores it.
  static func decides(_ board: String?) -> Bool { board?.hasPrefix("onboarding-") == true }
  static func prepare(_ board: String, model: AppModel) -> Bool {
    #if DEBUG && targetEnvironment(simulator)
    guard decides(board) else { return false }
    // `onboarding-holding` already holds a journal page; every other onboarding board is a phone holding nothing.
    if board == "onboarding-holding" { model.openJournal(); model.journal.type("A page on this phone."); model.journal.done() }
    else { model.welcome = true }
    return true
    #else
    return false
    #endif
  }
  static var appearance: ColorScheme? {
    #if DEBUG && targetEnvironment(simulator)
    let arguments = ProcessInfo.processInfo.arguments
    if let index = arguments.firstIndex(of: "-onboarding-appearance"), arguments.count > index + 1 {
      return arguments[index + 1] == "dark" ? .dark : arguments[index + 1] == "light" ? .light : nil
    }
    #endif
    return nil
  }
}

enum ShellFixture {
  static func prepare(_ board: String, model: AppModel) async -> Bool {
    #if DEBUG && targetEnvironment(simulator)
    guard ["keep-gym", "auth-paused", "update-required", "update-sign-in"].contains(board), let runtime = model.runtime, let server = runtime.auth.fake else { return false }
    if board == "keep-gym" { model.openRoom(.gym); model.keep(); return true }
    if board == "auth-paused" { await endSession(model, runtime: runtime, server: server); return true }
    if board == "update-required" { try? await model.signIn(server.identity(email: "update@example.com")) }
    model.openJournal(); model.journal.type("A page on this phone."); model.journal.done()
    server.state.withLock { $0.upgradeRequired = true }
    if board == "update-required" { await runtime.replicas.start() } else { model.keep() }
    return true
    #else
    return false
    #endif
  }

  #if DEBUG && targetEnvironment(simulator)
  // Sam's journal, backed up, whose session then ended: the page written since waits on this phone.
  static func endSession(_ model: AppModel, runtime: AppRuntime, server: JournalModelTransport) async {
    let identity = server.identity(email: "sam@example.com")
    model.openJournal()
    try? await model.signIn(identity)
    model.journal.type("A page in Sam's account."); model.journal.done()
    await runtime.replicas.start(); try? await AppScenario.backedUp(model)

    try? await runtime.auth.logout(token: identity.token)
    model.journal.type("A page in Sam's account, and a line since."); model.journal.done()
    await runtime.replicas.start()
  }
  #endif
}

// A board or scenario launch starts with every feature answered on, as given on this phone signed out, but the features `-ai-services-unasked` names.
enum AiServicesFixture {
  static func prepare(_ settings: AppSettings, preferences: UserDefaults) {
    guard settings.automated, !settings.restoreBoard else { return }

    let answeredOn = AiFeature.allCases.filter { !settings.aiServicesUnasked.contains($0) }
    let answers = AiServiceAnswers { feature in
      answeredOn.contains(feature) ? .answered(.on, at: BoardClock().nowMs()) : .unasked
    }
    let copy = AiDeviceCopy(answers: answers, givenSignedOut: answeredOn, pending: nil)
    preferences.set(copy.json.jcsText, forKey: AiServicesModel.key)
  }
}
