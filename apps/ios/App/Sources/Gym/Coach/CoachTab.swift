import SwiftUI
import UIKit
import PhotosUI
import DomainKit
import GymDomain
import WindmillPlatform

private enum CoachDestination: Hashable { case history, notes, connectedLog }

// Coach's room: the Coach tab, or a page over the open workout, whose waiting set is its title (W.12).
struct CoachTab: View {
  let gym: GymModel
  let place: CoachConversation.Place
  var escapeSetup: ((CoachSetupChoice) -> Void)?
  @Binding var handoff: CoachHandoff?
  // A proposal whose card the conversation scrolls to, from its Routines row.
  @Binding var revealedProposal: String?
  @State var coach: CoachConversation
  @State var fixturePrepared = false
  @State private var destination: CoachDestination?
  @State var sources: CoachReading?
  @State var photo: PhotosPickerItem?
  @State var preparing = false
  @State var choosePhoto = false
  @State var reader = TranscriptReader()
  @Environment(\.coachOpenAccount) var openAccount
  @Environment(\.coachKeepRoutines) var keepRoutines
  @Environment(\.coachCanBuyWindmillOne) var canBuyWindmillOne
  @Environment(\.coachOpenWindmillOne) var openWindmillOne
  @Environment(\.openURL) var openURL
  @FocusState var composing: Bool
  init(gym: GymModel, place: CoachConversation.Place = .tab, handoff: Binding<CoachHandoff?> = .constant(nil),
       revealedProposal: Binding<String?> = .constant(nil), coach: CoachConversation? = nil, escapeSetup: ((CoachSetupChoice) -> Void)? = nil) {
    self.gym = gym; self.place = place; self.escapeSetup = escapeSetup; _handoff = handoff; _revealedProposal = revealedProposal
    _coach = State(initialValue: coach ?? CoachConversation(gym: gym))
    _fixturePrepared = State(initialValue: !gym.isAnonymous)
  }

  // The movement whose waiting set is the title over the workout; Coach names a room that has none.
  var waiting: ID<Exercise>? { place == .workout && gym.workout.session?.isOpen == true ? gym.workout.selected : nil }

  var body: some View {
    room.modifier(GymPage()).navigationTitle("Coach").accessibilityIdentifier("gym-coach")
      .aiServicesAsk(coach.ask(over: place), services: gym.aiServices) { ask, answer in coach.answered(ask, answer) }
      .onDisappear { coach.withdrawAsk(over: place) }
      .toolbar {
        if let waiting { ToolbarItem(placement: .principal) { WaitingSetTitle(workout: gym.workout, exerciseId: waiting) } }
        ToolbarItemGroup(placement: .topBarTrailing) {
          Button("Notes", systemImage: "note.text") { destination = .notes }.accessibilityIdentifier("coach-notes")
          if coach.allowed {
            Button("History", systemImage: "clock") { destination = .history }.accessibilityIdentifier("coach-history")
          }
        }
      }.roomBar(.gym)
      .navigationDestination(item: $destination) { destination in
        switch destination {
        case .history: CoachHistoryScreen(gym: gym, coach: coach)
        case .notes: NotesScreen(gym: gym)
        case .connectedLog: ConnectedLogScreen(gym: gym)
        }
      }
      .safeAreaInset(edge: .bottom) {
        VStack(spacing: 0) {
          band
          if greets, !composing {
            CoachSetupChoices { choice in
              guard coach.chooseSetup(choice) else { return }
              if choice == .screenshot { choosePhoto = true } else { escapeSetup?(choice) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, CapsuleLayout.margin(isTyping: false)).padding(.bottom, RoomSpace.related)
          }
          if coach.refusal != .absent { composer }
        }
      }
      .sheet(item: $sources) { reading in CoachSourcesSheet(gym: gym, reading: reading) }
      .gymTabBar(hidden: composing)
      .task(id: "\(coach.owner ?? ""):\(handoff?.id.uuidString ?? "")") {
        if !CoachFixture.setup, !fixturePrepared { fixturePrepared = await CoachFixture.prepare(gym) }
        CoachFixture.seedDraft(coach)
        if let handoff, coach.begin(handoff, from: place) { self.handoff = nil; composing = !handoff.send }
        coach.noteOffline()
      }
      .onChange(of: coach.coach?.running?.turn.thread) { _, running in
        if running == nil { CoachFixture.afterTurn(gym, coach) }
        if running == nil, let handoff, coach.begin(handoff, from: place) { self.handoff = nil; composing = !handoff.send }
      }
      .onChange(of: coach.offline) { _, offline in
        if offline { coach.noteOffline() } else { coach.noteOnline() }
        if !offline, coach.refusal == .offline { coach.coach?.refusal = nil }
      }
      .photosPicker(isPresented: $choosePhoto, selection: $photo, matching: .images)
      .onChange(of: photo) { _, value in
        guard let value else { return }
        preparing = true
        let conversation = coach
        let owner = gym.account, thread = conversation.threadId
        Task {
          defer { preparing = false; photo = nil }
          do {
            guard let data = try await value.loadTransferable(type: Data.self) else { throw AppFailure(message: String(localized: "Choose a supported photo.")) }
            guard owner == gym.account, conversation.allowed, conversation.threadId == thread else { return }
            try conversation.addPhoto(data)
          } catch { if conversation.allowed { conversation.error = String(localized: "Choose a supported photo.") } }
        }
      }
      .onAppear {
        coach.follow()
        gym.telemetry.event("gym_screen_viewed", properties: ["screen": "coach"])
      }
  }

  // A room without a seat, while the account changes, keeps the question in the field (08.6); a deployment without Coach
  // states its stance (08.7).
  @ViewBuilder var room: some View {
    if !coach.allowed { CoachUnavailable(symbol: "bubble.left.and.bubble.right", sentence: CoachCopy.accountChanging) }
    else if coach.refusal == .absent { CoachUnavailable(symbol: "exclamationmark.triangle", sentence: CoachCopy.absent) }
    else { conversation }
  }

  // The greeting stands for a gym Coach has nothing to build on yet; one that holds routines opens on an empty canvas.
  var greets: Bool { coach.showsGreeting && (gym.isAnonymous || gym.routines.isEmpty) }

  var conversation: some View {
    GymCoachThread(coach: coach, reader: reader, greets: greets, notice: notice, read: { sources = $0 }, notes: { destination = .notes },
                   signIn: signIn, recover: recover)
      .onChange(of: coach.asking) { _, asking in if asking { composing = false } }
      .task(id: revealedProposal) {
        guard let id = revealedProposal else { return }
        revealedProposal = nil
        if coach.proposalTurn(id) != nil { reader.reveal(GymCoachThread.Piece.proposal(id).id) }
      }
  }

  // The band keeps this phone's own faults and the stream's reconnects; every refusal is a notice in the conversation,
  // which says the missing connection once a send met it. It takes the height the composer and the choices over it leave.
  var band: some View {
    let message = coach.refusal == .absent || coach.refusal == .offline ? nil : coach.reconnecting ? String(localized: "Reconnecting…") : coach.error
    let retry: (() -> Void)? = coach.draftReadable ? nil : { coach.reloadDraft() }
    return VStack(alignment: .leading, spacing: RoomSpace.small) {
      if coach.answeringElsewhere {
        HStack {
          Text("Answer in progress").font(.footnote).foregroundStyle(GymPalette.inkDim)
            .accessibilityIdentifier("coach-answer-in-progress")
          Spacer()
          Button("View chat") { composing = false; _ = coach.viewAnswer() }
            .font(.subheadline.weight(.semibold)).buttonStyle(.bordered).buttonBorderShape(.capsule)
            .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("coach-view-answer")
        }.padding(.horizontal, RoomSpace.inset)
      }
      GymTransient(gym: gym, message: message, dismiss: retry != nil || coach.reconnecting ? nil : { coach.error = nil; coach.coach?.error = nil },
                   retryMessage: retry, errorIdentifier: "gym-coach-error")
      .onChange(of: coach.error) { _, error in if let error { UIAccessibility.post(notification: .announcement, argument: error) } }
    }.layoutPriority(-1)
  }

  // The notice at the conversation's end (brand foundations, Gym: a limit is said once, with the recovery that exists):
  // a question past its bound as it is typed, else the last refused send.
  var notice: CoachNotice? {
    if coach.tooLongBy > 0 {
      return CoachNotice(lines: [String(localized: "Too long by \(coach.tooLongBy.formatted(.number.locale(.app))) characters. The limit is \(coach.textLimit.formatted(.number.locale(.app))).")],
                         identifier: "coach-too-long")
    }
    guard let refusal = coach.refusal, refusal != .absent else { return nil }
    return CoachNotice(refusal, anonymous: coach.anonymous, canBuyWindmillOne: canBuyWindmillOne, dates: gym.dates)
  }

  func recover(_ recovery: CoachRecovery) {
    switch recovery {
    case .tryAgain: coach.send(from: place)
    case .signIn: signIn()
    case .windmillOne: openWindmillOne?()
    case .ownAgent:
      gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "connect"])
      destination = .connectedLog
    case .update: openURL(AppSettings.updateDestination)
    }
  }

  // One glass capsule: Add photo, the field and Send, with a chosen photo over the question; Stop stands in Send's exact
  // place while Coach answers.
  var composer: some View {
    CoachCapsule(isTyping: composing) {
      if preparing && !coach.asking {
        ProgressView().frame(width: 60, height: 80).background(GymPalette.line, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
          .accessibilityLabel("Preparing photo").padding([.top, .leading], 14)
      } else if let photo = coach.attachment, !coach.asking {
        CoachPhotoView(gym: gym, id: photo.id, side: 80, local: (photo, coach.photo))
          .overlay(alignment: .topTrailing) {
            Button { coach.removePhoto() } label: {
              Image(systemName: "xmark.circle.fill").font(.title3).symbolRenderingMode(.palette).foregroundStyle(GymPalette.card, GymPalette.ink)
                .frame(width: RoomSpace.minimumTarget, height: RoomSpace.minimumTarget).contentShape(Circle())
            }.buttonStyle(.plain).offset(x: 16, y: -16).accessibilityLabel("Remove photo")
          }.padding([.top, .leading], 14)
      }
    } attach: {
      PhotosPicker(selection: $photo, matching: .images) {
        Image(systemName: "plus").font(.body.weight(.semibold)).dynamicTypeSize(...DynamicTypeSize.xxxLarge).foregroundStyle(GymPalette.ink)
          .frame(width: RoomSpace.minimumTarget, height: RoomSpace.minimumTarget).contentShape(Rectangle())
      }.buttonStyle(.plain).accessibilityLabel("Add photo").disabled(coach.asking || preparing || !coach.draftReadable)
    } words: {
      CoachField(coach: coach, composing: $composing)
    } action: {
      CoachSend(coach: coach, place: place, preparing: preparing, composing: $composing)
    }.onTapGesture { composing = true }
      .padding(.horizontal, CapsuleLayout.margin(isTyping: composing)).padding(.bottom, RoomSpace.related)
  }

  // Sign in from Coach keeps what this phone holds, where the room can keep it, and opens You otherwise.
  func signIn() {
    gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "sign_in"])
    if let keepRoutines { keepRoutines() } else { openAccount?() }
  }
}

// The question as it is typed. The field and Send are the composer's two readers of the words, each a view of its own, so a
// letter draws nothing else of the room.
struct CoachField: View {
  let coach: CoachConversation
  let composing: FocusState<Bool>.Binding
  @Environment(\.dynamicTypeSize) var typeSize

  var body: some View {
    let prompt = Text("Ask about your training").foregroundStyle(GymPalette.inkDim)
    TextField("Ask about your training", text: Binding(get: { coach.asking ? "" : coach.words }, set: { if !coach.asking { coach.edit($0) } }),
              prompt: prompt, axis: .vertical)
      .lineLimit(1...(typeSize.isAccessibilitySize ? 2 : 5)).focused(composing).disabled(coach.asking || !coach.draftReadable || !coach.allowed)
      .padding(.top, composing.wrappedValue ? 14 : 0).accessibilityIdentifier("coach-question")
  }
}

// Send, and in its exact place Stop while Coach answers.
struct CoachSend: View {
  let coach: CoachConversation
  let place: CoachConversation.Place
  let preparing: Bool
  let composing: FocusState<Bool>.Binding

  var body: some View {
    if coach.asking {
      let held = coach.stopping || coach.sending
      CoachCapsuleAction(title: "Stop response", symbol: "stop.fill", fill: GymPalette.ink, ink: GymPalette.canvas, isDimmed: held) { coach.stopResponse() }
        .disabled(held).accessibilityIdentifier("coach-stop")
    } else {
      let isEmpty = !CoachCopy.sendable(coach.words, photo: coach.attachment != nil)
      let held = isEmpty || preparing || coach.answeringElsewhere || coach.tooLongBy > 0 || !coach.allowed
      CoachCapsuleAction(title: "Ask Coach", symbol: "arrow.up", fill: GymPalette.accent, ink: GymPalette.onAccent, isDimmed: held || coach.sendHint != nil) {
        if coach.sendHint == nil { composing.wrappedValue = false }
        coach.send(from: place)
      }.disabled(held).accessibilityHint(coach.sendHint ?? "").accessibilityIdentifier("coach-send")
    }
  }
}

// What a refused send says at the conversation's end: its sentences, and the one door it offers.
nonisolated struct CoachNotice: Equatable, Sendable {
  var lines: [String]
  var recovery: CoachRecovery?
  var identifier: String

  init(lines: [String], recovery: CoachRecovery? = nil, identifier: String) {
    self.lines = lines; self.recovery = recovery; self.identifier = identifier
  }

  // A refusal's notice: its sentence, the day a paused shared pool comes back where the server named it, the allowance's
  // own detail, and *Sign in to continue.* over the sign-in a refusing allowance offers (01.10).
  init(_ refusal: CoachTurnRefusal, anonymous: Bool, canBuyWindmillOne: Bool = false, dates: GymDate, detail: String? = nil) {
    recovery = refusal.recovery(anonymous: anonymous, canBuyWindmillOne: canBuyWindmillOne)
    var lines = [refusal.sentence]
    if case .freeMonthExhausted(let reset?) = refusal {
      let day = dates.draw(LocalDay(Instant(ms: reset), in: dates.moment.zone), .dateTime.day().month(.abbreviated))
      lines = [String(localized: "\(refusal.sentence) It comes back on \(day).")]
    }
    if let detail { lines.append(detail) }
    if case .shortfall = refusal, recovery == .signIn { lines.append(String(localized: "Sign in to continue.")) }
    self.lines = lines
    identifier = switch refusal {
    case .rateLimited: "coach-daily-cap"
    case .shortfall, .allowance: "coach-allowance"
    default: "coach-notice"
    }
  }
}

// The notice, centred at the conversation's end: its lines in the footnote, then a quiet capsule for its door.
struct CoachNoticeView: View {
  let notice: CoachNotice
  let recover: (CoachRecovery) -> Void
  var body: some View {
    VStack(spacing: RoomSpace.small) {
      ForEach(Array(notice.lines.enumerated()), id: \.offset) { _, line in Text(line) }
      if let recovery = notice.recovery {
        Button(recovery.title) { recover(recovery) }
          .font(.subheadline.weight(.semibold)).buttonStyle(.bordered).buttonBorderShape(.capsule).tint(GymPalette.accent)
          .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier(recovery.identifier)
      }
    }.font(.footnote).foregroundStyle(GymPalette.inkDim).multilineTextAlignment(.center).frame(maxWidth: .infinity)
      .padding(.top, RoomSpace.related).accessibilityElement(children: .contain).accessibilityIdentifier(notice.identifier)
  }
}

extension CoachRecovery {
  var identifier: String {
    switch self {
    case .tryAgain: "coach-try-again"
    case .signIn: "coach-sign-in"
    case .windmillOne: "coach-windmill-one"
    case .ownAgent: "coach-own-agent"
    case .update: "coach-update"
    }
  }
}

// What Coach read (08.36): one row per ability the turn ran, in order, in the app's words, with what it returned under
// it; the numbers count by identity, so a workout read twice counts once.
struct CoachSourcesSheet: View {
  let gym: GymModel
  let reading: CoachReading
  @Environment(\.dismiss) var dismiss
  var body: some View {
    NavigationStack {
      List {
        Section {
          ForEach(Array(reading.steps.enumerated()), id: \.offset) { index, step in
            GymRow(title: step.title, meta: step.detail).padding(.vertical, 2).accessibilityIdentifier("coach-step-\(index)")
          }
        } header: { Text("What Coach used, in order").textCase(nil) } footer: { Text("A workout read twice counts once.") }
          .listRowBackground(GymPalette.card)
      }.listStyle(.insetGrouped).navigationTitle("What Coach read").modifier(GymPage())
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
    }.presentationDetents([.medium, .large]).presentationDragIndicator(.visible)
      .accessibilityIdentifier("gym-coach-sources")
      .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": "sources"]) }
  }
}
