import SwiftUI
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncSchema

// Every conversation the engine holds and all that was said in them: two live views that History alone asks for, as it
// opens, and lets go as it closes.
struct CoachHistoryRead {
  struct Conversation: Equatable {
    let thread: CoachThread
    let said: [CoachMessage]
  }
  enum Answer: Equatable {
    case reading, unreadable, read([Conversation])
  }
  private var threads: RecordsView?
  private var messages: RecordsView?
  private var refused = false

  init(gym: GymModel) {
    do {
      threads = try gym.runtime?.gymEngine.records(Gym.scope, Gym.Types.thread, .drawn)
      messages = try gym.runtime?.gymEngine.records(Gym.scope, Gym.Types.message, .drawn)
    } catch {
      refused = true
      gym.report("gym_read", error)
    }
  }

  // Read once both views are: a row's day, its place in the list and its second line come from what was said. The engine
  // reads a view that failed again until it lands, so the list comes by itself.
  var answer: Answer {
    let states = [threads?.state, messages?.state]
    if refused || states.contains(.failed) { return .unreadable }
    if states.contains(.loading) { return .reading }

    let said = Dictionary(grouping: records(messages).compactMap { try? CoachMessage(Fields($0)) }, by: \.threadId)
    return .read(records(threads).compactMap { try? CoachThread(Fields($0)) }.map { Conversation(thread: $0, said: (said[$0.id] ?? []).inOrder) })
  }
  private func records(_ view: RecordsView?) -> [Record] {
    guard case .loaded(let snapshot)? = view?.state else { return [] }
    return snapshot.records
  }
}

// History: every conversation the engine holds, newest first, beside the drafts this phone keeps; each row the first
// question over what the conversation came to, trailing the day it was last asked.
struct CoachHistoryScreen: View {
  struct Row: Identifiable {
    let id: String
    let title: String
    let meta: String?
    let date: Int64
    let answering: Bool
  }
  let gym: GymModel
  let coach: CoachConversation
  @State private var history: CoachHistoryRead?
  @State var deletion: Row?
  @Environment(\.dismiss) var dismiss

  func rows(_ conversations: [CoachHistoryRead.Conversation]) -> [Row] {
    let local = (try? coach.owner.map { try coach.archives.archive($0).entries } ?? []) ?? []
    var rows: [Row] = conversations.map { conversation in
      let thread = conversation.thread, said = conversation.said
      let draft = local.first { $0.id == thread.id.description }
      let date = max(said.last?.at.ms ?? 0, draft?.updatedAt ?? 0)
      return Row(id: thread.id.description, title: thread.title, meta: meta(of: said, draft: draft), date: date, answering: said.last?.state == .running)
    }
    let known = Set(rows.map(\.id))
    rows += local.filter { !known.contains($0.id) }.map { Row(id: $0.id, title: $0.headline, meta: $0.state, date: $0.updatedAt, answering: false) }
    return rows.sorted { $0.date == $1.date ? $0.id > $1.id : $0.date > $1.date }
  }
  // The row's second line: an answer under way, a draft waiting, how the conversation's latest turn ended, or what it came
  // to — the routine and what was proposed for it with the card's word, or the routines it created.
  func meta(of messages: [CoachMessage], draft: CoachArchive.Entry?) -> String? {
    guard let answer = messages.last(where: { $0.role == .coach }) else { return draft?.state }
    switch answer.state {
    case .running: return String(localized: "Answering")
    case .interrupted, .failed: return String(localized: "Interrupted")
    case .stopped: return String(localized: "Stopped")
    case .declined, .completed: break
    }
    if let draft, draft.stance == .draft { return draft.state }
    let writes = CoachWrites(calls: messages.filter { $0.role == .coach }.flatMap(\.calls), gym: gym)
    if let id = writes.proposals.last, let proposal = gym.proposals.first(where: { $0.id.description == id }) {
      let removal = proposal.intent == "remove"
      let settled = gym.coachProposalOutOfDate(proposal) && proposal.state == "pending" ? CoachCopy.outOfDate : CoachCopy.settled(proposal.state, removal: removal)
      let title = CoachCopy.proposalTitle(routine: proposal.baseName ?? gym.coachRoutine(proposal)?.name, changes: gym.coachChangeCount(proposal), removal: removal)
      return ([title] + [settled].compactMap { $0 }).joined(separator: " · ")
    }
    if let id = writes.workoutProposals.last, let proposal = gym.workoutProposals.first(where: { $0.id.description == id }) {
      let settled = gym.outOfDateWorkoutProposals[proposal.id] != nil ? CoachCopy.outOfDate : CoachCopy.settled(proposal.state, removal: false)
      let title = CoachCopy.proposalTitle(routine: String(localized: "This workout"), changes: gym.coachWorkoutChangeCount(proposal), removal: false)
      return ([title] + [settled].compactMap { $0 }).joined(separator: " · ")
    }
    if !writes.routines.isEmpty { return String(localized: "Created \(writes.routines.count) routines", locale: .app) }
    return nil
  }
  var body: some View {
    let answer = history?.answer ?? .reading, message = message(beside: answer)
    Group {
      if !coach.allowed {
        CoachUnavailable(symbol: "bubble.left.and.bubble.right", sentence: CoachCopy.accountChanging)
      } else {
        switch answer {
        case .reading, .unreadable: Color.clear
        case .read(let conversations): list(rows(conversations))
        }
      }
    }.navigationTitle("History").modifier(GymPage()).accessibilityIdentifier("gym-coach-history")
      .gymTabBar()
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Button("New chat", systemImage: "square.and.pencil") { if coach.fresh(door: "history") { dismiss() } }
            .disabled(!coach.allowed).accessibilityIdentifier("coach-new-chat")
        }
      }
      .destructiveQuestion(gym, screen: "history", title: String(localized: "Delete this conversation?"), message: String(localized: "You can’t undo this."),
                           act: String(localized: "Delete", comment: "A button that deletes a conversation"),
                           isPresented: Binding(get: { deletion != nil }, set: { if !$0 { deletion = nil } })) {
        if let row = deletion, coach.allowed { _ = coach.delete(row.id) }
      }
      .reachBand {
        GymTransient(gym: gym, message: message, dismiss: coach.error == nil ? nil : { coach.error = nil }, errorIdentifier: "gym-coach-error")
      }
      .onAppear {
        history = history ?? CoachHistoryRead(gym: gym)
        gym.telemetry.event("gym_screen_viewed", properties: ["screen": "history"])
      }
  }
  // What the band says: Coach's own words here, or that the list could not be read.
  func message(beside answer: CoachHistoryRead.Answer) -> String? {
    switch answer {
    case .reading, .read: coach.error
    case .unreadable: coach.error ?? GymModel.unreadable
    }
  }
  @ViewBuilder func list(_ rows: [Row]) -> some View {
    if rows.isEmpty {
      CoachUnavailable(symbol: "bubble.left.and.bubble.right", sentence: String(localized: "No conversations yet.\nWhat you ask Coach on this phone is listed here."))
    } else {
      List {
        Section {
          ForEach(rows) { row in
            conversation(row)
              .trashSwipe("Delete conversation", enabled: !row.answering) { deletion = row }
              .contextMenu {
                if !row.answering { Button("Delete conversation", role: .destructive) { deletion = row } }
              }
          }
        }.listRowBackground(GymPalette.canvas).listSectionSeparator(.hidden)
      }.listStyle(.plain).scrollContentBackground(.hidden)
    }
  }
  func conversation(_ row: Row) -> some View {
    let day = row.date > 0 ? gym.dates.day(Instant(ms: row.date)) : nil
    return Button {
      if coach.open(row.id) { dismiss() }
    } label: {
      GymRow(title: row.title.isEmpty ? String(localized: "Conversation") : row.title, meta: row.meta, trailing: day.map { .fact($0, door: true) } ?? .door, lineLimit: 1)
        .contentShape(Rectangle())
    }.disabled(!coach.allowed)
  }
}
