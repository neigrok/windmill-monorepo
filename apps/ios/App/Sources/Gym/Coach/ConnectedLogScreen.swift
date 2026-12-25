import SwiftUI
import Observation
import DomainKit

nonisolated struct CoachConnection: Identifiable, Equatable {
  let id: String
  let name: String
  let created: Int64
  let levels: String
  let key: Bool
  func meta(_ dates: GymDate) -> String {
    let since = String(localized: "since \(dates.day(Instant(ms: created), inSentence: true))", comment: "When a tool was connected, in its row's meta line: %@ is a date (Sep 23, with its year when not this one) or the lowercase word today or yesterday")
    return [key ? String(localized: "API key") : nil, levels, since].compactMap { $0 }.joined(separator: " · ")
  }
  // What a grant's scope lets a tool do, in the words its row says them.
  static func level(_ scope: String) -> String {
    switch scope {
    case "read": String(localized: "read", comment: "A connected tool may read the log")
    case "write": String(localized: "write", comment: "A connected tool may write to the log")
    default: String(localized: "delete", comment: "A connected tool may delete from the log")
    }
  }
  // What a key opens: every product an agent can reach, and never the journal.
  static var everyProduct: String {
    String(localized: "Roadmap and Gym", comment: "What an API key opens, in its row's meta line: API key · Roadmap and Gym · since Sep 23")
  }
  struct Grant: Decodable { let clientId: String; let name: String?; let grantedMs: Int64; let scope: String? }
  struct Key: Decodable { let id: String; let name: String?; let createdMs: Int64 }
  struct Grants: Decodable { let grants: [Grant] }
  struct Keys: Decodable { let keys: [Key] }
  static func decode(grants: Data, keys: Data) throws -> [CoachConnection] {
    let grants = try JSONDecoder().decode(Grants.self, from: grants).grants
    let keys = try JSONDecoder().decode(Keys.self, from: keys).keys
    let approved = grants.compactMap { grant -> CoachConnection? in
      let scope = (grant.scope ?? "").split(whereSeparator: \.isWhitespace).map(String.init)
      let levels = ["read", "write", "delete"].filter { scope.contains("gym:" + $0) }
      guard scope.isEmpty || !levels.isEmpty else { return nil }
      let name = (grant.name ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
      return CoachConnection(id: "grant:" + grant.clientId, name: name.isEmpty ? String(localized: "A connected tool") : name,
        created: grant.grantedMs, levels: scope.isEmpty ? everyProduct : levels.map(level).joined(separator: " · "), key: false)
    }
    return approved + keys.map { key in
      let name = (key.name ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
      return CoachConnection(id: "key:" + key.id, name: name.isEmpty ? String(localized: "A static key") : name,
        created: key.createdMs, levels: everyProduct, key: true)
    }
  }
}

@Observable @MainActor final class CoachConnections {
  let gym: GymModel
  let rest: GymRESTClient
  var owner: String?
  var rows: [CoachConnection]?
  var reading = false
  var failed = false
  var connectionRequired = false
  var generation = 0
  init(gym: GymModel, rest: GymRESTClient? = nil) { self.gym = gym; self.rest = rest ?? CoachFixture.rest(gym) }
  // Connected tools' value in You: the tools' names, or their number where the names do not fit; nothing while none is known.
  var summary: [String] {
    guard let rows, !rows.isEmpty else { return [] }
    return [rows.map(\.name).formatted(.list(type: .and, width: .narrow).locale(.app)), rows.count.formatted(.number.locale(.app))]
  }
  // You's row and the page share one answer, so a view that leaves takes no read from the other: each runs to its end.
  func load() async { await Task { await read() }.value }
  // What was read stands for its account until the next answer.
  private func read() async {
    generation += 1; let generation = generation
    guard gym.coachAccountAvailable, !gym.authPaused else { rows = nil; reading = false; failed = false; owner = nil; return }
    let account = gym.account
    if owner != account { rows = nil }
    owner = account; reading = true; failed = false; connectionRequired = false
    defer { if self.generation == generation { reading = false } }
    do {
      async let grants = rest.coachRequest("/v1/oauth/grants", expectedAccount: account)
      async let keys = rest.coachRequest("/v1/mcp-keys", expectedAccount: account)
      let data = try await (grants, keys)
      guard account == gym.account, !gym.accountTransition, self.generation == generation else { return }
      rows = try CoachConnection.decode(grants: data.0, keys: data.1)
    } catch {
      guard account == gym.account, self.generation == generation, !(error is CancellationError) else { return }
      rows = nil; failed = true
      connectionRequired = GymRESTClient.needsConnection(error)
      if error is DecodingError { rest.telemetry.failure("account_connections", kind: "decode") }
    }
  }
}

// What reaches the log from outside tools: the credentials connected, or, with none, what a tool may do above Connect a tool.
struct ConnectedLogScreen: View {
  let gym: GymModel
  @State var connections: CoachConnections
  @Environment(\.openURL) var openURL
  @Environment(\.coachOpenAccount) var openAccount
  @State var browserError = false
  // You lends the connections its own row reads; Coach's door reads its own.
  init(gym: GymModel, connections: CoachConnections? = nil) {
    self.gym = gym
    _connections = State(initialValue: connections ?? CoachConnections(gym: gym))
  }
  var listed: [CoachConnection] { gym.coachAccountAvailable && connections.owner == gym.account ? connections.rows ?? [] : [] }
  var unknown: Bool { gym.coachAccountAvailable && connections.failed }
  // Something may reach the log: the list leads with it, and what tools may do moves behind How this works.
  var drawsConnections: Bool { unknown || !listed.isEmpty }
  var body: some View {
    List {
      Group {
        if drawsConnections {
          Section("Connected") {
            if unknown {
              Text(connections.connectionRequired ? "Connect to the internet to read your connections." : "Couldn’t read your connections.").foregroundStyle(GymPalette.inkDim)
            }
            ForEach(listed) { row in
              Button { browse("settings", action: "manage") } label: {
                HStack(spacing: RoomSpace.related) {
                  GymRow(title: row.name, meta: row.meta(gym.dates))
                  Image(systemName: "arrow.up.forward").font(.footnote.weight(.semibold)).foregroundStyle(GymPalette.inkFaint).accessibilityHidden(true)
                }.contentShape(Rectangle())
              }.buttonStyle(.plain).accessibilityHint("opens in your browser").accessibilityIdentifier("coach-connection-" + row.id)
            }
          }
        } else {
          ConnectedLogCapabilities {
            Text("Your log, read by ChatGPT or Claude.").font(.subheadline).foregroundStyle(GymPalette.inkDim).textCase(nil)
          }
        }
        Section {
          NavigationLink { ConnectedLogGuide(gym: gym, capabilities: drawsConnections) } label: { Text("How this works").foregroundStyle(GymPalette.ink) }
            .accessibilityIdentifier("coach-connected-how")
        }
      }.listRowBackground(GymPalette.card)
    }.listStyle(.insetGrouped).navigationTitle("Connected tools").modifier(GymPage()).accessibilityIdentifier("gym-connected-log")
      .reachBand {
        VStack(spacing: 0) {
          GymTransient(gym: gym, message: browserError ? String(localized: "The browser couldn’t be opened. Try again.") : nil,
                       dismiss: { browserError = false }, errorIdentifier: "gym-coach-error")
          connect
        }
      }
      .gymTabBar()
      .refreshable { await connections.load() }
      .task(id: "\(gym.account ?? ""):\(gym.authPaused):\(gym.accountTransition)") { await connections.load() }
      .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": "connected_log"]) }
  }
  var connectTitle: String { gym.coachAccountAvailable ? String(localized: "Connect a tool") : String(localized: "Sign in first") }
  // The screen's one primary; signed in, its symbol names the browser it leaves for.
  var connect: some View {
    ActionBand(title: connectTitle, room: .gym, actionIdentifier: "coach-connect-tool",
               symbol: gym.coachAccountAvailable ? "arrow.up.forward" : nil) {
      if gym.coachAccountAvailable { browse("connect", action: "connect") } else { openAccount?() }
    }.accessibilityHint(gym.coachAccountAvailable ? "opens in your browser" : "")
  }
  // Connect a tool and a credential's row leave for the browser; the event records whether it opened.
  func browse(_ route: String, action: String) {
    guard let base = gym.runtime?.settings.baseURL, let url = URL(string: "/#/" + route, relativeTo: base)?.absoluteURL else {
      browserError = true
      gym.telemetry.event("gym_connect_tool", properties: ["action": action, "outcome": "failed"]); return
    }
    openURL(url) { accepted in
      browserError = !accepted
      gym.telemetry.event("gym_connect_tool", properties: ["action": action, "outcome": accepted ? "ok" : "failed"])
      if !accepted { gym.telemetry.failure("gym_action", kind: "unexpected") }
    }
  }
}

// What a connected tool may do with the log, and the one caption that says what waits for the lifter.
struct ConnectedLogCapabilities<Header: View>: View {
  @ViewBuilder let header: () -> Header
  var body: some View {
    Section {
      GymRow(title: String(localized: "connected-tool.read", defaultValue: "Read", comment: "What a connected tool may do with the log: read it"),
             meta: String(localized: "sets, workouts, routines, records, notes, weigh-ins"))
      GymRow(title: String(localized: "connected-tool.write", defaultValue: "Write", comment: "What a connected tool may do with the log: write to it"),
             meta: String(localized: "logs sets · saves notes · adds routines · shares workouts · proposes changes"))
      GymRow(title: String(localized: "connected-tool.delete", defaultValue: "Delete", comment: "What a connected tool may do with the log: delete from it"),
             meta: String(localized: "discards a workout · ends a share"))
    } header: { header() } footer: { Text("A routine change waits for your Apply; the rest lands at once.") }
  }
}

// How this works: the brief's five lines and, while something is connected, what tools may do.
struct ConnectedLogGuide: View {
  let gym: GymModel
  let capabilities: Bool
  var body: some View {
    List {
      Group {
        Section {
          let lines = [String(localized: "One URL pasted into your tool. Your browser opens once to approve."),
                       String(localized: "A shared workout is public for 30 days, until you end it."),
                       String(localized: "No tool can apply a proposal or edit a logged set."),
                       String(localized: "Allowing Gym includes deleting, and a discarded workout is gone for good."),
                       String(localized: "End a connection under Settings → Connected tools; a key under API keys.")]
          ForEach(lines.indices, id: \.self) { Text(lines[$0]) }
        }
        if capabilities { ConnectedLogCapabilities { EmptyView() } }
      }.listRowBackground(GymPalette.card)
    }.listStyle(.insetGrouped).navigationTitle("How this works").modifier(GymPage()).accessibilityIdentifier("gym-connected-guide")
      .gymTabBar()
      .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": "connected_log_guide"]) }
  }
}
