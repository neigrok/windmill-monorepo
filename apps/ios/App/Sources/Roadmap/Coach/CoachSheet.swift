import SwiftUI
import DomainKit
import RoadmapDomain
import SyncCore
import WindmillPlatform

// The conversation (Roadmap · iOS 11.5 to 11.8): a sheet at medium over the live room, which pulls up to large and is large
// while the keyboard is up; Close, Coach over the conversation's scope, and History and New Chat in one capsule; the thread,
// with each answer's steps as links, its line of what Coach read, and each direct write's receipt; the composer at its foot.
// History and What Coach Read are pushed inside it, with no composer.
struct CoachSheet: View {
  enum Page: Hashable {
    case history
    case read(ID<CoachMessage>)
  }

  @Bindable var coach: RoadmapCoach
  let roadmap: RoadmapModel
  @State private var path: [Page] = []
  @State private var detent = PresentationDetent.medium

  var body: some View {
    NavigationStack(path: $path) {
      CoachThreadView(coach: coach, roadmap: roadmap) { path.append(.read($0)) }
        .modifier(CoachSheetTitle(title: String(localized: "Coach"), subtitle: scope))
        .toolbar {
          // The bar's controls are neutral, as the boards draw them; the accent stays with the thread's links.
          ToolbarItem(placement: .cancellationAction) {
            SheetClose(word: "Close") { coach.sheet = false }.tint(RoadmapPalette.ink).accessibilityIdentifier("roadmap-coach-close")
          }
          ToolbarItemGroup(placement: .topBarTrailing) {
            Button("History", systemImage: "clock.arrow.circlepath") { path.append(.history) }.tint(RoadmapPalette.ink)
              .accessibilityIdentifier("roadmap-coach-history")
            Button("New Chat", systemImage: "square.and.pencil") { coach.newChat() }.tint(RoadmapPalette.ink)
              .accessibilityIdentifier("roadmap-coach-new-chat")
          }
        }
        .navigationDestination(for: Page.self) { page in
          switch page {
          case .history: CoachHistoryView(coach: coach, roadmap: roadmap) { path.removeAll() }
          case .read(let message): WhatCoachRead(coach: coach, roadmap: roadmap, message: message)
          }
        }
        // The room's band stands in the sheet's foot over the composer while the sheet is up.
        .roadmapFoot(roadmap, inSheet: true, holdsComposer: true) {
          CoachComposer(coach: coach).padding(.horizontal, CapsuleLayout.margin(isTyping: coach.focused)).padding(.vertical, 6)
        }
    }
    .tint(RoadmapPalette.accent)
    .presentationDetents([.medium, .large], selection: $detent)
    .presentationBackgroundInteraction(.enabled(upThrough: .medium))
    .onChange(of: coach.focused, initial: true) { _, focused in if focused { detent = .large } }
    // A send asks to turn Coach on over the sheet itself; the sheet gone, a review in its place included, takes the ask.
    .aiServicesAsk(coach.raisedAsk?.ask, services: coach.services) { ask, answer in coach.answered(ask, answer) }
    .onDisappear { coach.withdrawAsk() }
  }

  // The scope, written only here (11.5): what the conversation is about, the roadmap's name, About the step it started from,
  // or All roadmaps; and New Step, of a conversation an earlier version of the app began in its form.
  var scope: String {
    _ = coach.revision
    guard let treeId = coach.about?.treeId else { return String(localized: "All roadmaps") }
    if let step = coach.about?.step, let label = roadmap.label(of: step, in: treeId) {
      return String(localized: "About \(label)", comment: "The scope of a Coach conversation started from a step: the step's name")
    }
    guard coach.conversation?.form == .newStep else { return roadmap.title(of: treeId) }
    return CoachHistoryView.newStep(roadmap.title(of: treeId))
  }
}

// Coach over its subtitle: the system's own title and subtitle on iOS 26, and both in the principal slot before it.
struct CoachSheetTitle: ViewModifier {
  let title: String
  let subtitle: String

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      content.navigationTitle(title).navigationSubtitle(subtitle).navigationBarTitleDisplayMode(.inline)
    } else {
      content.navigationBarTitleDisplayMode(.inline).toolbar {
        ToolbarItem(placement: .principal) {
          VStack(spacing: 0) {
            Text(title).font(.headline)
            Text(subtitle).font(.caption).foregroundStyle(RoadmapPalette.inkDim)
          }
        }
      }
    }
  }
}

// The thread (11.5, 11.6, 11.6b, 11.6c): each question as a bubble, each answer as prose with its steps as links, the line of
// what Coach is doing while it works, and under a finished answer its receipts, what Coach read and its cards.
struct CoachThreadView: View {
  // What this room draws in the transcript itself.
  nonisolated enum Piece: Equatable, Identifiable, Sendable {
    case photo(CoachPicture)
    case receipt(id: String, words: String, undone: Bool)
    case elsewhere(ID<CoachMessage>)
    case ended(ID<CoachMessage>, CoachMessageState)
    case proposal(ID<CoachProposal>, revision: Int)

    var id: String {
      switch self {
      case .photo(let picture): "photo-\(picture.id)"
      case .receipt(let id, _, _): "receipt-\(id)"
      case .elsewhere(let message): "elsewhere-\(message)"
      case .ended(let message, _): "ended-\(message)"
      case .proposal(let proposal, _): "proposal-\(proposal)"
      }
    }
  }

  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let read: (ID<CoachMessage>) -> Void
  @State private var reader = TranscriptReader()

  var body: some View {
    let _ = coach.revision
    let conversation = coach.conversation
    let content = TranscriptContent(conversation: conversation?.thread.id.description ?? "", asked: asked(in: conversation), rows: rows(in: conversation))
    CoachTranscript(content: content, style: .roadmap, reader: reader, live: {
      coach.live.map { LiveAnswer(row: Self.answerRow($0.message), text: $0.text) }
    }, openReceipt: { footer in read(ID(RecordID(footer))) }, openLink: openLink) { piece in
      pieceView(piece).padding(.horizontal, RoomSpace.inset)
    }.background(RoadmapPalette.canvas)
  }

  // A step an answer names opens on its page; any other link is the system's.
  func openLink(_ url: URL) -> OpenURLAction.Result {
    guard url.scheme == "windmill-step", let step = url.host() else { return .systemAction }
    roadmap.openStep(step, from: coach)
    return .handled
  }

  // The question this phone's turn answers: its words, or its photo where it has none.
  func asked(in conversation: Conversation?) -> String? {
    guard let answer = conversation?.messages.first(where: { $0.id == coach.running?.turn.coach }), let question = Self.question(of: answer, in: conversation) else {
      return nil
    }
    return question.text.isEmpty ? question.pictures.first.map { Piece.photo($0).id } : question.id.description
  }

  func rows(in conversation: Conversation?) -> [TranscriptRow<Piece>] {
    guard let conversation else { return [] }
    let links = links(treeId: conversation.thread.treeId)
    return conversation.messages.flatMap { $0.isCoach ? answer($0, in: conversation, links: links) : question($0) }
  }

  // A question as its bubble, with its photo over it (11.16c).
  func question(_ message: CoachMessage) -> [TranscriptRow<Piece>] {
    let photos = message.pictures.map { TranscriptRow.lead(Piece.photo($0)) }
    return message.text.isEmpty ? photos : photos + [.question(id: message.id.description, text: message.text)]
  }

  func answer(_ message: CoachMessage, in conversation: Conversation, links: AnswerLinks) -> [TranscriptRow<Piece>] {
    let text = message.text
    let running = coach.running?.turn.coach == message.id ? coach.running : nil
    let undone = Set(conversation.fates.filter { $0.messageId == message.id && $0.fate == "undone" }.map(\.receipt))
    var rows: [TranscriptRow<Piece>] = []

    // An answer in words says what Coach read for it, the photo first where its question carried one (11.16c); a direct
    // write's answer is its receipt alone (11.6c). The footer goes by the answer's id, which its receipt opens.
    rows.append(.answer(id: Self.answerRow(message.id), text: text, growing: running != nil, links: links))
    if let running {
      rows.append(.footer(id: message.id.description, .working(running.line)))
    } else if !text.isEmpty, message.state != .running {
      let line = Self.readLine(message.calls, photo: Self.question(of: message, in: conversation)?.pictures.isEmpty == false)
      let receipt = line.map { AnswerFooter.Receipt(words: $0, symbol: "doc.text", opens: true) }
      rows.append(.footer(id: message.id.description, .done(copies: text, receipt: receipt)))
    }

    // Each receipt in its place, the index its fate names; one in a shape this build does not read is drawn as nothing.
    for (index, held) in (message.receipts ?? []).enumerated() {
      guard let receipt = held.receipt else { continue }
      let words = CoachReceiptLine.words(receipt, undone: undone.contains(index))
      rows.append(.piece(.receipt(id: "\(message.id)-\(index)", words: words, undone: undone.contains(index))))
    }

    if message.state == .running, running == nil { rows.append(.piece(.elsewhere(message.id))) }

    // Each proposal the answer minted, as its card (11.9).
    let proposals = conversation.proposals(of: message.id).compactMap { coach.proposal($0) }
    rows += proposals.map { .piece(.proposal($0.record.id, revision: coach.revision)) }

    // An answer that ended with nothing to show for it says how it ended, one an earlier version of the app left running in
    // its New step form among them; the last one's notice says it over the composer while it stands there.
    let isSilent = text.isEmpty && proposals.isEmpty && message.receipts?.isEmpty != false
    let isNoticed = coach.notice != nil && message.id == conversation.messages.last?.id
    if message.state != .running, isSilent, !isNoticed { rows.append(.piece(.ended(message.id, message.state))) }
    return rows
  }

  static func answerRow(_ message: ID<CoachMessage>) -> String { "answer-\(message)" }

  @ViewBuilder func pieceView(_ piece: Piece) -> some View {
    switch piece {
    case .photo(let picture): photo(picture)
    case .receipt(_, let words, let undone):
      note(words, symbol: undone ? "arrow.counterclockwise" : "checkmark").accessibilityIdentifier("roadmap-coach-receipt")
    case .elsewhere: Text("Answering on another device…").font(.footnote).foregroundStyle(RoadmapPalette.inkDim)
    case .ended(_, let state): Text(Self.ending(state)).font(.footnote).foregroundStyle(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-coach-ended")
    case .proposal(let id, _):
      if let shown = coach.conversation?.proposals.first(where: { $0.proposal.id == id }), let proposal = coach.proposal(shown) {
        CoachProposalCard(coach: coach, proposal: proposal)
      }
    }
  }

  func note(_ words: String, symbol: String) -> some View {
    Label(words, systemImage: symbol).font(.footnote).foregroundStyle(RoadmapPalette.inkDim).frame(maxWidth: .infinity, alignment: .leading)
  }

  // The photo this phone keeps, or a square saying it is not on this phone.
  func photo(_ picture: CoachPicture) -> some View {
    Group {
      if let image = coach.image(picture) {
        Image(uiImage: image).resizable().scaledToFill()
      } else {
        Image(systemName: "photo").foregroundStyle(RoadmapPalette.inkDim).frame(maxWidth: .infinity, maxHeight: .infinity).background(RoadmapPalette.raised)
          .accessibilityLabel(Text("Photo unavailable"))
      }
    }
    .frame(width: 132, height: 132).clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous)).frame(maxWidth: .infinity, alignment: .trailing)
    .accessibilityIdentifier("roadmap-coach-question-photo")
  }

  // How an answer with nothing else to show ended, in gym Coach's words.
  static func ending(_ state: CoachMessageState) -> String {
    switch state {
    case .stopped: String(localized: "Stopped.")
    case .declined: String(localized: "Coach declined to answer this.")
    case .completed, .failed, .interrupted, .running: String(localized: "Coach couldn’t finish. Ask again.")
    }
  }

  // The question an answer answers: the person's message said before it.
  static func question(of answer: CoachMessage, in conversation: Conversation?) -> CoachMessage? {
    guard let messages = conversation?.messages, let at = messages.firstIndex(where: { $0.id == answer.id }) else { return nil }
    return messages[..<at].last { !$0.isCoach }
  }

  // The line under an answer (11.5): what Coach was told and read, which opens What Coach Read, the photo first where its
  // question carried one (11.16c).
  static func readLine(_ calls: [CoachCall]?, photo: Bool = false) -> String? {
    guard let context = calls?.first(where: { $0.ability == CoachCall.context }), context.outcome == "ok" else { return nil }
    let steps = context.steps ?? 0
    if photo && context.treeId != nil {
      return String(localized: "Read the photo · your roadmap · \(steps) steps", locale: .app, comment: "Under a Coach answer to a photo: the photo, and how many steps Coach read")
    }
    if context.treeId == nil { return String(localized: "Read your roadmaps · \(steps)", locale: .app, comment: "Under a Coach answer: how many roadmaps Coach read") }
    return String(localized: "Read your roadmap · \(steps) steps", locale: .app, comment: "Under a Coach answer: how many steps Coach read")
  }

  // Each step of the conversation's roadmap an answer names is a link to the step's page (11.5).
  func links(treeId: String?) -> AnswerLinks {
    guard let treeId else { return .none }
    return AnswerLinks(roadmap.steps(of: treeId).compactMap { step in
      URL(string: "windmill-step://\(step.id)").map { AnswerLinks.Target(name: step.label, url: $0) }
    })
  }
}

// History (11.7): one list of every conversation, the open roadmap's first, each tagged with its roadmap, All roadmaps or the
// step it is about, with the proposal it minted, and its day by the phone's clock; the title menu filters by roadmap, and a
// swipe deletes, which asks once on the row and is final. No composer.
struct CoachHistoryView: View {
  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let opened: () -> Void
  @State private var only: String?
  // The conversation whose delete is asked.
  @State private var asked: ID<CoachThread>?

  var body: some View {
    let _ = coach.revision
    let history = coach.history()
    let now = coach.now()
    let keep = { (row: CoachHistory.Row) in only == nil || row.thread.treeId == only }
    List {
      Section { ForEach((history?.current ?? []).filter(keep)) { line($0, now: now) } }
      let other = (history?.other ?? []).filter(keep)
      if !other.isEmpty { Section("Other conversations") { ForEach(other) { line($0, now: now) } } }
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(RoadmapPalette.canvas)
      .navigationTitle("History").navigationBarTitleDisplayMode(.inline)
      .toolbarTitleMenu {
        Picker("Roadmap", selection: $only) {
          Text("Every roadmap").tag(String?.none)
          ForEach(roadmap.roadmaps, id: \.id) { listed in Text(listed.name).tag(Optional(listed.id)) }
        }
      }
      .roadmapFoot(roadmap, inSheet: true) {}
  }

  // A row opens its conversation in the sheet, a chevron at its trailing end as a row that opens one shows.
  func line(_ row: CoachHistory.Row, now: Instant?) -> some View {
    Button {
      coach.show(row.thread.id)
      opened()
    } label: {
      HStack {
        LabeledContent {
          Text(row.at.map { Self.day($0, now: now) } ?? "")
        } label: {
          Text(row.thread.title).foregroundStyle(RoadmapPalette.ink).lineLimit(1)
          Text(tag(row)).font(.caption).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1)
        }
        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkFaint)
      }
    }.listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-coach-history-row")
      .swipeActions(edge: .trailing) {
        Button("Delete", role: .destructive) { asked = row.thread.id }
      }
      .confirmationDialog("Delete this conversation?", isPresented: Binding(get: { asked == row.thread.id }, set: { if !$0 { asked = nil } }),
                          titleVisibility: .visible) {
        Button("Delete conversation", role: .destructive) { coach.delete(row.thread.id) }
      } message: {
        Text("You can’t undo this.")
      }
  }

  // A row's tag: what the conversation is about, New Step where an earlier version of the app began it in its form, and the proposal it minted, its
  // changes counted and its state where it is not pending; one out of date by its state alone, as 11.7 draws it, since
  // nothing of it can be applied.
  func tag(_ row: CoachHistory.Row) -> String {
    let about: String
    if let treeId = row.thread.treeId, let step = row.thread.stepId, let label = roadmap.label(of: step, in: treeId) {
      about = String(localized: "About \(label)", comment: "The scope of a Coach conversation started from a step: the step's name")
    } else if let treeId = row.thread.treeId, row.form == .newStep {
      about = Self.newStep(roadmap.title(of: treeId))
    } else if let treeId = row.thread.treeId {
      about = roadmap.title(of: treeId)
    } else {
      about = String(localized: "All roadmaps")
    }
    guard let proposal = row.proposal else { return about }
    if proposal.state == .stale { return [about, String(localized: "Out of date")].joined(separator: " · ") }
    var parts = [about, String(localized: "\(proposal.changes) changes", locale: .app, comment: "A History row: how many changes the conversation's proposal holds")]
    switch proposal.state {
    case .applied: parts.append(proposal.undone ? String(localized: "Undone") : String(localized: "Applied"))
    case .rejected: parts.append(String(localized: "Rejected"))
    case .stale: break
    case .replaced: parts.append(String(localized: "Replaced"))
    case .pending: break
    }
    return parts.joined(separator: " · ")
  }

  // A conversation an earlier version of the app began in its New step form: its roadmap's name, and the form's.
  static func newStep(_ roadmap: String) -> String {
    String(localized: "\(roadmap) · New Step", comment: "The scope of a Coach conversation asked from the New step form: the roadmap's name")
  }

  // A conversation's day by the phone's clock: Today, Yesterday, or the day and month.
  static func day(_ at: Instant, now: Instant?) -> String {
    let date = Date(timeIntervalSince1970: Double(at.ms) / 1_000)
    let today = now.map { Date(timeIntervalSince1970: Double($0.ms) / 1_000) } ?? .now
    if Calendar.current.isDate(date, inSameDayAs: today) { return String(localized: "Today") }
    if let yesterday = Calendar.current.date(byAdding: .day, value: -1, to: today), Calendar.current.isDate(date, inSameDayAs: yesterday) {
      return String(localized: "Yesterday")
    }
    return date.formatted(.app().day().month(.abbreviated))
  }
}

// What Coach Read (11.8): one row per thing Coach used for that answer, in order, a step read twice once, each saying only
// what its record holds; a step the copy no longer holds is left out, and no id is ever shown.
struct WhatCoachRead: View {
  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let message: ID<CoachMessage>

  var body: some View {
    let _ = coach.revision
    let calls = coach.conversation?.messages.first { $0.id == message }?.calls ?? []
    List {
      Section {
        ForEach(Array(rows(calls).enumerated()), id: \.offset) { _, row in
          LabeledContent {
            EmptyView()
          } label: {
            Text(row.title).foregroundStyle(RoadmapPalette.ink)
            Text(row.detail).font(.caption).foregroundStyle(RoadmapPalette.inkDim)
          }.listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-coach-read-row")
        }
      } footer: { Text("A step read twice counts once.") }
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(RoadmapPalette.canvas)
      .navigationTitle("What Coach Read").navigationBarTitleDisplayMode(.inline)
  }

  func rows(_ calls: [CoachCall]) -> [(title: String, detail: String)] {
    var seen = Set<String>()
    return calls.filter { $0.outcome == "ok" }.flatMap { call -> [(title: String, detail: String)] in
      let treeId = call.treeId ?? ""
      switch call.ability {
      case CoachCall.context where call.treeId == nil, "list_trees":
        return [(String(localized: "Your roadmaps"), String(localized: "\(call.steps ?? 0) roadmaps", locale: .app, comment: "What Coach Read: how many roadmaps"))]
      case CoachCall.context, "get_tree":
        guard let done = call.done else {
          return [(roadmap.title(of: treeId), String(localized: "\(call.steps ?? 0) steps", locale: .app, comment: "What Coach Read: a roadmap's steps, where the read kept no count of the done ones"))]
        }
        return [(roadmap.title(of: treeId), String(localized: "\(call.steps ?? 0) steps · \(done) done", locale: .app, comment: "What Coach Read: a roadmap's steps, and how many are done"))]
      case "get_progress":
        return [(String(localized: "Your progress"), String(localized: "\(call.steps ?? 0) steps done", locale: .app, comment: "What Coach Read: how many steps the person has done"))]
      case "find_nodes":
        return [(String(localized: "A search of your roadmap"), String(localized: "\(call.steps ?? 0) steps found", locale: .app, comment: "What Coach Read: how many steps a search found"))]
      case "get_diagnostics":
        return [(String(localized: "Problems in your roadmap"), String(localized: "Loops, missing links and smells"))]
      case "get_nodes":
        return (call.nodeIds ?? []).filter { seen.insert($0).inserted }.compactMap { id in
          roadmap.label(of: id, in: treeId).map { ($0, Self.fields(call.fields)) }
        }
      default: return []
      }
    }
  }

  // What Coach asked of a step it read: its fields in words, its line where it asked for none.
  static func fields(_ fields: [String]?) -> String {
    guard let fields, !fields.isEmpty else { return String(localized: "Its line on the Board") }
    let named: [String: String] = ["description": String(localized: "Description"), "links": String(localized: "Links"),
                                   "subtasks": String(localized: "Subtasks"), "prerequisites": String(localized: "What it needs"),
                                   "opens": String(localized: "What it opens")]
    let words = fields.compactMap { named[$0] }
    return words.isEmpty ? String(localized: "Its line on the Board") : words.joined(separator: " · ")
  }
}

// Coach's sheet over the room, while a conversation or a review is open (11.5, 11.10).
struct CoachSheets: ViewModifier {
  let roadmap: RoadmapModel
  let app: AppModel

  func body(content: Content) -> some View {
    if let coach = roadmap.coach {
      // One sheet: the conversation, or the review in its place, which gives way to it again on Apply, Reject or Close.
      content
        .sheet(isPresented: Binding(get: { coach.sheet || coach.reviewing != nil }, set: { shown in
          guard !shown else { return }
          (coach.sheet, coach.reviewing) = (false, nil)
        })) {
          Group {
            if coach.reviewing != nil {
              CoachReviewSheet(coach: coach, roadmap: roadmap).presentationDetents([.large])
            } else {
              CoachSheet(coach: coach, roadmap: roadmap)
            }
          }.environment(app)
        }
    } else {
      content
    }
  }
}

// What Coach's screens read of the person's roadmaps from the room's last read of the copy.
extension RoadmapModel {
  // A roadmap's name as the room's list shows it.
  func title(of treeId: String) -> String {
    roadmaps.first { $0.id == treeId }?.name ?? ListedRoadmap.name(of: account.location(of: treeId).title)
  }

  // The steps a roadmap shows, each by its name.
  func steps(of treeId: String) -> [(id: String, label: String)] {
    (account.trees.first { $0.id == treeId }?.nodes ?? []).filter(\.present).map { ($0.id, $0.label) }
  }

  func label(of step: String, in treeId: String) -> String? {
    account.trees.first { $0.id == treeId }?.nodes.first { $0.id == step }?.label
  }

  // A step an answer names opens on its page in the room, under the sheet, which settles at medium.
  func openStep(_ step: String, from coach: RoadmapCoach) {
    guard let open = shown, open.step(step) != nil else { return }
    path = [.step(step, by: .link)]
  }
}
