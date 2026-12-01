import SwiftUI
import UIKit
import DomainKit
import RoadmapDomain

// Share (Roadmap on iOS §7.4; Roadmap · iOS 09.1a to 09.2b): one switch on a root, which the title menu's Share raises over
// the open roadmap. It reads the roadmap's visibility from the phone's copy and writes it by the domain's `SetVisibility`
// through the room's write door, `public` on and `private` off; the server then writes the reach of the roadmap and of
// every subtree under it. A link opens for no one until the server holds the change, so the switch waits for an account
// and a connection, and while the phone's copy and Windmill's differ the sentence under it says when the link opens, or
// that the old one keeps opening (09.1d to 09.1g). While the roadmap is public the sheet hands out its share address (§4),
// with a connection or without.
@Observable @MainActor
final class ShareSheet: Identifiable {
  unowned let room: RoadmapModel
  // The roadmap the sheet shares, a root of the person's own list.
  let tree: DomainKit.ID<RoadmapEntry>
  // The visibility the switch last wrote, which it shows until the phone's copy is read again with it, so it never snaps
  // back.
  private(set) var turned: Bool?
  // Windmill holds the roadmap public: the visibility of the server's copy as the phone last heard it, its confirmed row,
  // which a change made on the phone reaches once it is sent and received.
  private(set) var publicOnWindmill = false

  init(of tree: DomainKit.ID<RoadmapEntry>, room: RoadmapModel) {
    self.room = room
    self.tree = tree
    follow()
  }

  // The roadmap, while the room has it open.
  var open: RoadmapModel.OpenRoadmap? {
    guard let shown = room.shown, shown.id == tree else { return nil }
    return shown
  }

  // The room no longer shows the roadmap: another opened, or none. While the copy is read again, as across a sign-in, the
  // sheet stands.
  var gone: Bool {
    switch room.phase {
    case .open(let shown): shown.id != tree
    case .empty, .failed: true
    case .unread: false
    }
  }

  var isPublic: Bool { turned ?? held }

  // The visibility the phone's copy holds.
  var held: Bool { open?.tree.meta?.visibility == "public" }

  // The phone's copy was read again: once it holds what the switch wrote, the switch reads it from there, and what Windmill
  // holds is read again beside it.
  func follow() {
    if turned == held { turned = nil }
    do {
      let confirmed = try room.runner.read(tree.tree) { try $0.confirmed(RoadmapMeta.self, RoadmapMeta.singleton) }
      publicOnWindmill = try confirmed.map { try RoadmapMeta(Fields($0)).visibility == "public" } ?? false
    } catch {
      room.report(read: error)
    }
  }

  // A step of the roadmap owns a subtree, which goes public with it (09.1c).
  var subtrees: Bool { open?.rows.values.contains { $0.opening?.owned == true } ?? false }

  var signedIn: Bool { room.links?.sources.signedIn() ?? false }
  var online: Bool { room.links?.sources.online() ?? false }

  // The roadmap's share address, while it is public.
  var address: URL? {
    guard isPublic else { return nil }
    return room.links?.sources.address(of: tree.description)
  }

  // The sentence under the switch that is true now: signed out, why the switch waits (09.2a); while Windmill does not hold
  // the phone's change yet, when its link opens (09.1d, 09.1e) or that the old link keeps opening (09.1f), offline adding
  // when; else, offline, why the switch waits (09.2b), or who can see the roadmap (09.1a to 09.1c).
  var footer: String {
    if !signedIn { return String(localized: "Sign in to share a roadmap.") }
    if isPublic && !publicOnWindmill {
      switch (online, subtrees) {
      case (true, false): return String(localized: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
      case (true, true): return String(localized: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
      case (false, false): return String(localized: "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
      case (false, true): return String(localized: "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
      }
    }
    if !isPublic && publicOnWindmill {
      if !online { return String(localized: "The link keeps opening until the change reaches Windmill, when you’re online again.") }
      return String(localized: "The link keeps opening until the change reaches Windmill.")
    }
    if !online { return String(localized: "Sharing needs a connection.") }
    if !isPublic { return String(localized: "Only you can view this roadmap.") }
    if subtrees { return String(localized: "Anyone with this link can view and fork this roadmap, subtrees included, and it can appear in the public gallery.") }
    return String(localized: "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.")
  }

  // The switch turned: the roadmap's visibility written as any change, with no Undo and nothing to confirm (09.1b), and
  // shown at once. A write that changes nothing tells nothing; what the domain refuses, or a commit that fails, leaves the
  // switch where the copy holds it.
  func turn(public wanted: Bool) {
    guard signedIn, online, open != nil, wanted != isPublic else { return }
    let step = wanted ? "publish" : "private"
    switch room.write(SetVisibility(tree: tree, visibility: wanted ? "public" : "private"), as: "visibility") {
    case .committed(_, let receipt):
      room.forget(receipt.gestureId)
      turned = wanted
      follow()
      room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": step, "outcome": "ok"])
    case .unchanged: turned = nil
    case .refused, .failed:
      turned = nil
      room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": step, "outcome": "failed"])
    }
  }

  // Share Link, pressed: the address handed to the system's share sheet.
  func shared() {
    room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "link"])
  }

  // Copy Link: the share address on the pasteboard.
  func copy() {
    guard let address else { return }
    UIPasteboard.general.url = address
    room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "copy"])
  }

  // Sign In, signed out (09.2a): the shell's sign-in, over the sheet, which stands again once it closes.
  func signIn() {
    room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "sign_in"])
  }
}

extension RoadmapModel {
  // Share, in the title menu of the person's own room, whose roadmap is a root; a roadmap gone into has none.
  func openShare() {
    guard case .owner = role, let shown else { return }
    share = ShareSheet(of: shown.id, room: self)
    telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "open"])
  }
}

// Share Link's press, which tells before the system's share sheet rises: ShareLink takes a button style, so the row stays
// the stock ShareLink.
struct ToldPress: PrimitiveButtonStyle {
  let told: () -> Void

  func makeBody(configuration: Configuration) -> some View {
    Button(role: configuration.role) {
      told()
      configuration.trigger()
    } label: {
      configuration.label
    }
  }
}

// The Share sheet (09.1a to 09.2b, 09.1d to 09.1g): a medium sheet with its close button, the switch over the sentence true
// now, and while the roadmap is public Share Link, the system's share sheet, and Copy Link. Signed out the switch is dimmed and Sign In
// stands at the sheet's foot, opening the shell's sign-in over the sheet.
struct RoadmapShare: View {
  let share: ShareSheet
  let app: AppModel

  var body: some View {
    NavigationStack {
      Form {
        Section {
          // A switch that waits is dimmed with its words (09.2a, 09.2b).
          let turns = share.signedIn && share.online
          Toggle("Public link", isOn: Binding(get: { share.isPublic }, set: { share.turn(public: $0) }))
            .foregroundStyle(turns ? RoadmapPalette.ink : RoadmapPalette.inkFaint).tint(RoadmapPalette.accent).disabled(!turns)
            .listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-share-public")
        } footer: {
          // Once the change reaches Windmill, the sentence that waited on it fades into the one true now (09.1d to 09.1b).
          Text(share.footer).foregroundStyle(RoadmapPalette.inkDim).contentTransition(.opacity).animation(.default, value: share.footer)
            .accessibilityIdentifier("roadmap-share-footer")
        }
        if let address = share.address {
          Section {
            ShareLink(item: address) { Label("Share Link", systemImage: "square.and.arrow.up") }
              .buttonStyle(ToldPress(told: share.shared))
              .listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-share-link")
            Button("Copy Link", systemImage: "link") { share.copy() }
              .listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-share-copy")
          }.foregroundStyle(RoadmapPalette.accent)
        }
      }.scrollContentBackground(.hidden).contentMargins(.top, RoomSpace.related, for: .scrollContent)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .navigationTitle("Share").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            SheetClose(word: "Done") { share.room.share = nil }.accessibilityIdentifier("roadmap-share-close")
          }
        }.roomBar(.roadmap)
        .modifier(SignInFoot(share: share, app: app))
    }.tint(RoadmapPalette.accent).presentationDetents([.medium]).presentationDragIndicator(.visible)
      // The shell's sign-in stands over the sheet while the room's waits.
      .onAppear { app.roomSheetUp = true }
      .onDisappear { app.roomSheetUp = false }
      .sheet(isPresented: Binding(get: { app.sheet != nil }, set: { if !$0 { app.cancelAuthentication(); app.sheet = nil } }),
             onDismiss: { app.dismissSheet() }) { AccountSheet(model: app) }
  }

  // 09.2a: Sign In at the sheet's foot while the phone is signed out.
  struct SignInFoot: ViewModifier {
    let share: ShareSheet
    let app: AppModel

    @ViewBuilder func body(content: Content) -> some View {
      if share.signedIn {
        content
      } else if #available(iOS 26.0, *) {
        content.safeAreaBar(edge: .bottom) { button.buttonStyle(.glass) }
      } else {
        content.safeAreaInset(edge: .bottom) { button.buttonStyle(.bordered) }
      }
    }

    var button: some View {
      Button {
        share.signIn()
        app.signIn(for: .share)
      } label: {
        Text("Sign In").font(.body.weight(.semibold)).frame(maxWidth: .infinity)
      }.buttonBorderShape(.capsule).controlSize(.large).tint(RoadmapPalette.accent)
        .padding(.horizontal, RoomSpace.inset).padding(.vertical, 6)
        .accessibilityIdentifier("roadmap-share-sign-in")
    }
  }
}
