import SwiftUI
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncSchema

// Set Aside (Roadmap on the sync engine §6; Roadmap · iOS 10.5a to 10.5c): the one list of the person's changes the phone
// could not land, a change to a roadmap deleted elsewhere above all, read from roadmap's notices through the domain
// (`CannotLand`). Each change is named and its words kept: a step's, a kind's, a subtask's or a link's name and every word
// written, a note's text under its step's name. A change that holds no word of the person's, a mark, a pointer or a link
// between steps, is not listed, as the web lists none. What the person was writing of a step, and had not confirmed as its
// step or its roadmap went elsewhere, stands among them (`StepDraft.lost`). The list groups the changes by roadmap and
// reason, the reason said once as the group's footer, and each stays on the phone until the person copies it out or
// discards it.
struct SetAside: Equatable {
  // What a change was made to, by the record type its subject is: the field that names it, and every field the person
  // writes words in, in reading order.
  enum Subject {
    case step, kind, roadmap, subtask, link, note

    static let types: [String: (subject: Subject, name: String?, words: [String])] = [
      RoadmapStep.type: (.step, "label", ["label", "description"]),
      RoadmapKind.type: (.kind, "label", ["label", "description"]),
      RoadmapMeta.type: (.roadmap, "title", ["title", "guide"]),
      Subtask.type: (.subtask, "label", ["label"]),
      WorkspaceLink.type: (.link, "title", ["title", "url"]),
      StepNote.type: (.note, nil, ["text"]),
    ]
  }

  struct Change: Identifiable, Equatable {
    // What Discard lets go: the engine's notice, or the draft the phone keeps of a step.
    enum Source: Equatable {
      case notice, draft(of: ID<RoadmapStep>)
    }

    let id: String
    var source = Source.notice
    let roadmap: String
    let reason: CannotLand.Reason
    let title: String
    // What the change did, the row's second line.
    let line: String
    // Every word the person wrote, which Copy takes.
    let text: String
  }

  struct Group: Identifiable, Equatable {
    let roadmap: String
    // The roadmap's name as the room last read it; none for one it never read.
    let name: String?
    let reason: CannotLand.Reason
    var changes: [Change]

    var id: String { roadmap + "\n" + reason.rawValue }
  }

  let groups: [Group]

  init(groups: [Group] = []) {
    self.groups = groups
  }

  // The domain's list in the room's words: each change with words of its own, in the order the engine wrote them, under
  // the roadmap its notice's scope names, and then each draft that can be written no more. A name the change does not write
  // is the one the room last read (`remembered`), and where the room read none, a note goes by its first line.
  init(_ read: CannotLand, scopes: [String: ScopeRef], lost: [(tree: ID<RoadmapEntry>, draft: StepDraft, reason: CannotLand.Reason)] = [],
       remembered: [String: RoadmapTree]) {
    var changes: [Change] = []
    for entry in read.listed {
      guard let subject = entry.subject, let roadmap = scopes[entry.id]?.tree, let words = Subject.types[subject.type] else { continue }
      let written = { (field: String) -> String in
        guard case .string(let text)? = entry.values[field] else { return "" }
        return TextSpec.trimmed(text)
      }
      let text = words.words.map(written).filter { !$0.isEmpty }.joined(separator: "\n\n")
      guard !text.isEmpty else { continue }
      let tree = remembered[roadmap]
      let read: String? = switch words.subject {
      case .step, .note: tree?.step(subject.id.description)?.label
      case .kind: tree?.kinds.first { $0.id.utf8.elementsEqual(subject.id.description.utf8) }?.label
      case .roadmap: tree?.meta?.title
      case .subtask, .link: nil
      }
      let title = words.name.map(written)?.nilIfEmpty ?? read?.nilIfEmpty ?? String(text.prefix { !$0.isNewline })
      changes.append(Change(id: entry.id, roadmap: roadmap, reason: entry.reason, title: title,
                            line: Self.line(words.subject, made: entry.made, guide: !written("guide").isEmpty), text: text))
    }
    for (tree, draft, reason) in lost {
      changes.append(Change(id: draft.step.description, source: .draft(of: draft.step), roadmap: tree.description, reason: reason,
                            title: RoadmapModel.Row.name(of: TextSpec.trimmed(draft.held.fields.label)),
                            line: Self.line(.step, made: draft.isNew, guide: false), text: draft.words.joined(separator: "\n\n")))
    }

    var groups: [Group] = []
    for change in changes {
      if let at = groups.firstIndex(where: { $0.roadmap == change.roadmap && $0.reason == change.reason }) {
        groups[at].changes.append(change)
        continue
      }
      let name = remembered[change.roadmap].map { ListedRoadmap.name(of: $0.meta?.title) }
      groups.append(Group(roadmap: change.roadmap, name: name, reason: change.reason, changes: [change]))
    }
    self.groups = groups
  }

  var changes: [Change] { groups.flatMap(\.changes) }

  // The list once these changes have left it.
  func leaving(_ gone: Set<String>) -> SetAside {
    SetAside(groups: groups.compactMap { (group: Group) -> Group? in
      var kept = group
      kept.changes.removeAll { gone.contains($0.id) }
      return kept.changes.isEmpty ? nil : kept
    })
  }

  // A row's second line: what the change made or changed (10.5b draws *New step* and *Note edited*).
  static func line(_ subject: Subject, made: Bool, guide: Bool) -> String {
    switch subject {
    case .step: made ? String(localized: "New step") : String(localized: "Step edited")
    case .kind: made ? String(localized: "New kind") : String(localized: "Kind edited")
    case .roadmap: guide ? String(localized: "Guide edited") : String(localized: "Roadmap renamed")
    case .subtask: made ? String(localized: "New subtask") : String(localized: "Subtask edited")
    case .link: made ? String(localized: "New link") : String(localized: "Link edited")
    case .note: String(localized: "Note edited")
    }
  }
}

extension CannotLand.Reason {
  // Why a group could not land, its footer (10.5b).
  var words: String {
    switch self {
    case .roadmapDeleted: String(localized: "The roadmap was deleted elsewhere.")
    case .capFilled: String(localized: "The roadmap reached its limit.")
    case .accessEnded: String(localized: "Editing access ended.")
    case .noteTooLong: String(localized: "The combined note is too long.")
    case .stepDeleted: String(localized: "The step was deleted elsewhere.")
    }
  }
}

extension RoadmapModel {
  // Where the phone keeps the ids of the notices it has told, never what they hold.
  static let toldNotices = "roadmapToldNotices"

  // Roadmap's notices read anew, after each change the room observes, with the drafts of the phone's own that can be
  // written no more: the list as Set Aside shows it, which closes once it holds nothing.
  func readSetAside() {
    let notices = sync.notices()
    let lost = lostDrafts()
    let read = CannotLand(notices.map { DomainNotice<RoadmapRefusal>($0, registry: SyncSchema.registry) })
    // Each change that cannot land is told once on this phone, and a notice no rule lists reports once a launch, by its
    // code, `other` where the code is not one a refusal is spelled as. The phone keeps the ids of the notices the engine
    // still holds that it has told.
    let told = Set(phone.stringArray(forKey: Self.toldNotices) ?? [])
    let kept = read.listed.map { (id: $0.id, reason: $0.reason) } + lost.map { (id: $0.draft.step.description, reason: $0.reason) }
    for change in kept where !told.contains(change.id) {
      telemetry.event("roadmap_write_cannot_land", properties: ["reason": change.reason.rawValue])
    }
    for notice in read.unexpected where !told.contains(notice.id) {
      let spelled = notice.code.text.wholeMatch(of: /[a-z][a-z0-9-]{0,63}/) != nil
      let code = spelled ? notice.code.text : "other"
      guard reportedFailures.insert("kept-\(code)").inserted else { continue }
      telemetry.failure("roadmap_kept", kind: "unexpected", properties: ["code": code])
    }
    let held = (notices.map(\.id) + lost.map(\.draft.step.description)).sorted()
    if held != told.sorted() { phone.set(held, forKey: Self.toldNotices) }
    let scopes = Dictionary(notices.map { ($0.id, $0.scope) }) { first, _ in first }
    let listed = SetAside(read, scopes: scopes, lost: lost, remembered: landed.remembered)
    if listed != landed.setAside { landed.setAside = listed }
    if listed.groups.isEmpty && landed.listOpen { landed.listOpen = false }
  }

  // What the phone keeps of a step being written whose step or roadmap went on another device. One open on its page still
  // stands there. One with no word of the person's says nothing to them, and goes. None while the room has yet to read the
  // person's roadmaps, which alone say what went.
  func lostDrafts() -> [(tree: ID<RoadmapEntry>, draft: StepDraft, reason: CannotLand.Reason)] {
    switch phase {
    case .unread, .failed: return []
    case .empty, .open: break
    }
    do {
      let open = Set(rooms.flatMap(\.openEditors).map(\.step))
      let kept = try runner.read(RoadmapEntry.scope) { (account: Reader) in try StepDrafts.all(in: account) }
      let lost = kept.flatMap { tree, drafts in
        drafts.filter { !open.contains($0.step) }.compactMap { draft in draft.lost(in: tree, of: account).map { (tree: tree, draft: draft, reason: $0) } }
      }
      for (tree, draft, _) in lost where draft.words.isEmpty { _ = write(KeepStepDraft(nil, of: draft.step, in: tree), as: "draft") }
      return lost.filter { !$0.draft.words.isEmpty }
    } catch {
      report(read: error)
      return []
    }
  }

  // 10.5a: the title menu's first row while a change is set aside opens the list.
  func openSetAside() {
    landed.listOpen = true
    telemetry.event("roadmap_kept", properties: ["step": "open", "count": Self.bucket(landed.setAside.changes.count)])
  }

  // 10.5c: Copy, in a change's … menu or its swipe, puts every word the person wrote on the pasteboard.
  func copy(_ change: SetAside.Change, by door: Door) {
    clipboard.copy(change.text)
    telemetry.event("roadmap_kept", properties: ["step": "copy", "reason": change.reason.rawValue, "outcome": "copied", "door": door.rawValue])
  }

  // 10.5c: Discard, in a change's … menu or its swipe, asks nothing: the change leaves the phone. One the engine no longer
  // held, discarded on another screen, leaves quietly.
  func discard(_ change: SetAside.Change, by door: Door) {
    guard dismiss([change]) == 1 else { return }
    telemetry.event("roadmap_kept", properties: ["step": "discard", "reason": change.reason.rawValue, "door": door.rawValue])
  }

  // 10.5b: Discard All asks once, on its row.
  func askDiscardAll() {
    landed.asksDiscardAll = true
    telemetry.event("roadmap_kept", properties: ["step": "ask", "count": Self.bucket(landed.setAside.changes.count)])
  }

  // The question's answer: Discard All takes every change listed from the phone; closed any other way, nothing goes.
  func answerDiscardAll(_ confirmed: Bool) {
    guard landed.asksDiscardAll else { return }
    landed.asksDiscardAll = false
    guard confirmed else { return telemetry.event("roadmap_kept", properties: ["step": "cancel"]) }
    guard let dismissed = dismiss(landed.setAside.changes), dismissed > 0 else { return }
    telemetry.event("roadmap_kept", properties: ["step": "discardAll", "count": Self.bucket(dismissed)])
  }

  // The engine lets go of the changes' notices and the phone of its drafts, and the list of them at once; it closes once it
  // holds nothing. Answers how many went, which leaves out one no longer held; a dismissal that throws keeps the list as it
  // stands, reports, and answers nil.
  func dismiss(_ changes: [SetAside.Change]) -> Int? {
    var dismissed = 0
    do {
      for change in changes {
        let went = switch change.source {
        case .notice: try sync.dismiss(change.id)
        case .draft(let step): write(KeepStepDraft(nil, of: step, in: ID(RecordID(change.roadmap))), as: "draft").committed != nil
        }
        if went { dismissed += 1 }
      }
    } catch {
      report(error, write: "dismissNotice")
      return nil
    }
    landed.setAside = landed.setAside.leaving(Set(changes.map(\.id)))
    if landed.setAside.groups.isEmpty { landed.listOpen = false }
    return dismissed
  }
}

// Set Aside (10.5b, 10.5c): a large sheet over the room, the changes grouped by roadmap under its name with the reason as
// the group's footer. Each row's … menu, and its trailing swipe, offer Copy and Discard; Discard All, alone in its group,
// asks on itself. The sheet closes once the list holds nothing.
struct SetAsideSheet: View {
  let roadmap: RoadmapModel

  var body: some View {
    NavigationStack {
      List {
        ForEach(roadmap.landed.setAside.groups) { group in
          Section {
            ForEach(group.changes) { change in row(change) }
          } header: {
            if let name = group.name { Text(name).font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim).textCase(nil) }
          } footer: {
            Text(group.reason.words).foregroundStyle(RoadmapPalette.inkDim)
          }.listRowBackground(RoadmapPalette.card)
        }
        Section {
          Button("Discard All", role: .destructive) { roadmap.askDiscardAll() }.accessibilityIdentifier("roadmap-set-aside-discard-all")
            .confirmationDialog(String(localized: "Discard \(roadmap.landed.setAside.changes.count) changes?", locale: .app,
                                       comment: "The question Discard All asks in Set Aside: how many changes it discards"),
                                isPresented: Binding(get: { roadmap.landed.asksDiscardAll }, set: { if !$0 { roadmap.answerDiscardAll(false) } }),
                                titleVisibility: .visible) {
              Button("Discard All", role: .destructive) { roadmap.answerDiscardAll(true) }
            } message: {
              Text("They’re removed from this iPhone.")
            }
        }.listRowBackground(RoadmapPalette.card)
      }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .navigationTitle("Set Aside").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            SheetClose(word: "Done") { roadmap.landed.listOpen = false }.accessibilityIdentifier("roadmap-set-aside-close")
          }
        }.roomBar(.roadmap)
    }.tint(RoadmapPalette.accent).presentationDetents([.large])
  }

  func row(_ change: SetAside.Change) -> some View {
    HStack(spacing: RoomSpace.related) {
      VStack(alignment: .leading, spacing: 2) {
        Text(change.title).foregroundStyle(RoadmapPalette.ink)
        Text(change.line).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim)
      }.frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-set-aside-row")
      Menu {
        Button("Copy", systemImage: "doc.on.clipboard") { roadmap.copy(change, by: .menu) }
        Button("Discard", systemImage: "trash", role: .destructive) { roadmap.discard(change, by: .menu) }
      } label: {
        Image(systemName: "ellipsis").foregroundStyle(RoadmapPalette.accent)
          .frame(minWidth: RoomSpace.minimumTarget, minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
      }.accessibilityLabel(Text("More")).accessibilityIdentifier("roadmap-set-aside-more")
    }.swipeActions(edge: .trailing, allowsFullSwipe: false) {
      Button("Discard", systemImage: "trash", role: .destructive) { roadmap.discard(change, by: .swipe) }.tint(nil)
      Button("Copy", systemImage: "doc.on.clipboard") { roadmap.copy(change, by: .swipe) }.tint(RoadmapPalette.accent)
    }
  }
}
