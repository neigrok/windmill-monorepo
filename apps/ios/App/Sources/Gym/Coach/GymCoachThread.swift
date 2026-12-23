import SwiftUI
import DomainKit
import GymDomain
import SyncCore
import SyncSchema

// Gym's conversation in the shared transcript (08T): its questions, its answers, and the cards of what Coach wrote.
struct GymCoachThread: View {
  // What this room draws in the transcript itself.
  nonisolated enum Piece: Equatable, Identifiable, Sendable {
    case greeting
    case phoneDraft(Int, words: String)
    case onboardingPhoto(String)
    case onboarding(String, sellsWindmillOne: Bool)
    case stamp(String, day: String, time: String)
    case photo(row: String, picture: String)
    case pendingPhoto(row: String)
    case elsewhere(String)
    case ending(String, words: String)
    case signIn(String)
    case workoutProposal(String)
    case proposal(String)
    case routines(String, ids: [String])
    case note(String)
    case movement(String)
    case notice(CoachNotice)

    var id: String {
      switch self {
      case .greeting: "greeting"
      case .phoneDraft(let index, _): "draft-\(index)"
      case .onboardingPhoto(let record): "onboarding-photo-\(record)"
      case .onboarding(let record, _): "onboarding-\(record)"
      case .stamp(let row, _, _): "stamp-\(row)"
      case .photo(let row, _), .pendingPhoto(let row): "photo-\(row)"
      case .elsewhere(let row): "elsewhere-\(row)"
      case .ending(let row, _): "ending-\(row)"
      case .signIn(let row): "sign-in-\(row)"
      case .workoutProposal(let id): "workout-proposal-\(id)"
      case .proposal(let id): "proposal-\(id)"
      case .routines(let row, _): "routines-\(row)"
      case .note(let id): "note-\(id)"
      case .movement(let id): "movement-\(id)"
      case .notice: "notice"
      }
    }
  }

  let coach: CoachConversation
  let reader: TranscriptReader
  let greets: Bool
  let notice: CoachNotice?
  let read: (CoachReading) -> Void
  let notes: () -> Void
  let signIn: () -> Void
  let recover: (CoachRecovery) -> Void
  @Environment(\.coachOpenRoutine) private var openRoutine
  @Environment(\.coachKeepRoutines) private var keepRoutines
  @Environment(\.coachCanBuyWindmillOne) private var canBuyWindmillOne
  var gym: GymModel { coach.gym }

  var body: some View {
    let messages = coach.messages
    let content = TranscriptContent(conversation: "\(coach.canvas)", asked: asked, rows: rows(messages))
    CoachTranscript(content: content, style: .gym, reader: reader, live: { live(in: messages) }, openReceipt: openReceipt) { piece in
      pieceView(piece).padding(.horizontal, RoomSpace.inset)
    }
  }

  // MARK: - Rows

  // A row goes by its place in the conversation on screen, so a question keeps its row as its record takes over from it.
  func row(_ place: Int) -> String { "\(coach.canvas)-\(place)" }

  // The question on its way: its words, or its photo where it has none.
  var asked: String? {
    coach.pending.map { $0.text.isEmpty ? Piece.pendingPhoto(row: "\(row($0.place))-0").id : "question-\(row($0.place))" }
  }

  // Nothing is drawn of a conversation still being read from this phone, so it is shown whole.
  func rows(_ messages: [CoachMessage]) -> [TranscriptRow<Piece>] {
    let pending = coach.pending
    guard pending != nil || !coach.isReading else { return [] }

    let asked = messages.filter { $0.role == .lifter }.map(\.at) + (pending == nil ? [] : [gym.dates.moment.now])
    let stamps = CoachStamps(times: asked.map(\.ms))
    let replica = coach.replica

    var rows: [TranscriptRow<Piece>] = greets ? [.piece(.greeting)] : []
    rows += (coach.saved.phoneDrafts ?? []).enumerated().map { .piece(.phoneDraft($0.offset, words: $0.element.text)) }
    rows += (coach.saved.onboarding ?? []).flatMap(onboarding)

    for (place, message) in messages.enumerated() {
      let isLast = place == messages.count - 1
      rows += message.role == .lifter ? question(message, at: place, stamps: stamps) : answer(message, at: place, isLast: isLast, replica: replica)
    }

    if let pending {
      rows += question(pending, at: pending.place, now: gym.dates.moment.now, stamps: stamps)
      rows.append(.footer(id: "footer-\(row(pending.place + 1))", .working(nil)))
    }

    if let notice { rows.append(.piece(.notice(notice))) }
    return rows
  }

  func question(_ message: CoachMessage, at place: Int, stamps: CoachStamps) -> [TranscriptRow<Piece>] {
    let photos = message.pictures.enumerated().map { TranscriptRow.lead(Piece.photo(row: "\(row(place))-\($0.offset)", picture: $0.element.id)) }
    let words: [TranscriptRow<Piece>] = message.text.isEmpty ? [] : [.question(id: "question-\(row(place))", text: message.text)]
    return stamp(message.at, at: place, stamps: stamps) + photos + words
  }

  func question(_ pending: CoachConversation.Pending, at place: Int, now: Instant, stamps: CoachStamps) -> [TranscriptRow<Piece>] {
    let photos: [TranscriptRow<Piece>] = pending.photo == nil ? [] : [.lead(.pendingPhoto(row: "\(row(place))-0"))]
    let words: [TranscriptRow<Piece>] = pending.text.isEmpty ? [] : [.question(id: "question-\(row(place))", text: pending.text)]
    return stamp(now, at: place, stamps: stamps) + photos + words
  }

  func stamp(_ at: Instant, at place: Int, stamps: CoachStamps) -> [TranscriptRow<Piece>] {
    stamps.starts(at.ms) ? [.lead(.stamp(row(place), day: gym.dates.day(at), time: gym.dates.time(at)))] : []
  }

  // What Coach proposed and wrote stands under its answer from the moment it is written, while the turn still runs.
  func answer(_ message: CoachMessage, at place: Int, isLast: Bool, replica: String?) -> [TranscriptRow<Piece>] {
    let row = row(place)
    let reading = CoachReading(calls: message.calls, gym: gym)
    let hasEnded = message.state.isTerminal
    let isElsewhere = message.replica != replica
    let working: TranscriptRow<Piece> = isElsewhere ? .piece(.elsewhere(row)) : .footer(id: "footer-\(row)", .working(reading.latestStep))

    let words: TranscriptRow<Piece> = .answer(id: "answer-\(row)", text: message.text, growing: !hasEnded, links: .none)
    let standing = hasEnded ? outcome(message, row: row, isLast: isLast, reading: reading) : [working]
    return [words] + standing + cards(message, row: row)
  }

  // How the turn ended and what it read stand under the answer, above what it proposed and wrote (08.2P).
  func outcome(_ message: CoachMessage, row: String, isLast: Bool, reading: CoachReading) -> [TranscriptRow<Piece>] {
    var rows: [TranscriptRow<Piece>] = []
    if let ending = Self.ending(message) { rows.append(.piece(.ending(row, words: ending))) }
    let receipt = reading.line.map { AnswerFooter.Receipt(words: $0, symbol: "book.closed", opens: !reading.steps.isEmpty) }
    if receipt != nil || !message.text.isEmpty { rows.append(.footer(id: "footer-\(row)", .done(copies: message.text, receipt: receipt))) }

    // Signed out, the newest answer whose call needed the account offers Sign in under it.
    let neededAccount = message.calls.contains { $0.outcome == .refused(.seatRequired) }
    if coach.anonymous, isLast, neededAccount { rows.append(.piece(.signIn(row))) }
    return rows
  }

  // One answer may carry a change to this workout and one to a routine, each decided on its own card (08.56).
  func cards(_ message: CoachMessage, row: String) -> [TranscriptRow<Piece>] {
    let writes = CoachWrites(calls: message.calls, gym: gym)
    var rows: [TranscriptRow<Piece>] = writes.workoutProposals.map { .piece(.workoutProposal($0)) }
    rows += writes.proposals.map { .piece(.proposal($0)) }
    if !writes.routines.isEmpty { rows.append(.piece(.routines(row, ids: writes.routines.map(\.id.description)))) }
    rows += writes.notes.map { .piece(.note($0.id.description)) }
    rows += writes.exercises.map { .piece(.movement($0.id.description)) }
    return rows
  }

  // A signed-out answer an earlier version kept; a question the allowance refused stays in the field and is no row.
  func onboarding(_ record: CoachOnboardingRecord) -> [TranscriptRow<Piece>] {
    var rows: [TranscriptRow<Piece>] = []
    if !record.wasRefused {
      if record.photo != nil { rows.append(.lead(.onboardingPhoto(record.id))) }
      if !record.request.question.isEmpty { rows.append(.question(id: "onboarding-question-\(record.id)", text: record.request.question)) }
    }
    if let response = record.response, response.status == "completed", let message = response.message {
      rows.append(.answer(id: "onboarding-answer-\(record.id)", text: message, growing: false, links: .none))
    }
    return rows + [.piece(.onboarding(record.id, sellsWindmillOne: canBuyWindmillOne))]
  }

  // How a turn ended short of a whole answer, in the board's line under what arrived (08.46–08.50).
  static func ending(_ message: CoachMessage) -> String? {
    switch message.state {
    case .completed: message.truncated ? String(localized: "Cut short. Ask Coach to go on.") : nil
    case .declined: String(localized: "Coach declined to answer this.")
    case .failed: String(localized: "Coach couldn’t finish. Ask again.")
    case .stopped: String(localized: "Stopped.")
    case .interrupted: String(localized: "Interrupted. What arrived is kept.")
    case .running: nil
    }
  }

  // MARK: - What the transcript asks

  func live(in messages: [CoachMessage]) -> LiveAnswer? {
    guard let live = coach.coach?.live, let place = messages.firstIndex(where: { $0.id == live.message }) else { return nil }
    return LiveAnswer(row: "answer-\(row(place))", text: live.text)
  }

  func openReceipt(_ footer: String) {
    guard let message = coach.messages.enumerated().first(where: { "footer-\(row($0.offset))" == footer })?.element else { return }
    read(CoachReading(calls: message.calls, gym: gym))
  }

  // MARK: - Pieces

  @ViewBuilder func pieceView(_ piece: Piece) -> some View {
    switch piece {
    case .greeting: CoachGreeting(signedIn: !gym.isAnonymous)
    case .phoneDraft(let index, let words): CoachPhoneDraftRow(coach: coach, index: index, words: words)
    case .onboardingPhoto(let id):
      if let record = coach.saved.onboarding?.first(where: { $0.id == id }), let photo = record.photo, let image = record.request.image,
         let data = Data(base64Encoded: image.data) {
        CoachPhotoView(gym: gym, id: photo.id, side: 200, local: (photo, data)).frame(maxWidth: .infinity, alignment: .trailing)
      }
    case .onboarding(let id, let sellsWindmillOne):
      CoachOnboardingOutcome(coach: coach, id: id, sellsWindmillOne: sellsWindmillOne, openRoutine: openRoutine, keepRoutines: keepRoutines,
                             signIn: signIn, recover: recover)
    case .stamp(_, let day, let time):
      (Text(day).fontWeight(.semibold) + Text(" " + time)).font(.caption).foregroundStyle(GymPalette.inkDim).frame(maxWidth: .infinity)
    case .photo(_, let picture): CoachPhotoView(gym: gym, id: picture, side: 200).frame(maxWidth: .infinity, alignment: .trailing)
    case .pendingPhoto:
      if let photo = coach.pending?.photo { CoachPhotoView(gym: gym, id: photo.0.id, side: 200, local: photo).frame(maxWidth: .infinity, alignment: .trailing) }
    case .elsewhere:
      Label("Answering on another device", systemImage: "iphone").font(.footnote).foregroundStyle(GymPalette.inkDim)
        .frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading).accessibilityIdentifier("coach-answering-elsewhere")
    case .ending(_, let words):
      Text(words).font(.footnote).foregroundStyle(GymPalette.inkDim).frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("coach-ending")
    case .signIn:
      Button(action: signIn) { Text("Sign in").frame(maxWidth: .infinity) }.buttonStyle(RoomPrimaryStyle(room: .gym)).font(.headline)
        .accessibilityIdentifier("coach-sign-in")
    case .workoutProposal(let id): WorkoutProposalCard(gym: gym, id: id, reader: reader)
    case .proposal(let id): ProposalCard(gym: gym, id: id, in: .conversation(reader))
    case .routines(_, let ids): CreatedRoutinesCard(gym: gym, ids: ids, openRoutine: openRoutine, keepRoutines: keepRoutines)
    case .note(let id): SavedNoteCard(gym: gym, id: id, open: notes)
    case .movement(let id): MadeMovementCard(gym: gym, id: id)
    case .notice(let notice): CoachNoticeView(notice: notice, recover: recover)
    }
  }
}

// One receipt per routine created, each a door to its summary; signed out, Keep offers to save them to an account.
struct CreatedRoutinesCard: View {
  let gym: GymModel
  let ids: [String]
  let openRoutine: ((String) -> Void)?
  let keepRoutines: (() -> Void)?

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      VStack(spacing: 0) {
        ForEach(ids.compactMap { id in gym.routines.first { $0.id.description == id } }, id: \.id) { routine in
          Button {
            gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "open_routine"])
            openRoutine?(routine.id.description)
          } label: {
            CreatedRoutineRow(name: routine.name, movements: routine.entries.count)
          }.buttonStyle(.plain).accessibilityLabel(String(localized: "Open routine · \(routine.name)"))
            .accessibilityIdentifier("coach-created-" + routine.id.description)
        }
      }.modifier(ChangeCard())
      if gym.isAnonymous, let keepRoutines { KeepRoutinesButton(gym: gym, keep: keepRoutines) }
    }
  }

}

// A note Coach saved, as the note stands now; it opens Notes.
struct SavedNoteCard: View {
  let gym: GymModel
  let id: String
  let open: () -> Void

  var body: some View {
    if let note = gym.notes.first(where: { $0.id.description == id }) { card(note) }
  }

  func card(_ note: Note) -> some View {
    Button(action: open) {
      HStack(spacing: RoomSpace.related) {
        VStack(alignment: .leading, spacing: RoomSpace.small) {
          Label { Text("Saved a note").foregroundStyle(GymPalette.ink) } icon: { Image(systemName: "square.and.pencil").foregroundStyle(GymPalette.accent) }
            .font(.headline)
          if !note.title.isEmpty { Text(note.title).font(.subheadline.weight(.semibold)).foregroundStyle(GymPalette.ink).lineLimit(3) }
          if !note.body.isEmpty { Text(note.body).font(.subheadline).foregroundStyle(GymPalette.inkDim).lineLimit(3) }
        }
        Spacer(minLength: 0)
        DoorChevron(room: .gym)
      }.contentShape(Rectangle()).modifier(ChangeCard())
    }.buttonStyle(.plain).accessibilityElement(children: .combine).accessibilityAddTraits(.isButton).accessibilityIdentifier("coach-saved-note")
  }

}

// A movement Coach made (08.37), as one Added block with every value new.
struct MadeMovementCard: View {
  let gym: GymModel
  let id: String

  var body: some View {
    if let movement = gym.catalogue.find(ID<Exercise>(RecordID(id))) { card(movement) }
  }

  func card(_ exercise: Exercise) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      Label { Text("Made a movement").foregroundStyle(GymPalette.ink) } icon: { Image(systemName: "plus.circle.fill").foregroundStyle(GymPalette.accent) }
        .font(.headline)
      Divider().overlay(GymPalette.line)
      ChangeBlock(kind: .added, title: exercise.name, fields: [
        ProposalDiff.Field(String(localized: "Name"), before: nil, after: exercise.name),
        ProposalDiff.Field(String(localized: "Equipment"), before: nil, after: MovementEquipment(exercise).title),
        ProposalDiff.Field(String(localized: "Step", comment: "A movement's load step"), before: nil, after: String(localized: "\(GymReadout.weight(exercise.stepKg)) kg")),
      ]).padding(.vertical, 4)
    }.modifier(ChangeCard()).accessibilityElement(children: .combine).accessibilityIdentifier("coach-made-movement")
  }
}

// A routine Coach created: its name, how many movements it holds, and the door to it.
struct CreatedRoutineRow: View {
  let name: String
  let movements: Int?

  var body: some View {
    HStack(spacing: 12) {
      Image(systemName: "checkmark.circle").font(.title3).foregroundStyle(GymPalette.ink)
      GymRow(title: name, meta: ([String(localized: "Routine created")] + (movements.map { [GymCount.of($0, .movement)] } ?? [])).joined(separator: " · "))
      Image(systemName: "arrow.up.right").font(.caption).foregroundStyle(GymPalette.inkFaint)
    }.padding(.vertical, 10).contentShape(Rectangle())
  }
}

struct KeepRoutinesButton: View {
  let gym: GymModel
  let keep: () -> Void

  var body: some View {
    Button {
      gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "keep_routines"])
      keep()
    } label: {
      Label("Only on this phone · Keep it", systemImage: "iphone").font(.footnote).frame(minHeight: RoomSpace.minimumTarget)
    }.buttonStyle(.plain).accessibilityIdentifier("coach-keep-routines")
  }
}

// A question an earlier version kept on this phone, unsent: it takes the field's place, and what the field held takes its.
struct CoachPhoneDraftRow: View {
  let coach: CoachConversation
  let index: Int
  let words: String

  var body: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      Text("Draft kept on this phone").font(.footnote).foregroundStyle(GymPalette.inkDim)
      Text(words)
      Button("Continue saved draft") { coach.continueDraft(index) }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
}

// Under a signed-out answer an earlier version kept: Sign in, its drafts, what they created, and how it ended.
struct CoachOnboardingOutcome: View {
  let coach: CoachConversation
  let id: String
  let sellsWindmillOne: Bool
  let openRoutine: ((String) -> Void)?
  let keepRoutines: (() -> Void)?
  let signIn: () -> Void
  let recover: (CoachRecovery) -> Void
  var gym: GymModel { coach.gym }

  // Read as it stands, so what Apply and Reject leave shows at once.
  var body: some View {
    if let record = coach.saved.onboarding?.first(where: { $0.id == id }) { outcome(record) }
  }

  func outcome(_ record: CoachOnboardingRecord) -> some View {
    VStack(alignment: .leading, spacing: 16) {
      if let response = record.response, response.status == "completed" {
        if coach.offersSignIn(record) {
          Button(action: signIn) { Text("Sign in").frame(maxWidth: .infinity) }.buttonStyle(RoomPrimaryStyle(room: .gym)).font(.headline)
            .accessibilityIdentifier("coach-sign-in")
        }
        if record.results.isEmpty, !response.routines.isEmpty {
          CoachDraftsCard(coach: coach, id: record.id, routines: response.routines.map(\.domain))
        }
      }
      if !record.results.isEmpty { created(record.results) }
      if record.wasRefused {
        if let allowance = coach.spentAllowance(record) {
          let refusal = allowance.code == "subject_exhausted" ? CoachTurnRefusal.shortfall(allowance.shortfall) : .allowance(allowance.code)
          CoachNoticeView(notice: CoachNotice(refusal, anonymous: coach.anonymous, canBuyWindmillOne: sellsWindmillOne, dates: gym.dates, detail: allowance.detail(gym.dates)), recover: recover)
        }
      } else if let code = record.refusalCode ?? record.response?.errorCode, record.results.isEmpty {
        Text(CoachCopy.refusal(code)).font(.footnote).foregroundStyle(GymPalette.inkDim)
      } else if !record.finished {
        Text(CoachCopy.refusal("expired")).font(.footnote).foregroundStyle(GymPalette.inkDim)
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder func created(_ results: [CoachResult]) -> some View {
    VStack(spacing: 0) {
      ForEach(results) { result in
        Button {
          gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "open_routine"])
          openRoutine?(result.routineId)
        } label: {
          CreatedRoutineRow(name: result.routineName, movements: result.movementCount)
        }.buttonStyle(.plain).accessibilityLabel(String(localized: "Open routine · \(result.routineName)"))
          .accessibilityIdentifier("coach-created-" + result.operationId)
      }
    }.modifier(ChangeCard())
    if gym.isAnonymous { KeepRoutinesButton(gym: gym) { keepRoutines?() } }
    Label("Read nothing from your log", systemImage: "book.closed").font(.footnote).foregroundStyle(GymPalette.inkDim)
      .accessibilityIdentifier("coach-read")
  }
}
