import SwiftUI
import UIKit
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncObservation

// Share (Roadmap on iOS §7.4; Roadmap · iOS 09.1a to 09.2b): one switch on a root, which the title menu's Share raises over
// the open roadmap. It reads the roadmap's visibility from the phone's copy and writes it by the domain's `SetVisibility`
// through the room's write door, `public` on and `private` off; the server then writes the reach of the roadmap and of
// every subtree under it. A link opens for no one until the server holds the change, so the switch waits for an account
// and a connection, and while the phone's copy and Windmill's differ the sentence under it says when the link opens, or
// that the old one keeps opening (09.1d to 09.1g). While the roadmap is public the sheet hands out its share address (§4),
// with a connection or without.
@Observable @MainActor
final class ShareSheet: Identifiable {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  unowned let room: RoadmapModel
  // The roadmap the sheet shares, a root of the person's own list.
  let tree: DomainKit.ID<RoadmapEntry>
  // The visibility the switch last wrote, which it shows until the phone's copy is read again with it, so it never snaps
  // back.
  private(set) var turned: Bool?
  // What Windmill holds of the roadmap's visibility, as the phone last heard it; nil until read, or where the read failed,
  // when the sheet says nothing of it.
  private(set) var windmill: Heard?

  // The confirmed row of the roadmap's meta, the server's copy as the phone last heard it: whether it holds the roadmap
  // public, and whether it holds the phone's latest change of its visibility, the confirmed row then holding the stamp of
  // the visibility the phone's copy holds. A change sent and taken is not heard until the phone next pulls. With no
  // confirmed row, the visibility the roadmap was made with is no change.
  struct Heard: Equatable {
    let isPublic: Bool
    let current: Bool

    init(drawn: Record?, confirmed: Record?) throws {
      isPublic = try confirmed.map { try RoadmapMeta(Fields($0)).visibility == "public" } ?? false
      let stamp = drawn?.stamps["visibility"]
      current = stamp == confirmed?.stamps["visibility"] || (confirmed == nil && stamp == drawn?.born)
    }
  }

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
      windmill = try room.runner.read(tree.tree) { (scope: Reader) throws -> Heard in
        try Heard(drawn: scope.repository(RoadmapMeta.self).record(RoadmapMeta.singleton, in: .drawn),
                  confirmed: scope.confirmed(RoadmapMeta.self, RoadmapMeta.singleton))
      }
    } catch {
      windmill = nil
      room.report(read: error)
    }
  }

  // The visibility the sheet shows may not be Windmill's yet: the phone holds a change of it Windmill has not been heard to
  // hold, or Windmill holds another. Nothing is claimed while the roadmap is not open or what Windmill holds is unknown.
  var unsent: Bool {
    guard open != nil, let windmill else { return false }
    return !windmill.current || windmill.isPublic != isPublic
  }

  // A step of the roadmap owns a subtree, which goes public with it (09.1c).
  var subtrees: Bool { open?.rows.values.contains { $0.opening?.owned == true } ?? false }

  var signedIn: Bool { room.root.links?.sources.signedIn() ?? false }
  var online: Bool { room.root.links?.sources.online() ?? false }

  // The roadmap's share address, while it is public.
  var address: URL? {
    guard isPublic else { return nil }
    return room.root.links?.sources.address(of: tree.description)
  }

  // The sentence under the switch that is true now: signed out, why the switch waits (09.2a); while the visibility it shows
  // may not be Windmill's yet, when its link opens (09.1d, 09.1e) or, private, that the old link may keep opening (09.1f),
  // offline adding when; else, offline, why the switch waits (09.2b), or who can see the roadmap (09.1a to 09.1c).
  var footer: String {
    if !signedIn { return String(localized: "Sign in to share a roadmap.") }
    if unsent && isPublic {
      switch (online, subtrees) {
      case (true, false): return String(localized: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
      case (true, true): return String(localized: "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
      case (false, false): return String(localized: "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
      case (false, true): return String(localized: "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
      }
    }
    if unsent {
      if !online { return String(localized: "The link keeps opening until the change reaches Windmill, when you’re online again.") }
      return String(localized: "The link keeps opening until the change reaches Windmill.")
    }
    if !online { return String(localized: "Sharing needs a connection.") }
    if !isPublic { return String(localized: "Only you can view this roadmap.") }
    if subtrees { return String(localized: "Anyone with this link can view and fork this roadmap, subtrees included, and it can appear in the public gallery.") }
    return String(localized: "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.")
  }

  // The switch turned: the roadmap's visibility written as any change, with nothing to confirm (09.1b), and
  // shown at once. A write that changes nothing tells nothing; what the domain refuses, or a commit that fails, leaves the
  // switch where the copy holds it.
  func turn(public wanted: Bool) {
    guard signedIn, online, open != nil, wanted != isPublic else { return }
    let step = wanted ? "publish" : "private"
    switch room.write(SetVisibility(tree: tree, visibility: wanted ? "public" : "private"), as: "visibility") {
    case .committed:
      turned = wanted
      follow()
      room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": step, "outcome": "ok"])
    case .unchanged: turned = nil
    case .refused, .failed, .overtaken:
      turned = nil
      room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": step, "outcome": "failed"])
    }
  }

  // Share Link, pressed: the address handed to the system's share sheet.
  func shared() {
    handedOut(as: "link")
  }

  // Copy Link: the share address on the pasteboard.
  func copy() {
    guard let address else { return }
    UIPasteboard.general.url = address
    handedOut(as: "copy")
  }

  // The address handed out tells whether its link opens now, Windmill holding the change, or later, once it reaches it;
  // where what Windmill holds is unknown, neither.
  func handedOut(as step: String) {
    var properties = ["verb": "share", "step": step]
    if windmill != nil { properties["sent"] = unsent ? "later" : "now" }
    room.telemetry.event("roadmap_verb", properties: properties)
  }

  // Sign In, signed out (09.2a): the shell's sign-in, over the sheet, which stands again once it closes.
  func signIn() {
    room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "sign_in"])
  }
}

extension RoadmapModel {
  // Share is offered on a root of the person's list, the open one or one gone into through a step that opens it: a
  // subtree is reached with the root it stands in.
  var shares: Bool {
    guard owns, let shown else { return false }
    return root.roadmaps.contains { $0.id.utf8.elementsEqual(shown.listed.id.utf8) }
  }

  // Whether other people can see the person's roadmap the room shows: the root it stands under, or is, has its link on.
  var isPublic: Bool {
    guard owns, let shown, let place = account.location(of: shown.listed.id).place else { return false }
    return account.trees.first { $0.id.utf8.elementsEqual(place.root.utf8) }?.meta?.visibility == "public"
  }

  // Copy Link, in the … menu of a step other people can see: the step's address on the pasteboard.
  func copyLink(of step: String) {
    guard let shown, let address = root.links?.sources.address(of: shown.id.description, step: step) else { return }
    clipboard.copy(address.absoluteString)
    telemetry.event("roadmap_board_step_action", properties: ["surface": "document", "action": "copyLink"])
  }

  // Share, in the title menu. The sheet is the stack's, raised by the root's room.
  func openShare() {
    guard shares, let shown else { return }
    root.share = ShareSheet(of: shown.id, room: self)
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
      .sheet(isPresented: Binding(get: { app.sheet != nil }, set: { if !$0 { app.closeSheet() } }),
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
