import SwiftUI
import UIKit
import DomainKit
import GymDomain
import SyncSchema

// What one answer did, as its working line, its receipt and What Coach read say it (Coach §9.2): one step per call the
// phone ran, in order, in the app's words for its ability, with what it served or wrote read from the records now; the workouts
// counted by identity across the turn, plus the rows calls recorded as counts alone.
struct CoachReading: Identifiable {
  struct Step: Equatable {
    let title: String
    let detail: String?
  }
  let id = UUID()
  let steps: [Step]
  let workouts: Int
  let weeks: Int
  let readHistory: Bool
  let madeWithoutReading: Bool
  // What Coach did last, on the working line while the answer is on its way (08T.2).
  var latestStep: String? { steps.last?.title }

  init(calls: [AbilityCall], gym: GymModel) {
    var served = ReadServed()
    var counted = ReadTally()
    var steps: [Step] = []
    let ran = calls.filter { $0.outcome == .ok }
    for call in ran {
      // An ability a newer app ran, which this one has no words for, is no step.
      guard let ability = GymAbilityName(rawValue: call.name) else { continue }
      switch call.read {
      case .ids(let read): served.saw(read)
      case .counts(let tally): counted = counted + tally
      }
      steps.append(Self.step(call, ability, gym: gym))
    }
    self.steps = steps
    workouts = served.sessions.count + counted.sessions
    weeks = served.weeks.count + counted.weeks
    readHistory = ran.contains { GymAbilityName(rawValue: $0.name) == .getStats }

    let noneRead = ran.allSatisfy { call in Catalog.gym.ability(named: call.name).map { $0.kind != .read } ?? false }
    madeWithoutReading = noneRead && ran.contains { !$0.created.isEmpty }
  }

  // One row of What Coach read: a read that served workouts says how many and over which weeks and days; every other
  // call its ability's words, with the names the records hold now under them.
  static func step(_ call: AbilityCall, _ ability: GymAbilityName, gym: GymModel) -> Step {
    let read: (sessions: Int, weeks: Int, days: [Instant]) = switch call.read {
    case .ids(let served): (served.sessions.count, served.weeks.count, served.sessions.compactMap { id in gym.sessions.first { $0.id == id }?.startedAt })
    case .counts(let tally): (tally.sessions, tally.weeks, [])
    }
    if read.sessions > 0 {
      let days = read.days.sorted { $0.ms < $1.ms }.map { gym.dates.draw(LocalDay($0, in: gym.dates.moment.zone), .dateTime.month(.abbreviated).day()) }
      let span = days.count > 1 && days.first != days.last ? [days.first! + " – " + days.last!] : days.prefix(1).map { $0 }
      return Step(title: String(localized: "Read \(read.sessions) workouts", locale: .app),
                  detail: ([GymCount.of(read.weeks, .week)] + span).joined(separator: " · "))
    }
    let created = call.created.compactMap { ref -> String? in
      switch ref.type {
      case Routine.type: gym.routines.first { $0.id.record == ref.id }?.name
      case Note.type: gym.notes.first { $0.id.record == ref.id }?.title
      case Exercise.type: gym.catalogue.find(DomainKit.ID<Exercise>(ref.id))?.name
      case Proposal.type: gym.proposals.first { $0.id.record == ref.id }.map { proposal in
        let removal = proposal.intent == "remove"
        return CoachCopy.proposalTitle(routine: proposal.baseName ?? gym.coachRoutine(proposal)?.name, changes: gym.coachChangeCount(proposal), removal: removal)
      }
      case WorkoutProposal.type: gym.workoutProposals.first { $0.id.record == ref.id }.map { proposal in
        CoachCopy.proposalTitle(routine: String(localized: "This workout"), changes: gym.coachWorkoutChangeCount(proposal), removal: false)
      }
      default: nil
      }
    }
    let detail: String? = switch ability {
    case .listNotes: gym.notes.isEmpty ? nil : GymCount.of(gym.notes.count, .note)
    case .listRoutines: gym.routines.isEmpty ? nil : gym.routines.map(\.name).joined(separator: " · ")
    default: created.isEmpty ? nil : created.joined(separator: " · ")
    }
    return Step(title: ability.words.text(), detail: detail)
  }

  // The receipt row, by the first that holds: the workouts by identity; the movement history; that it read nothing, where it
  // made or proposed something and no read ran. None for a read these words do not name, and none for words alone (08T.4).
  var line: String? {
    if workouts > 0 { return "\(String(localized: "Read \(workouts) workouts", locale: .app)) · \(GymCount.of(weeks, .week))" }
    if readHistory { return String(localized: "Read your movement history") }
    return madeWithoutReading ? String(localized: "Read nothing from your log") : nil
  }
}

// What an answer's calls wrote, read from the records they created: the routines, the notes, the movements, the proposals
// and the changes to the open workout.
struct CoachWrites {
  let routines: [Routine]
  let notes: [Note]
  let exercises: [Exercise]
  let proposals: [String]
  let workoutProposals: [String]
  init(calls: [AbilityCall], gym: GymModel) {
    let created = calls.filter { $0.outcome == .ok }.flatMap(\.created)
    routines = created.filter { $0.type == Routine.type }.compactMap { ref in gym.routines.first { $0.id.record == ref.id } }
    notes = created.filter { $0.type == Note.type }.compactMap { ref in gym.notes.first { $0.id.record == ref.id } }
    exercises = created.filter { $0.type == Exercise.type }.compactMap { ref in gym.catalogue.find(ID<Exercise>(ref.id)) }
    proposals = created.filter { $0.type == Proposal.type }.map { $0.id.description }
    workoutProposals = created.filter { $0.type == WorkoutProposal.type }.map { $0.id.description }
  }
}

// A photo that opens full size, fitted to its side: a sent one is a bubble 200 pt on its long side, a drafted one 80 pt. A
// sent picture is held on the phone that sent it (Coach §9.3); another phone draws its place and that it is unavailable.
struct CoachPhotoView: View {
  let gym: GymModel
  let id: String
  let side: CGFloat
  var local: (CoachAttachment, Data?)?
  @State var enlarged = false
  @Namespace var zoom
  var row: CoachPictureRow? {
    guard local == nil else { return nil }
    return CoachPictureRow(id: id, json: try? gym.runner.read(Gym.scope) { try $0.device(Picture.rowKey(id)) })
  }
  var attachment: CoachAttachment? { local?.0 ?? row?.attachment }
  var image: UIImage? { (local?.1 ?? row?.original).flatMap(UIImage.init(data:)) }
  var size: CGSize {
    guard let attachment, attachment.width > 0, attachment.height > 0 else { return CGSize(width: side, height: side) }
    let scale = side / CGFloat(max(attachment.width, attachment.height))
    return CGSize(width: CGFloat(attachment.width) * scale, height: CGFloat(attachment.height) * scale)
  }
  var shape: RoundedRectangle { RoundedRectangle(cornerRadius: side > 100 ? 18 : 10, style: .continuous) }
  var body: some View {
    Group {
      if let image {
        Button { enlarged = true } label: {
          Image(uiImage: image).resizable().scaledToFill().frame(width: size.width, height: size.height).clipShape(shape)
        }.buttonStyle(.plain).accessibilityLabel("Enlarge photo").matchedTransitionSource(id: id, in: zoom)
      } else {
        Image(systemName: "photo").foregroundStyle(GymPalette.inkDim).frame(width: size.width, height: size.height).background(GymPalette.line, in: shape)
          .accessibilityLabel("Photo unavailable")
      }
    }.fullScreenCover(isPresented: $enlarged) {
      if let image { CoachPhotoCover(image: image).navigationTransition(.zoom(sourceID: id, in: zoom)) }
    }
  }
}

// A photo full screen on black, zoomed from its thumbnail: pinch or double-tap to zoom, drag to look around, swipe down to close.
struct CoachPhotoCover: View {
  let image: UIImage
  @State var scale: CGFloat = 1
  @State var offset: CGSize = .zero
  @GestureState var pinch: CGFloat = 1
  @GestureState var drag: CGSize = .zero
  @Environment(\.dismiss) var dismiss
  var body: some View {
    let zoomed = scale > 1
    Image(uiImage: image).resizable().scaledToFit()
      .scaleEffect(max(1, scale * pinch))
      .offset(x: offset.width + (zoomed ? drag.width : 0), y: offset.height + (zoomed ? drag.height : max(0, drag.height)))
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(GymPalette.photoGround)
      .contentShape(Rectangle())
      .gesture(MagnifyGesture().updating($pinch) { value, pinch, _ in pinch = value.magnification }.onEnded { value in
        scale = min(4, max(1, scale * value.magnification)); if scale == 1 { offset = .zero }
      })
      .simultaneousGesture(DragGesture().updating($drag) { value, drag, _ in drag = value.translation }.onEnded { value in
        if zoomed { offset.width += value.translation.width; offset.height += value.translation.height }
        else if value.translation.height > 120 || value.predictedEndTranslation.height > 320 { dismiss() }
      })
      .onTapGesture(count: 2) { withAnimation { scale = zoomed ? 1 : 2; offset = .zero } }
      .animation(.spring, value: drag == .zero)
      .ignoresSafeArea().statusBarHidden()
      .accessibilityElement().accessibilityLabel("Photo").accessibilityAddTraits(.isImage)
      .accessibilityAction(.escape) { dismiss() }.accessibilityAction(named: "Close") { dismiss() }
      .accessibilityIdentifier("coach-photo-cover")
  }
}

// When a conversation's questions were asked, in order: a question starts a group under its time when it is the first, or
// an hour or more after the one before.
struct CoachStamps {
  let times: [Int64]
  func starts(_ at: Int64) -> Bool {
    guard at > 0, let index = times.firstIndex(of: at) else { return false }
    return index == 0 || at - times[index - 1] >= 3_600_000
  }
}
