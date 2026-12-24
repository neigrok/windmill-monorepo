import SwiftUI

// The probe host app (design §10): a dev and test build over the probe product, its screens each one tab.
@main
struct ProbeApp: App {
  let probe: Probe

  init() {
    do {
      probe = try Probe(settings: LaunchSettings())
    } catch {
      fatalError("the probe could not compose its engine: \(error)")
    }
  }

  var body: some Scene {
    WindowGroup {
      ProbeScreens(probe: probe).task {
        do { try await probe.reauthenticate() } catch { fatalError("the probe could not re-authenticate: \(error)") }
        await probe.replicas.start()
      }
    }
  }
}

struct ProbeScreens: View {
  let probe: Probe

  var body: some View {
    TabView {
      Tab("Replicas", systemImage: "externaldrive") { ReplicasScreen(probe: probe) }
      Tab("Outbox", systemImage: "tray.and.arrow.up") { OutboxScreen(probe: probe) }
      Tab("Cursors", systemImage: "arrow.down.circle") { CursorsScreen(probe: probe) }
      Tab("Views", systemImage: "rectangle.split.2x1") { ViewsScreen(probe: probe) }
      Tab("Notices", systemImage: "exclamationmark.bubble") { NoticesScreen(probe: probe) }
      Tab("Actions", systemImage: "hand.tap") { ActionsScreen(probe: probe) }
      Tab("Lifecycle", systemImage: "person.crop.circle") { LifecycleScreen(probe: probe) }
      Tab("Faults", systemImage: "bolt.trianglebadge.exclamationmark") { FaultsScreen(probe: probe) }
      Tab("Pauses", systemImage: "waveform") { PausesScreen() }
    }
  }
}
