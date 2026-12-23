import SwiftUI
import DomainKit
import RoadmapDomain
import SyncCore
import WindmillPlatform

// A chat's page (Roadmap · iOS F.11 to F.15, 11.5 to 11.8) on the room's stack: Coach over what the chat is about, with
// History and New Chat; the thread, with each answer's steps as links, its line of what Coach read, and each direct write's
// receipt; the composer at its foot. The keyboard comes with the page where the person came to ask, and stays down where
// they came to read, at the answer. The page grows out of the foot it was opened from and goes back into it.
struct RoadmapCoachPage: View {
  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let chat: RoadmapCoach.Chat
  @State private var reader = TranscriptReader()
  @FocusState private var typing: Bool

  var body: some View {
    CoachThreadView(coach: coach, roadmap: roadmap, chat: chat, reader: reader)
      .navigationBarTitleDisplayMode(.inline).roomTitle(String(localized: "Coach"), subtitle: subtitle)
      .toolbar {
        ToolbarItemGroup(placement: .topBarTrailing) {
          Button("History", systemImage: "clock.arrow.circlepath") { roadmap.path.append(.coachHistory) }.accessibilityIdentifier("roadmap-coach-history")
          Button("New Chat", systemImage: "square.and.pencil") {
            chat.thread = nil
            typing = true
          }.accessibilityIdentifier("roadmap-coach-new-chat")
        }
      }.roomBar(.roadmap)
      .roadmapFoot(roadmap, typing: typing, holdsComposer: true) {
        CoachComposer(coach: coach, chat: chat, step: step, typing: $typing)
          .padding(.horizontal, CapsuleLayout.margin(isTyping: typing)).padding(.vertical, 6)
      }
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      // A send asks to turn Coach on over its own chat; the chat gone takes the ask.
      .aiServicesAsk(coach.raisedAsk.flatMap { $0.chat === chat ? $0.ask : nil }, services: coach.services) { ask, answer in coach.answered(ask, answer) }
      .onDisappear { coach.withdrawAsk() }
      .onAppear(perform: open)
  }

  // The keyboard for a person who came to ask, and the answer for one who came to read. Back from a screen pushed over it, the
  // page is as it was left. The focus is set as the page appears: on iOS 18 `defaultFocus` brings no keyboard through the zoom.
  func open() {
    guard let purpose = chat.opened else { return }
    chat.opened = nil
    typing = purpose == .ask
    guard purpose == .read, let answer = coach.conversation(in: chat)?.messages.last, answer.isCoach, answer.state != .running, !answer.text.isEmpty else { return }
    reader.reveal(CoachThreadView.answerRow(answer.id))
  }

  // The name of the step the chat is about, while its roadmap holds it.
  var step: String? {
    guard let treeId = chat.about.treeId, let step = chat.about.step else { return nil }
    return roadmap.label(of: step, in: treeId)
  }

  // What the chat is about, written only here (F.11, F.14): the step's name, the roadmap's, or All roadmaps; and New Step,
  // of a conversation an earlier version of the app began in its form.
  var subtitle: String {
    _ = coach.revision
    guard let treeId = chat.about.treeId else { return String(localized: "All roadmaps") }
    if let step { return step }
    guard coach.conversation(in: chat)?.form == .newStep else { return roadmap.title(of: treeId) }
    return CoachHistoryView.newStep(roadmap.title(of: treeId))
  }
}

// The thread (11.5, 11.6, 11.6b, 11.6c): each question as a bubble, each answer as prose with its steps as links, the line of
// what Coach is doing while it works, and under a finished answer its receipts, what Coach read and its cards.
struct CoachThreadView: View {
  // What this room draws in the transcript itself.
  nonisolated enum Piece: Equatable, Identifiable, Sendable {
    case photo(CoachPicture)
    // A direct write's line, which opens its step where the room holds it.
    case receipt(id: String, words: String, undone: Bool, opens: String?)
    case elsewhere(ID<CoachMessage>)
    case ended(ID<CoachMessage>, CoachMessageState)
    case proposal(ID<CoachProposal>, revision: Int)

    var id: String {
      switch self {
      case .photo(let picture): "photo-\(picture.id)"
      case .receipt(let id, _, _, _): "receipt-\(id)"
      case .elsewhere(let message): "elsewhere-\(message)"
      case .ended(let message, _): "ended-\(message)"
      case .proposal(let proposal, _): "proposal-\(proposal)"
      }
    }
  }

  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let chat: RoadmapCoach.Chat
  let reader: TranscriptReader

  var body: some View {
    let _ = coach.revision
    let conversation = coach.conversation(in: chat)
    let content = TranscriptContent(conversation: conversation?.thread.id.description ?? "", asked: asked(in: conversation), rows: rows(in: conversation))
    CoachTranscript(content: content, style: .roadmap, reader: reader, live: {
      coach.live.map { LiveAnswer(row: Self.answerRow($0.message), text: $0.text) }
    }, openReceipt: { footer in roadmap.path.append(.coachRead(ID(RecordID(footer)))) }, openLink: openLink) { piece in
      pieceView(piece).padding(.horizontal, RoomSpace.inset)
    }
  }

  // A step an answer names opens on its page; any other link is the system's.
  func openLink(_ url: URL) -> OpenURLAction.Result {
    guard url.scheme == "windmill-step", let step = url.host() else { return .systemAction }
    roadmap.go(to: .step(step, by: .link))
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
      let step = receipt.treeId == roadmap.standing ? roadmap.shown?.step(receipt.nodeId)?.id : nil
      rows.append(.piece(.receipt(id: "\(message.id)-\(index)", words: words, undone: undone.contains(index), opens: step)))
    }

    if message.state == .running, running == nil { rows.append(.piece(.elsewhere(message.id))) }

    // Each proposal the answer minted, as its card (11.9).
    let proposals = conversation.proposals(of: message.id).compactMap { coach.proposal($0) }
    rows += proposals.map { .piece(.proposal($0.record.id, revision: coach.revision)) }

    // An answer that ended with nothing to show for it says how it ended, one an earlier version of the app left running in
    // its New step form among them; the last one's notice says it over the composer while it stands there.
    let isSilent = text.isEmpty && proposals.isEmpty && message.receipts?.isEmpty != false
    let isNoticed = chat.notice != nil && message.id == conversation.messages.last?.id
    if message.state != .running, isSilent, !isNoticed { rows.append(.piece(.ended(message.id, message.state))) }
    return rows
  }

  static func answerRow(_ message: ID<CoachMessage>) -> String { "answer-\(message)" }

  @ViewBuilder func pieceView(_ piece: Piece) -> some View {
    switch piece {
    case .photo(let picture): photo(picture)
    case .receipt(_, let words, let undone, let step):
      Group {
        if let step { Button { roadmap.go(to: .step(step, by: .link)) } label: { receipt(words, undone: undone, opens: true) }.buttonStyle(.plain) }
        else { receipt(words, undone: undone, opens: false) }
      }.accessibilityIdentifier("roadmap-coach-receipt")
    case .elsewhere: Text("Answering on another device…").font(.footnote).foregroundStyle(RoadmapPalette.inkDim)
    case .ended(_, let state): Text(Self.ending(state)).font(.footnote).foregroundStyle(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-coach-ended")
    case .proposal(let id, _):
      if let shown = coach.conversation(in: chat)?.proposals.first(where: { $0.proposal.id == id }), let proposal = coach.proposal(shown) {
        CoachProposalCard(coach: coach, proposal: proposal)
      }
    }
  }

  // What a direct write did (F.15), with a chevron where a tap opens its step.
  func receipt(_ words: String, undone: Bool, opens: Bool) -> some View {
    HStack(spacing: 10) {
      Image(systemName: undone ? "arrow.counterclockwise" : "checkmark.circle").foregroundStyle(undone ? RoadmapPalette.inkDim : RoadmapPalette.accent)
        .accessibilityHidden(true)
      Text(words).font(.subheadline.weight(.medium)).foregroundStyle(undone ? RoadmapPalette.inkDim : RoadmapPalette.ink)
      if opens { DoorChevron(room: .roadmap) }
    }.frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading).contentShape(Rectangle())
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

  // The line under an answer (11.5): what Coach read for it, which opens What Coach Read, the photo first where its question
  // carried one (11.16c); none where it read nothing. It counts each roadmap and each step once, and says no number where
  // Coach read of a roadmap none of its steps. A conversation from before Coach read for itself says what its turn was told.
  static func readLine(_ calls: [CoachCall]?, photo: Bool = false) -> String? {
    let ok = (calls ?? []).filter { $0.outcome == "ok" }
    let told = ok.filter { $0.ability == CoachCall.context }
    let reads = told.isEmpty ? ok.filter { Catalog.roadmap.ability(named: $0.ability)?.kind == .read } : told
    guard !reads.isEmpty else { return nil }

    let named = Set(reads.compactMap(\.treeId))
    let listed = reads.filter { $0.treeId == nil }
    if !listed.isEmpty || named.count > 1 {
      let roadmaps = listed.isEmpty ? named.count : listed.reduce(0) { $0 + ($1.steps ?? 0) }
      return String(localized: "Read your roadmaps · \(roadmaps)", locale: .app, comment: "Under a Coach answer: how many roadmaps Coach read")
    }

    let steps = reads.reduce(0) { $0 + (($1.ability == CoachCall.context ? $1.steps : $1.fresh) ?? 0) }
    switch (photo, steps) {
    case (true, 0): return String(localized: "Read the photo · your roadmap", comment: "Under a Coach answer to a photo: Coach read the photo, and of the roadmap no step")
    case (true, _): return String(localized: "Read the photo · your roadmap · \(steps) steps", locale: .app, comment: "Under a Coach answer to a photo: the photo, and how many steps Coach read")
    case (false, 0): return String(localized: "Read your roadmap", comment: "Under a Coach answer: Coach read of the roadmap something other than its steps, such as the progress in it")
    case (false, _): return String(localized: "Read your roadmap · \(steps) steps", locale: .app, comment: "Under a Coach answer: how many steps Coach read")
    }
  }

  // Each step an answer names is a link to the step's page (11.5), where the page stands in the room of the roadmap the
  // conversation is about.
  func links(treeId: String?) -> AnswerLinks {
    guard let treeId, treeId == roadmap.standing else { return .none }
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
  @State private var only: String?
  // The conversation whose delete is asked.
  @State private var asked: ID<CoachThread>?

  var body: some View {
    let _ = coach.revision
    let history = coach.history(under: roadmap.standing)
    let now = coach.now()
    let keep = { (row: CoachHistory.Row) in only == nil || row.thread.treeId == only }
    List {
      Section { ForEach((history?.current ?? []).filter(keep)) { line($0, now: now) } }
      let other = (history?.other ?? []).filter(keep)
      if !other.isEmpty { Section("Other conversations") { ForEach(other) { line($0, now: now) } } }
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background { RoadmapPalette.canvas.ignoresSafeArea() }
      .navigationTitle("History").navigationBarTitleDisplayMode(.inline)
      .toolbarTitleMenu {
        Picker("Roadmap", selection: $only) {
          Text("Every roadmap").tag(String?.none)
          ForEach(roadmap.roadmaps, id: \.id) { listed in Text(listed.name).tag(Optional(listed.id)) }
        }
      }
      .roadmapFoot(roadmap) {}
  }

  // A row opens its conversation in its chat, a chevron at its trailing end as a row that opens one shows.
  func line(_ row: CoachHistory.Row, now: Instant?) -> some View {
    Button { coach.show(row.thread, in: roadmap) } label: {
      HStack(spacing: 12) {
        LabeledContent {
          Text(row.at.map { Self.day($0, now: now) } ?? "").foregroundStyle(RoadmapPalette.inkDim)
        } label: {
          Text(row.thread.title).foregroundStyle(RoadmapPalette.ink).lineLimit(1)
          Text(tag(row)).font(.caption).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1)
        }
        DoorChevron(room: .roadmap)
      }
    }.listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-coach-history-row")
      .swipeActions(edge: .trailing) {
        // The conversation Coach is answering in stays until it has.
        if coach.running?.turn.thread != row.thread.id { Button("Delete", role: .destructive) { asked = row.thread.id } }
      }
      .confirmationDialog("Delete this conversation?", isPresented: Binding(get: { asked == row.thread.id }, set: { if !$0 { asked = nil } }),
                          titleVisibility: .visible) {
        Button("Delete Conversation", role: .destructive) { coach.delete(row.thread.id) }
      } message: {
        Text(Self.deleteMessage(row.proposal))
      }
  }

  // What the question says goes with the conversation (F.30): the changes of its proposal, while they wait for an answer.
  static func deleteMessage(_ proposal: CoachHistory.Row.Proposal?) -> String {
    let final = String(localized: "You can’t undo this.")
    guard let proposal, proposal.state == .pending else { return final }
    return "\(DeleteQuestion.goes(ProposalWords.count(proposal.changes), count: proposal.changes)) \(final)"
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

// What Coach Read (11.8): one row per thing Coach used for that answer, in order, a step read twice once and the pages of one
// roadmap as one row, each saying only what its record holds; a step the copy no longer holds is left out, and no id is ever
// shown.
struct WhatCoachRead: View {
  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  let message: ID<CoachMessage>

  var body: some View {
    let _ = coach.revision
    let calls = coach.calls(of: message)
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
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background { RoadmapPalette.canvas.ignoresSafeArea() }
      .navigationTitle("What Coach Read").navigationBarTitleDisplayMode(.inline)
  }

  // A roadmap is one row however often it was read: one that comes whole, as its last read gave it; one that opened without
  // its steps, by the pages of them read since.
  func rows(_ calls: [CoachCall]) -> [(title: String, detail: String)] {
    var seen = Set<String>()
    return calls.filter { $0.outcome == "ok" }.flatMap { call -> [(title: String, detail: String)] in
      let treeId = call.treeId ?? ""
      switch call.ability {
      case CoachCall.context where call.treeId == nil, "list_trees":
        return [(String(localized: "Your roadmaps"), String(localized: "\(call.steps ?? 0) roadmaps", locale: .app, comment: "What Coach Read: how many roadmaps"))]
      case CoachCall.context,
           "get_tree" where call.fresh == nil:
        return [(roadmap.title(of: treeId), Self.steps(call.steps ?? 0, done: call.done))]
      case "get_tree":
        guard seen.insert(treeId).inserted else { return [] }
        let answers = calls.filter { $0.ability == call.ability && $0.treeId == call.treeId && $0.outcome == "ok" }
        let pages = answers.contains { $0.steps == 0 } ? answers.filter { $0.steps != 0 } : answers.suffix(1)
        let done = pages.contains { $0.done == nil } ? nil : pages.reduce(0) { $0 + ($1.done ?? 0) }
        return [(roadmap.title(of: treeId), Self.steps(pages.reduce(0) { $0 + ($1.steps ?? 0) }, done: done))]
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

  // What Coach read of a roadmap: its steps, and how many are done where the read says; where it read none of them, what opens
  // the roadmap.
  static func steps(_ steps: Int, done: Int?) -> String {
    guard steps > 0 else { return String(localized: "Its guides and kinds", comment: "What Coach Read: of a large roadmap, what opens it, its guides and its kinds, and none of its steps") }
    guard let done else {
      return String(localized: "\(steps) steps", locale: .app, comment: "What Coach Read: a roadmap's steps, where the read kept no count of the done ones")
    }
    return String(localized: "\(steps) steps · \(done) done", locale: .app, comment: "What Coach Read: a roadmap's steps, and how many are done")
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
}
