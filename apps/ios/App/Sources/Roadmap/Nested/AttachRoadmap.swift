import Foundation
import Observation
import SwiftUI
import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine

// Attach a Roadmap (Roadmap · iOS 07.6 to 07.7b, 07.12a, 07.12b, 14.1 to 14.4), pushed from a step's page, by its … menu,
// its Roadmap row's Change Roadmap, or Choose Roadmap where its roadmap cannot be found, and from the step form's Roadmap
// row: the person's own roadmaps, each holding the roadmaps under it in a disclosure of its own, found by name at every
// depth in the bar's drawer, the one the step opens checked, and every one a step here would close a loop with dimmed and
// saying why, its disclosure still open to the roadmaps under it. A choice on the page is written at once and pops, with
// Undo in the band, and one the room refuses says why under the list; in the form it sets the draft, which the form's save
// writes. None, first where the step opens one, makes it ordinary again, and its footer says what stays. A copied link can
// be pasted: to one of the person's roadmaps it chooses that one, and to one that would close a loop it chooses nothing,
// discloses that roadmap's row and says why where it was pasted; to one they can only read, that roadmap stands above
// theirs, to be forked first, which needs a connection and an account; to none they can read, it says so where it was
// pasted.
struct AttachRoadmap: View {
  let roadmap: RoadmapModel
  let step: String
  // The form's draft where the list is the form's row's; none where a choice is written at once.
  var draft: StepDraft?
  @Environment(\.dismiss) private var dismiss
  @Environment(AppModel.self) private var app: AppModel?
  @State private var query = ""
  @State private var pasted: PastedRoadmap?
  // Why the last choice or paste came to nothing, said under the list.
  @State private var refused: String?
  // The roadmaps whose disclosure stands open while nothing is sought: at first those above the roadmap the step opens, so
  // its check shows.
  @State var opened: Set<[UInt8]> = []

  init(roadmap: RoadmapModel, step: String, draft: StepDraft? = nil) {
    (self.roadmap, self.step, self.draft) = (roadmap, step, draft)
    _opened = State(initialValue: Set((current.map(choices.above) ?? []).map { Array($0.utf8) }))
  }

  var body: some View {
    let ids = roadmap.root.roadmaps.map(\.id)
    let choices = self.choices
    let sought = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let others = choices.all.contains { !$0.id.utf8.elementsEqual(from.utf8) }
    return List {
      if let current, sought.isEmpty {
        Section {
          Button { chooseNone() } label: {
            Text(String(localized: "None", comment: "Nothing chosen: no step in the step form's Requires or Opens, and no roadmap in its Roadmap row or the attach list"))
              .foregroundStyle(RoadmapPalette.ink).frame(maxWidth: .infinity, alignment: .leading)
          }.accessibilityIdentifier("roadmap-attach-none")
        } footer: {
          if let name = roadmap.name(of: current) {
            Text(String(localized: "\(name) stays. This step becomes ordinary.",
                        comment: "The attach list's None: the roadmap the step opens now, which detaching leaves as it is"))
              .foregroundStyle(RoadmapPalette.inkDim)
          }
        }.listRowBackground(RoadmapPalette.card)
      }
      if let pasted, case .readable(let title) = pasted.state, pasted.copy == nil {
        Section {
          HStack(spacing: 12) {
            Image(systemName: "globe").foregroundStyle(RoadmapPalette.accent).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
              Text(ListedRoadmap.name(of: title)).foregroundStyle(RoadmapPalette.ink)
              Text("Someone else’s · you can read it").font(.footnote).foregroundStyle(RoadmapPalette.inkDim)
            }
          }.accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-attach-pasted")
        } header: {
          StepSectionHeader(title: "Pasted link")
        } footer: {
          Text("Someone else’s roadmap? Fork it first — the copy is yours.").foregroundStyle(RoadmapPalette.inkDim)
        }.listRowBackground(RoadmapPalette.card)
      }
      Section {
        ForEach(choices.found(sought)) { choice in
          ChoiceRow(choice: choice, current: current, opened: sought.isEmpty ? $opened : nil, choose: choose)
        }
      } header: {
        StepSectionHeader(title: "Your Roadmaps")
      } footer: {
        if !others && sought.isEmpty { Text("You have no other roadmaps yet.").foregroundStyle(RoadmapPalette.inkDim) }
      }.listRowBackground(RoadmapPalette.card)
      Section {
        LabeledContent {
          PasteButton(payloadType: URL.self) { urls in Task { @MainActor in paste(urls.first) } }
            .buttonBorderShape(.capsule).tint(RoadmapPalette.accent).labelStyle(.titleAndIcon).accessibilityIdentifier("roadmap-attach-paste")
        } label: {
          Text("A Copied Link").foregroundStyle(RoadmapPalette.ink)
        }
      } footer: {
        if let refusal = refused ?? pasted?.refusal { Text(refusal).foregroundStyle(RoadmapPalette.ink).accessibilityIdentifier("roadmap-attach-refusal") }
      }.listRowBackground(RoadmapPalette.card)
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Find a roadmap")
      .navigationTitle("Roadmap").navigationBarTitleDisplayMode(.inline).roomBar(.roadmap)
      .modifier(ForkFirst(pasted: pasted, app: app))
      .onAppear {
        if draft != nil { roadmap.telemetry.event("roadmap_tree_attach", properties: ["step": "open", "door": "form"]) }
      }
      .onDisappear { pasted?.letGo() }
      .onChange(of: ids) { _, ids in pasted?.listed(ids) }
  }

  // The roadmap the step stands in, which every loop is read from.
  var from: String { roadmap.shown?.listed.id ?? "" }

  // The person's roadmaps as the phone's copy last read them, each marked where a step of this roadmap would close a loop
  // with it.
  var choices: Choices { Choices(roadmap.account.openable(from: from), from: from) }

  // The roadmap the step opens now, by the draft where the form holds one; a subtree the step owns is none of these.
  var current: String? {
    if let draft { return draft.roadmap }
    guard let opening = roadmap.shown?.step(step)?.opening, !opening.owned else { return nil }
    return opening.tree
  }

  // A roadmap chosen: the draft takes it, or the step opens it at once; either pops. The one it opens already pops alone,
  // and a write the room refuses stays, saying why: a limit as the band says it, any other refusal as a choice not saved.
  func choose(_ tree: String) {
    refused = nil
    if let draft {
      draft.roadmap = tree
      return dismiss()
    }
    guard tree != current else { return dismiss() }
    guard let row = roadmap.shown?.step(step) else { return }
    switch roadmap.attach(tree, to: row) {
    case .committed, .unchanged: dismiss()
    case .refused(.full): refused = RoadmapModel.Band.Says.refused(.full).words
    case .refused: refused = String(localized: "Your choice couldn’t be saved. Try again.")
    case .failed, .overtaken: break
    }
  }

  // None: the draft lets go of its roadmap, or the step is detached at once; either pops.
  func chooseNone() {
    if let draft {
      draft.roadmap = nil
      return dismiss()
    }
    if let row = roadmap.shown?.step(step) { roadmap.detach(row) }
    dismiss()
  }

  // A link pasted: one to a roadmap of the person's list, or one under it, chooses it, but one a step here would close a
  // loop with chooses nothing: the list clears its words, discloses that roadmap's row under the roadmaps above it, and says
  // why under the paste. Any other link is read through the engine, and one that names no roadmap is refused where it was
  // pasted.
  func paste(_ url: URL?) {
    let tree = url.flatMap { ClaimedLink($0, on: roadmap.root.links?.sources.site).address?.tree }
    pasted?.letGo()
    (pasted, refused) = (nil, nil)
    let choices = self.choices
    guard let tree, let found = choices.all.first(where: { $0.id.utf8.elementsEqual(tree.utf8) }) else {
      pasted = PastedRoadmap(tree, room: roadmap.root)
      return
    }
    roadmap.telemetry.event("roadmap_tree_attach", properties: ["step": "paste", "outcome": "own"])
    guard let loop = found.loop else { return choose(tree) }
    query = ""
    opened.formUnion(choices.above(tree).map { Array($0.utf8) })
    refused = loop.words
  }
}

extension AttachRoadmap {
  // The person's roadmaps a step may open as the list shows them (14.1 to 14.4), from the domain's read of them
  // (`RoadmapAccount.openable`): each top-level roadmap in the list's order, each holding the roadmaps under it, and each a
  // pointer from the roadmap the step stands in would close a loop with saying why.
  struct Choices {
    // Why a roadmap cannot be chosen, nearest first: it is the roadmap the step stands in, it holds that roadmap, or it
    // opens it.
    enum Loop {
      case this, holds, opens

      var words: String {
        switch self {
        case .this: String(localized: "This roadmap")
        case .holds: String(localized: "Holds this roadmap", comment: "Attach a Roadmap: a roadmap the step's own roadmap stands under, which it cannot open")
        case .opens: String(localized: "Opens this roadmap", comment: "Attach a Roadmap: a roadmap that leads to the step's own roadmap, which it cannot open")
        }
      }
    }

    // One roadmap of the list: its name over how far it is, why it cannot be chosen, and the roadmaps under it.
    struct Choice: Identifiable {
      let id: String
      let name: String
      let progress: String?
      let loop: Loop?
      let under: [Choice]
    }

    // The top-level roadmaps, and every roadmap the list holds in its order.
    let roots: [Choice]
    let all: [Choice]

    init(_ rows: [OpenableRoadmap], from: String) {
      let parents = Dictionary(rows.compactMap { row in row.parent.map { (Array(row.id.utf8), $0.tree) } }) { first, _ in first }
      let holders = Set(sequence(first: from) { parents[Array($0.utf8)] }.dropFirst().map { Array($0.utf8) })
      let children = Dictionary(grouping: rows.filter { $0.parent != nil }) { Array($0.parent!.tree.utf8) }
      func choice(_ row: OpenableRoadmap) -> Choice {
        let loop: Loop? = if !row.loops { nil } else if row.id.utf8.elementsEqual(from.utf8) { .this }
          else if holders.contains(Array(row.id.utf8)) { .holds } else { .opens }
        return Choice(id: row.id, name: ListedRoadmap.name(of: row.title), progress: row.counts?.progress, loop: loop,
                      under: (children[Array(row.id.utf8)] ?? []).map(choice))
      }
      func every(_ choices: [Choice]) -> [Choice] { choices.flatMap { [$0] + every($0.under) } }
      roots = rows.filter { $0.parent == nil }.map(choice)
      all = every(roots)
    }

    // Find (14.3): the roadmaps whose name holds the words, at every depth, each under the roadmaps above it and none of the
    // roadmaps under it that do not; a roadmap with no match in it or under it leaves. All of them where nothing is sought.
    func found(_ words: String) -> [Choice] {
      guard !words.isEmpty else { return roots }
      func kept(_ choice: Choice) -> Choice? {
        let under = choice.under.compactMap(kept)
        guard !under.isEmpty || choice.name.lowercased().contains(words) else { return nil }
        return Choice(id: choice.id, name: choice.name, progress: choice.progress, loop: choice.loop, under: under)
      }
      return roots.compactMap(kept)
    }

    // The roadmaps a roadmap of the list stands under, its top-level one first.
    func above(_ id: String) -> [String] {
      func way(_ choices: [Choice]) -> [String]? {
        for choice in choices {
          if choice.id.utf8.elementsEqual(id.utf8) { return [] }
          if let below = way(choice.under) { return [choice.id] + below }
        }
        return nil
      }
      return way(roots) ?? []
    }
  }

  // A roadmap's row (14.1, 14.2, 14.4): its name chooses it, and where roadmaps stand under it, the system's disclosure
  // holds them, indented under it, its chevron at the row's end. A roadmap that would close a loop is dimmed and says why,
  // its name choosing nothing, while its chevron still discloses the roadmaps under it. `opened` is none while words are
  // sought, and every row that holds a match stands disclosed.
  struct ChoiceRow: View {
    let choice: Choices.Choice
    let current: String?
    let opened: Binding<Set<[UInt8]>>?
    let choose: (String) -> Void

    var body: some View {
      if choice.under.isEmpty {
        label
      } else {
        DisclosureGroup(isExpanded: expanded) {
          ForEach(choice.under) { ChoiceRow(choice: $0, current: current, opened: opened, choose: choose) }
        } label: {
          label
        }.listRowInsets(insets)
      }
    }

    // A row's margins, a roadmap holding others as one holding none.
    var insets: EdgeInsets { EdgeInsets(top: 11, leading: RoomSpace.inset, bottom: 11, trailing: RoomSpace.inset) }

    var expanded: Binding<Bool> {
      guard let opened else { return .constant(true) }
      let id = Array(choice.id.utf8)
      return Binding(get: { opened.wrappedValue.contains(id) }, set: { open in
        if open { opened.wrappedValue.insert(id) } else { opened.wrappedValue.remove(id) }
      })
    }

    var label: some View {
      let dimmed = choice.loop != nil
      let checked = current.map { $0.utf8.elementsEqual(choice.id.utf8) } ?? false
      return Button { choose(choice.id) } label: {
        HStack(spacing: 12) {
          VStack(alignment: .leading, spacing: 2) {
            Text(choice.name).foregroundStyle(dimmed ? RoadmapPalette.inkFaint : RoadmapPalette.ink)
            if let progress = choice.progress { Text(progress).font(.footnote).foregroundStyle(dimmed ? RoadmapPalette.inkFaint : RoadmapPalette.inkDim) }
          }.frame(maxWidth: .infinity, alignment: .leading)
          if let loop = choice.loop { Text(loop.words).font(.footnote).foregroundStyle(RoadmapPalette.inkFaint) }
          if checked { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(RoadmapPalette.accent).accessibilityHidden(true) }
        }.contentShape(Rectangle())
      }.buttonStyle(.plain).disabled(dimmed).listRowInsets(insets)
        .accessibilityElement(children: .combine).accessibilityAddTraits(checked ? .isSelected : [])
        .accessibilityIdentifier("roadmap-attach-row")
    }
  }
}

// What a pasted link to someone else's roadmap comes to (Roadmap · iOS 07.7, 07.7b, 07.12a, 07.12b): its tree scope followed
// through the engine while the list stands, as a cover follows one, and its name once the phone's copy holds its meta;
// nothing the person can read where the engine answers the scope gone, or its first pull ends with no meta; and with no
// connection and no copy, that it needs one. Forking it first is the server's, so it needs a connection and a session the
// phone can send as: with neither it says so in the band, signed out it asks for the shell's sign-in and forks once that
// ends signed in. The copy arrives by sync and heads the person's roadmaps.
@Observable @MainActor
final class PastedRoadmap {
  enum State: Equatable {
    case reading, readable(String?), unreadable, needsConnection
  }

  // How long a copy a fork made is waited for before the list lets the fork go.
  static let arrivalWait = Duration.seconds(15)

  let tree: String?
  let room: RoadmapModel
  let sources: RoadmapCover.Sources?
  private(set) var state = State.reading
  // Fork Roadmap, where the link names a roadmap and the room can ask the server.
  let forking: RoadmapFork?
  // The copy a fork made, waited for until the person's list holds it.
  private(set) var copy: String?
  // A sign-in the fork asked for, which the list raises.
  var signingIn = false
  @ObservationIgnored var askedWith: SessionToken?
  @ObservationIgnored var view: RecordsView?
  @ObservationIgnored var followed = false
  @ObservationIgnored var told = false

  init(_ tree: String?, room: RoadmapModel) {
    self.tree = tree
    self.room = room
    let sources = room.links?.sources
    self.sources = sources
    forking = tree.flatMap { tree in sources.map { RoadmapFork(tree, mode: .attach, sources: $0, telemetry: room.telemetry) } }
    guard let tree, let sources else {
      settle(.unreadable)
      return
    }
    followed = true
    do {
      guard try sources.follow(ID<RoadmapEntry>(RecordID(tree)).tree) != .gone else {
        settle(.unreadable)
        return
      }
    } catch {
      room.telemetry.failure("roadmap_subscribe", kind: "unexpected")
    }
    read()
  }

  // The scope's meta as the phone's copy holds it, read again as the view changes, and as Windmill comes within reach or
  // out of it, until the read settles. A view the engine could not read from the phone's copy reports and waits for the
  // engine's retry, as one still loading does: it says nothing of the roadmap at the address. A view that cannot be made
  // reports and finds nothing the person can read.
  func read() {
    guard let tree, let sources, state == .reading || state == .needsConnection else { return }
    do {
      let view = try self.view ?? room.records(ID<RoadmapEntry>(RecordID(tree)).tree, RoadmapMeta.type)
      self.view = view
      switch view.state {
      case .loaded(let snapshot):
        if let meta = snapshot.records.first(where: { $0.id == RoadmapMeta.singleton.record }) {
          return settle(.readable((try? RoadmapMeta(Fields(meta)))?.title))
        }
        if snapshot.firstPullComplete { return settle(.unreadable) }
      case .failed: room.report(read: RoadmapModel.UnreadableView())
      case .loading: break
      }
      let waiting: State = sources.online() ? .reading : .needsConnection
      if state != waiting { state = waiting }
      withObservationTracking { _ = (view.state, sources.online()) } onChange: { [weak self] in
        Task { @MainActor [weak self] in self?.read() }
      }
    } catch {
      room.report(read: error)
      settle(.unreadable)
    }
  }

  // The read came to something the list shows, told once: one the person can read, or none.
  func settle(_ settled: State) {
    state = settled
    guard !told else { return }
    told = true
    let outcome = if case .readable = settled { "readable" } else { "unreadable" }
    room.telemetry.event("roadmap_tree_attach", properties: ["step": "paste", "outcome": outcome])
  }

  // What the Copied Link row's footer says, in the refusal's ink: no roadmap the person can read at the address, or no
  // connection to read one the phone holds no copy of.
  var refusal: String? {
    switch state {
    case .unreadable: String(localized: "No roadmap you can read is at that address.")
    case .needsConnection: String(localized: "Needs a connection")
    case .reading, .readable: nil
    }
  }

  // The band over Fork Roadmap once it was tapped with no connection, or the fork came to nothing.
  var forkLine: String? {
    switch forking?.state {
    case .offline: String(localized: "Forking needs a connection.")
    case .failed: String(localized: "Couldn’t fork this roadmap. Try again.")
    case .idle, .running, nil: nil
    }
  }

  // Fork Roadmap, or Sign In to Fork signed out (07.7, 07.12a, 07.12b): the list waits for the copy until the person's list
  // holds it, or for as long as a copy is waited for.
  func fork() {
    guard let forking, forking.state != .running, copy == nil else { return }
    room.telemetry.event("roadmap_tree_attach", properties: ["step": "fork"])
    forking.run { [self] answer in
      switch answer {
      case .copy(let made):
        copy = made
        listed(room.roadmaps.map(\.id))
        Task { [wait = room.wait] in
          guard (try? await wait(Self.arrivalWait)) != nil else { return }
          forking.settle()
        }
      case .signIn(let credential): ask(under: credential)
      case .nothing: break
      }
    }
  }

  func ask(under credential: SessionToken?) {
    (signingIn, askedWith) = (true, credential)
  }

  // The sign-in the fork asked for ended: a fresh session forks, and closed with none it ends the fork.
  func signInEnded() {
    guard signingIn else { return }
    signingIn = false
    guard let fresh = sources?.credential(), fresh != askedWith else { return }
    fork()
  }

  // The person's list as it now stands: the copy a fork made has arrived once it holds it.
  func listed(_ ids: [String]) {
    guard let copy, let forking, forking.state == .running, ids.contains(copy) else { return }
    forking.settle()
  }

  // The list went: what it followed is let go, so nothing of the roadmap is kept on the phone.
  func letGo() {
    guard followed, let tree, let sources else { return }
    followed = false
    do { try sources.letGo(ID<RoadmapEntry>(RecordID(tree)).tree) } catch { room.telemetry.failure("roadmap_subscribe", kind: "unexpected", properties: ["step": "close"]) }
  }
}

// Fork Roadmap at the attach list's foot (Roadmap · iOS 07.7, 07.12a, 07.12b), while a pasted link stands for a roadmap the
// person can only read: one glass button the width of the foot, *Sign In to Fork* signed out and a spinner while the
// server copies it. The shell's sign-in it asks for stands over the list, a sheet of its own.
struct ForkFirst: ViewModifier {
  let pasted: PastedRoadmap?
  let app: AppModel?

  func body(content: Content) -> some View {
    content.reachBand {
      if let pasted, case .readable = pasted.state, pasted.copy == nil || pasted.forking?.state == .running {
        VStack(spacing: 0) {
          if let line = pasted.forkLine {
            RoomTransient(message: line, room: .roadmap, type: .subheadline).accessibilityIdentifier("roadmap-attach-fork-band")
          }
          glass(Button { pasted.fork() } label: {
            Group {
              if pasted.forking?.state == .running { Label { Text("Forking…") } icon: { ProgressView() } }
              else if pasted.sources?.signedIn() == false { Text("Sign In to Fork") }
              else { Text("Fork Roadmap") }
            }.font(.body.weight(.semibold)).frame(maxWidth: .infinity)
          }).buttonBorderShape(.capsule).controlSize(.large).tint(RoadmapPalette.accent)
            .padding(.horizontal, RoomSpace.inset).padding(.vertical, 6)
            .accessibilityIdentifier("roadmap-attach-fork")
        }
      }
    }
    .onAppear { app?.roomSheetUp = true }
    .onDisappear { app?.roomSheetUp = false }
    .sheet(isPresented: Binding(get: { app?.sheet != nil }, set: { if !$0 { app?.cancelAuthentication(); app?.sheet = nil } }),
           onDismiss: { app?.dismissSheet() }) { if let app { AccountSheet(model: app) } }
    .onChange(of: pasted?.signingIn) { _, asked in if asked == true { app?.signIn(for: .fork) } }
    .onChange(of: app?.sheet == nil) { _, closed in if closed { pasted?.signInEnded() } }
  }

  @ViewBuilder func glass(_ button: some View) -> some View {
    if #available(iOS 26.0, *) { button.buttonStyle(.glass) }
    else { button.buttonStyle(.bordered) }
  }
}
