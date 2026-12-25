import Foundation
import Observation
import SwiftUI
import UIKit
import DomainKit
import GymDomain
import SyncObservation

nonisolated struct SessionPublicLink: Codable, Equatable, Sendable {
  let token: String
  var url: String? = nil
  let expiresAt: Int64

  func link(base: String) -> String {
    if let url, !url.isEmpty { return url }
    return "\(base.hasSuffix("/") ? String(base.dropLast()) : base)/#/gym/shared/\(token)"
  }
}

nonisolated enum SessionShareState: Equatable, Sendable {
  case closed(note: String? = nil)
  case working
  case live(SessionPublicLink, copied: Bool = false, note: String? = nil)
  case revoked

  var title: String {
    switch self {
    case .closed, .working: String(localized: "Share this workout")
    case .live: String(localized: "The link is live")
    case .revoked: String(localized: "The link is dead")
    }
  }

  var action: String {
    switch self {
    case .closed(let note): note == nil ? String(localized: "Get a link") : String(localized: "Try again")
    case .working: "…"
    case .live(_, let copied, _): copied ? String(localized: "Copied") : String(localized: "Copy link")
    case .revoked: String(localized: "Get a link")
    }
  }

  var note: String? {
    switch self {
    case .closed(let note), .live(_, _, let note): note
    case .working, .revoked: nil
    }
  }
  var isLive: Bool { if case .live = self { true } else { false } }

  func body(expiry: String = "") -> String {
    switch self {
    case .closed, .working:
      String(localized: "Anyone with the link can read this workout.\nIncludes set notes.\nLinks last 30 days. End sharing anytime.")
    case .live:
      String(localized: "Anyone who has this link can read this one workout. It stops working on \(expiry), and revoking it kills it immediately.")
    case .revoked:
      String(localized: "Anyone still holding it gets nothing. You can make a new one whenever you like.")
    }
  }
}

@Observable @MainActor final class SessionShareModel {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  var state: SessionShareState = .closed()
  @ObservationIgnored var task: Task<Void, Never>?
  @ObservationIgnored private var generation = 0
  @ObservationIgnored private var previous: SessionShareState?
  private let mint: () async throws -> SessionPublicLink
  private let revoke: () async throws -> Void

  init(mint: @escaping () async throws -> SessionPublicLink, revoke: @escaping () async throws -> Void) {
    self.mint = mint; self.revoke = revoke
  }

  @discardableResult func getLink() -> Task<Void, Never>? {
    guard state != .working else { return nil }
    let standing = state
    previous = standing; state = .working; generation += 1
    let request = generation, mint = mint
    let pending = Task { [weak self] in
      do {
        let share = try await mint()
        try Task.checkCancellation()
        guard let self, self.generation == request else { return }
        self.state = .live(share); self.task = nil; self.previous = nil
      } catch {
        guard let self, self.generation == request else { return }
        self.state = Self.isCancellation(error) ? standing : .closed(note: Self.message(error, revoking: false))
        self.task = nil; self.previous = nil
      }
    }
    task = pending; return pending
  }

  func copied() {
    guard case .live(let share, _, let note) = state else { return }
    state = .live(share, copied: true, note: note)
  }

  @discardableResult func revokeLink() -> Task<Void, Never>? {
    guard case .live(let share, _, _) = state else { return nil }
    let standing = state
    previous = standing; state = .working; generation += 1
    let request = generation, revoke = revoke
    let pending = Task { [weak self] in
      do {
        try await revoke()
        try Task.checkCancellation()
        guard let self, self.generation == request else { return }
        self.state = .revoked; self.task = nil; self.previous = nil
      } catch {
        guard let self, self.generation == request else { return }
        self.state = Self.isCancellation(error) ? standing : .live(share, note: Self.message(error, revoking: true))
        self.task = nil; self.previous = nil
      }
    }
    task = pending; return pending
  }

  func cancel() {
    generation += 1; task?.cancel(); task = nil
    if let previous { state = previous }
    previous = nil
  }

  func accountChanged() {
    cancel(); state = .closed()
  }

  static func isCancellation(_ error: any Error) -> Bool {
    error is CancellationError || (error as? URLError)?.code == .cancelled
  }

  // What a refusal says of itself. A service that failed or is busy (500 and above) refused nothing, and its words are not
  // for the person.
  static func refusal(_ error: any Error) -> String? {
    if let error = error as? GymRESTFailure, error.status < 500 { return error.message }
    return (error as? AppFailure)?.message
  }

  static func message(_ error: any Error, revoking: Bool) -> String {
    if GymRESTClient.needsConnection(error) {
      return revoking ? String(localized: "Sharing needs a connection. The link is still live.") : String(localized: "Sharing needs a connection. The link wasn’t made.")
    }
    if let refusal = refusal(error) { return refusal }
    return revoking ? String(localized: "the log didn’t answer — the link is still live") : String(localized: "the log didn’t answer — the link wasn’t made")
  }
}

// The session row's context menu and accessibility action and the session's bar all open the room's one Share this
// workout sheet, in every account state.
nonisolated struct SessionShareID: Identifiable { let id: ID<Session> }
private struct SessionShareDoor: EnvironmentKey { static let defaultValue: (@MainActor (ID<Session>) -> Void)? = nil }
extension EnvironmentValues {
  var gymShareSession: (@MainActor (ID<Session>) -> Void)? {
    get { self[SessionShareDoor.self] }
    set { self[SessionShareDoor.self] = newValue }
  }
}

extension GymModel {
  // A link is minted on the account, so a phone signed out, or paused, offers sign-in where sharing would be.
  var sharingNeedsSignIn: Bool { isAnonymous || account == nil || authPaused }

  func mintSessionShare(_ id: ID<Session>) async throws -> SessionPublicLink {
    do {
      guard !accountTransition else { throw AppFailure(message: String(localized: "Wait for the account change to finish.")) }
      guard !sharingNeedsSignIn, let owner = account else { throw AppFailure(message: String(localized: "Sharing needs your account. Sign in first.")) }
      let data = try await rest.request("/gym/v1/sessions/\(id)/share", method: "POST")
      try Task.checkCancellation()
      guard account == owner, !accountTransition, !authPaused else { throw CancellationError() }
      let share: SessionPublicLink
      do { share = try JSONDecoder().decode(SessionPublicLink.self, from: data) }
      catch {
        telemetry.event("api_request_failed", properties: ["method": "POST", "route": "/gym/v1", "operation": "gym_rest", "failure_kind": "decode"])
        telemetry.failure("gym_rest", kind: "decode")
        throw error
      }
      telemetry.event("gym_action", properties: ["screen": "session_share", "outcome": "ok"])
      return share
    } catch {
      if !SessionShareModel.isCancellation(error) {
        telemetry.event("gym_action", properties: ["screen": "session_share", "outcome": SessionShareModel.refusal(error) == nil ? "failed" : "refused"])
      }
      throw error
    }
  }

  func revokeSessionShare(_ id: ID<Session>) async throws {
    do {
      guard !accountTransition else { throw AppFailure(message: String(localized: "Wait for the account change to finish.")) }
      guard !sharingNeedsSignIn, let owner = account else { throw AppFailure(message: String(localized: "Sharing needs your account. Sign in first.")) }
      _ = try await rest.request("/gym/v1/sessions/\(id)/share", method: "DELETE")
      try Task.checkCancellation()
      guard account == owner, !accountTransition, !authPaused else { throw CancellationError() }
      telemetry.event("gym_action", properties: ["screen": "session_share", "outcome": "ok"])
    } catch {
      if !SessionShareModel.isCancellation(error) {
        telemetry.event("gym_action", properties: ["screen": "session_share", "outcome": SessionShareModel.refusal(error) == nil ? "failed" : "refused"])
      }
      throw error
    }
  }
}

struct SessionShareSheet: View {
  let gym: GymModel
  let signIn: () -> Void
  @Environment(\.dismiss) private var dismiss
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var owner: String?
  @State private var sharing: SessionShareModel

  init(gym: GymModel, sessionID: ID<Session>, signIn: @escaping () -> Void) {
    self.gym = gym; self.signIn = signIn
    _owner = State(initialValue: gym.account)
    _sharing = State(initialValue: SessionShareModel(mint: { try await gym.mintSessionShare(sessionID) },
                                                    revoke: { try await gym.revokeSessionShare(sessionID) }))
  }

  var base: String { gym.runtime?.settings.baseURL?.absoluteString ?? "https://windmill.works" }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          Text(sharing.state.body(expiry: expiry)).font(.body).foregroundStyle(GymPalette.inkDim)
          if case .live(let share, _, _) = sharing.state {
            Text(share.link(base: base))
              .font(.footnote).foregroundStyle(GymPalette.accent)
              .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
              .padding(RoomSpace.inset).background(GymPalette.card, in: .card)
              .accessibilityIdentifier("gym-share-link")
          }
        }.frame(maxWidth: .infinity, alignment: .leading).padding()
      }
      .modifier(GymPage())
      .navigationTitle(sharing.state.title).navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } }
      }.roomBar(.gym)
      .reachBand(edge: sharing.state.isLive ? .page(GymPalette.canvas) : .system) {
        VStack(spacing: 0) {
          if let note = sharing.state.note {
            RoomTransient(message: note, room: .gym).accessibilityIdentifier("gym-share-error")
          }
          if gym.sharingNeedsSignIn {
            ActionBand(title: String(localized: "Sign in to share"), room: .gym, actionIdentifier: "gym-share-sign-in") { signIn(); dismiss() }
          } else {
            ActionBand(title: sharing.state.action, room: .gym,
                       busy: sharing.state == .working, actionIdentifier: "gym-share-primary") {
              if case .live(let share, _, _) = sharing.state {
                guard gym.account == owner, !gym.accountTransition, !gym.authPaused else { sharing.accountChanged(); return }
                UIPasteboard.general.string = share.link(base: base); sharing.copied()
                gym.telemetry.event("gym_action", properties: ["screen": "session_share", "outcome": "ok"])
              } else { owner = gym.account; sharing.getLink() }
            }
          }
          if sharing.state.isLive {
            Button("Revoke the link", role: .destructive) { sharing.revokeLink() }
              .font(.body).buttonStyle(.borderless).frame(minHeight: RoomSpace.minimumTarget)
              .accessibilityIdentifier("gym-share-revoke")
          }
        }.padding(.bottom, RoomSpace.inset).roomMotion(sharing.state.note)
      }
      .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": "session_share"]) }
      .onDisappear { sharing.cancel() }
      .onChange(of: gym.account) { _, _ in sharing.accountChanged() }
      .onChange(of: gym.accountTransition) { _, changing in if changing { sharing.accountChanged() } }
      .onChange(of: gym.authPaused) { _, paused in if paused { sharing.accountChanged() } }
    }.presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium])
  }

  var expiry: String {
    guard case .live(let share, _, _) = sharing.state else { return "" }
    return gym.dates.day(Instant(ms: share.expiresAt), inSentence: true)
  }
}
