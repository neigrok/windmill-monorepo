import SwiftUI
import UIKit
import Observation
import DomainKit
import GymDomain
import SyncCore

@Observable nonisolated final class WorkoutReceiptData {
  let session: Session
  let sets: [TrainingSet]
  let suggestsKeep: Bool
  // What this workout changed in the plan it started with, kept by this phone or read from its routine as the finish found
  // it (03.32), and the routine's name for its sentences.
  let started: SessionPlan?
  let changes: PlanChanges
  let routine: String
  var review: WorkoutReview?
  var reviewFailed = false
  var readingReview = false
  // The switch, off until the lifter turns it on; Done saves only while it is on.
  var savesPlan = false
  // The routine moved after the card was drawn, so the switch gives way to its sentence.
  var routineMoved = false
  // Done saved the plan: a second Done closes without saving or reporting again.
  var planSaved = false
  init(session: Session, sets: [TrainingSet], suggestsKeep: Bool = false, routine: Routine? = nil, started: SessionPlan? = nil) {
    self.session = session; self.suggestsKeep = suggestsKeep; self.started = started
    self.sets = sets.filter { $0.sessionId == session.id }.sorted { $0.completedAt == $1.completedAt ? $0.id < $1.id : $0.completedAt < $1.completedAt }
    changes = PlanChanges(session: session, routine: routine, started: started)
    self.routine = routine?.name ?? session.name ?? GymReadout.noRoutine
  }
  var offersSave: Bool { changes.offer == .save && !routineMoved }
  // Done with the switch on saves this workout's plan as the routine, only while the routine stands at the revision the
  // workout started from; true when the receipt may close. A refused or failed save keeps the receipt and says so.
  @MainActor func savePlan(_ gym: GymModel) -> Bool {
    guard savesPlan, offersSave, !planSaved else { return true }
    let report = { (outcome: String) in gym.telemetry.event("gym_receipt_plan_saved", properties: ["outcome": outcome]) }
    let current = gym.routines.first { $0.id == session.routineId }
    guard let current, let plan = session.plan, PlanChanges(session: session, routine: current, started: started).offer == .save else {
      routineMoved = true; report("refused"); return false
    }
    var saved = current; saved.entries = plan.entries
    guard let outcome = gym.run(SaveRoutinePlan(base: current, current: saved, isNew: false, movements: [])) else {
      gym.error = String(localized: "\(routine) wasn’t changed. Try again."); report("failed"); return false
    }
    switch outcome.refusal {
    case nil: planSaved = true; report("ok"); return true
    case .stale?: gym.refusal = nil; gym.error = nil; routineMoved = true; report("refused"); return false
    case _?: gym.error = String(localized: "\(routine) wasn’t changed. Try again."); report("refused"); return false
    }
  }
  var slight: Bool { sets.count < 4 }
  var title: String { slight ? String(localized: "Ended early.") : String(localized: "Well done.") }
  // The workout in one line, each fact only while it is known: *56 min · 15 sets · 4,978 kg*.
  func facts(_ catalogue: Catalogue) -> String {
    let readout = SessionReadout(session: session, sets: sets, catalogue: catalogue)
    let length = readout.durationMs.map { ms in
      Duration.seconds(max(1, ms / 60_000) * 60).formatted(.units(allowed: [.hours, .minutes], width: .abbreviated).locale(.app))
    }
    let volume = readout.volumeKg.map { kg in
      String(localized: "\(kg.formatted(.number.precision(.fractionLength(0...2)).locale(.app))) kg")
    }
    return [length, GymCount.of(readout.workingSetCount, .set), volume].compactMap { $0 }.joined(separator: " · ")
  }
  // A movement's line: what was lifted, set by set where the sets differ, what the workout changed in its plan, and how it
  // compares.
  struct Line: Equatable {
    let exerciseId: ID<Exercise>
    let readings: [SpokenText]
    let changes: [SpokenText]
    let comparison: SpokenText?
  }
  // Each movement once, in the order its first set was logged, then each planned movement never begun, then each one the
  // workout took out of its plan.
  @MainActor var lines: [Line] {
    let logged = SetRow.movements(sets)
    let unbegun = (session.plan?.entries ?? []).map(\.exerciseId).filter { !logged.contains($0) }
    let removed = changes.changes.filter { $0.kind == "removed" }.map(\.exerciseId).filter { !logged.contains($0) && !unbegun.contains($0) }
    let line = { (id: ID<Exercise>, readings: [SpokenText]) in
      let changed = self.changes.changes.enumerated().filter { $0.element.exerciseId == id }
      return Line(exerciseId: id, readings: readings, changes: changed.flatMap { $0.element.notes(moved: self.changes.moved.contains($0.offset)) },
                  comparison: self.review?.against?.movements.first { $0.exerciseId == id.description }?.comparison)
    }

    let begun = logged.map { id in
      let lifted = sets.filter { $0.exerciseId == id }.map { SetTarget(reps: $0.reps, weightKg: $0.weightKg) }
      return line(id, SetTarget.straight(lifted) ? [.scheme(lifted)] : lifted.map(SpokenText.set))
    }
    let notStarted = SpokenText(String(localized: "Not started", comment: "The finish receipt: a planned movement with no set logged"))
    return begun + unbegun.map { line($0, [notStarted]) } + removed.map { line($0, []) }
  }
  // The server reviews the workout it holds, so the review is read once the log has answered its finish, the last sets
  // landed before it.
  @MainActor func loadReview(_ gym: GymModel) async {
    guard !gym.isAnonymous, !gym.queuedFinishes.contains(session.id), !readingReview, review == nil else { return }
    readingReview = true; reviewFailed = false; defer { readingReview = false }
    do {
      let data = try await gym.rest.request("/v1/gym/sessions/\(session.id.record)/review")
      try Task.checkCancellation()
      review = try JSONDecoder().decode(WorkoutReview.self, from: data)
    } catch is CancellationError { return }
    catch {
      if Task.isCancelled { return }
      reviewFailed = true
      if !(error is GymRESTFailure), !(error is URLError), !(error is AppFailure) { gym.telemetry.failure("gym_read", kind: "decode") }
    }
  }
}

nonisolated struct WorkoutReview: Decodable, Sendable {
  struct Record: Decodable, Sendable {
    let kind: String
    let exerciseId: String
    let value: Double
    let weightKg: Double
    let reps: Int
    let previous: Double?
    let previousAt: Int64?
    // What was lifted, and the best it passed: *Pull-up 12.5 × 8*, *Past 10 from Oct 15*. Nothing without a best before it.
    func lines(_ catalogue: Catalogue, dates: GymDate) -> (record: SpokenText, past: String)? {
      guard let previous, let previousAt, value.isFinite, previous.isFinite, weightKg.isFinite else { return nil }
      let name = catalogue.find(ID(RecordID(exerciseId)))?.name ?? String(localized: "Movement")
      let past = String(localized: "Past \(GymReadout.weight(previous)) from \(dates.day(Instant(ms: previousAt), inSentence: true))",
                        comment: "The record a set beat: Past 100 from Sep 23, or Past 100 from yesterday")
      switch kind {
      case "e1rm": return (SpokenText("\(name) \(GymReadout.estimate(value))"), past)
      case "heaviest": return (SpokenText.set(SetTarget(reps: reps, weightKg: value)).within { "\(name) \($0)" }, past)
      case "reps-at-weight":
        return (SpokenText.load(weightKg).within {
          String(localized: "\(name) \(GymCount.of(reps, .rep)) at \($0)", comment: "A record of reps at a load, after the movement's name: Pull-up 10 reps at 12.5")
        }, past)
      default: return nil
      }
    }
  }
  struct Effort: Decodable, Sendable {
    let sets: Int
    let reps: Int
    let weightKg: Double
    var reading: SpokenText {
      SpokenText("\(sets) × \(reps) · \(GymReadout.weight(weightKg))",
                 spoken: "\(GymCount.of(sets, .set)), \(SpokenText.set(SetTarget(reps: reps, weightKg: weightKg)).spoken)")
    }
  }
  struct Planned: Decodable, Sendable {
    struct Target: Decodable, Sendable { let reps: Int?; let weightKg: Double? }
    let sets: [Target]
    init(from decoder: any Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      sets = try container.decodeIfPresent([Target].self, forKey: .sets) ?? []
    }
    enum CodingKeys: String, CodingKey { case sets }
    var scheme: [SetTarget] { sets.map { SetTarget(reps: $0.reps, weightKg: $0.weightKg) } }
    var top: Target? { sets.filter { $0.weightKg != nil }.max { $0.weightKg! < $1.weightKg! } ?? sets.first }
  }
  struct Movement: Decodable, Sendable {
    let exerciseId: String
    let now: Effort
    let before: Effort?
    let planned: Planned?
    // The plan the movement fell short of or, planned with none, the last time; nothing once it met its plan.
    var comparison: SpokenText? {
      if let planned, let top = planned.top {
        let short = top.reps.map { now.reps < $0 } == true && (top.weightKg.map { now.weightKg <= $0 } ?? true)
        guard short else { return nil }
        return SpokenText.scheme(planned.scheme).within { String(localized: "Planned \($0)", comment: "The finish receipt: the plan a movement fell short of, Planned 3 × 8 · 16") }
      }
      return before?.reading.within { String(localized: "Last time \($0)", comment: "The finish receipt: the same movement in the workout before, Last time 3 × 8 · 16") }
    }
  }
  struct Against: Decodable, Sendable { let movements: [Movement] }
  let record: Record?
  let against: Against?
  enum CodingKeys: String, CodingKey { case record, against }
  init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    record = try container.decodeIfPresent(Record.self, forKey: .record)
    against = try container.decodeIfPresent(Against.self, forKey: .against)
    if let record {
      guard record.value.isFinite,
            record.previous.map({ $0.isFinite }) ?? true,
            record.weightKg.isFinite, (1...500).contains(record.reps) else {
        throw DecodingError.dataCorruptedError(forKey: .record, in: container, debugDescription: "Invalid record numbers")
      }
    }
    for movement in against?.movements ?? [] {
      for effort in [movement.now, movement.before].compactMap({ $0 }) {
        guard effort.sets > 0, (1...500).contains(effort.reps), effort.weightKg.isFinite else {
          throw DecodingError.dataCorruptedError(forKey: .against, in: container, debugDescription: "Invalid effort numbers")
        }
      }
      for target in movement.planned?.sets ?? [] {
        guard target.reps.map({ (1...100).contains($0) }) ?? true,
              target.weightKg.map({ $0.isFinite }) ?? true else {
          throw DecodingError.dataCorruptedError(forKey: .against, in: container, debugDescription: "Invalid target numbers")
        }
      }
    }
  }
}

// The finish receipt (W.13), all of it one list: the outcome over the workout in one line, the record it set once the log
// has reviewed it, then a line per movement, the routine's switch ending them. Coach stands beside Done. A workout is
// discarded from its page or the log.
struct WorkoutReceipt: View {
  let gym: GymModel
  @Bindable var receipt: WorkoutReceiptData
  @Environment(\.dismiss) var dismiss
  @Environment(\.dynamicTypeSize) var typeSize
  @ScaledMetric(relativeTo: .headline) private var crownSpace = 22

  var body: some View {
    List {
      Group {
        head.listRowInsets(EdgeInsets()).listRowBackground(Color.clear).listRowSeparator(.hidden)
        if let record = receipt.review?.record?.lines(gym.catalogue, dates: gym.dates) {
          Section {
            HStack(spacing: RoomSpace.inset) {
              Image(systemName: "medal").font(.title2).foregroundStyle(GymPalette.record).accessibilityHidden(true)
              VStack(alignment: .leading, spacing: 2) {
                Text(record.record.text).font(.headline).foregroundStyle(GymPalette.record)
                Text(record.past).font(.subheadline).foregroundStyle(GymPalette.inkDim)
              }
            }.accessibilityElement(children: .ignore).accessibilityLabel(String(localized: "Personal record") + ", " + record.record.spoken + ", " + record.past)
              .accessibilityIdentifier("workout-receipt-record").modifier(RecordArrival())
          }
        }
        Section {
          ForEach(Array(receipt.lines.enumerated()), id: \.offset) { _, line in
            ReceiptLine(name: gym.catalogue.find(line.exerciseId)?.name ?? String(localized: "Movement"), line: line)
              .accessibilityIdentifier("workout-receipt-movement-\(line.exerciseId)")
          }
          routine
        }
        if receipt.reviewFailed {
          Section {
            RoomTransient(message: String(localized: "The log didn’t answer. The workout is saved."), room: .gym, actionTitle: String(localized: "Try again"),
                          actionIdentifier: "workout-review-retry") {
              gym.telemetry.event("gym_action", properties: ["screen": "receipt", "action": "retry"])
              Task { await receipt.loadReview(gym) }
            }
          }.listRowInsets(EdgeInsets()).listRowBackground(Color.clear).listRowSeparator(.hidden)
        }
      }.listRowBackground(GymPalette.card)
    }.listSectionSpacing(RoomSpace.panel).contentMargins(.top, RoomSpace.minimumTarget, for: .scrollContent)
      .disabled(gym.accountTransition)
      .modifier(GymPage())
      .reachBand(onSurface: true) { band }
      .presentationDetents([.large]).presentationDragIndicator(.hidden)
      .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": "receipt"]) }
      .task(id: gym.queuedFinishes.contains(receipt.session.id)) { await receipt.loadReview(gym) }
  }

  var head: some View {
    Section {
      VStack(spacing: RoomSpace.small) {
        Text(receipt.title).font(.largeTitle.bold()).foregroundStyle(GymPalette.ink).accessibilityAddTraits(.isHeader)
        Text(receipt.facts(gym.catalogue)).font(.body).foregroundStyle(GymPalette.inkDim).accessibilityIdentifier("workout-receipt-facts")
      }.multilineTextAlignment(.center).frame(maxWidth: .infinity)
      if receipt.suggestsKeep {
        Button {
          gym.telemetry.event("gym_setup_step", properties: ["screen": "receipt", "action": "keep"])
          gym.workout.handoff = .keep(receipt.session.id); dismiss()
        } label: {
          HStack(spacing: RoomSpace.related) {
            Image(systemName: "iphone").accessibilityHidden(true)
            Text("Only on this phone · \(Text("Keep it").foregroundStyle(GymPalette.accent))")
          }.font(.footnote).foregroundStyle(GymPalette.inkDim).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget)
        }.buttonStyle(.plain).accessibilityIdentifier("workout-keep")
      }
    }
  }

  // The switch, off until it is turned, saves this workout's plan to its routine when Done is taken. A routine that changed
  // since the start gives its place to a sentence; a workout whose start recorded no routine revision has neither.
  @ViewBuilder var routine: some View {
    if receipt.offersSave {
      Toggle("Save to \(receipt.routine)", isOn: $receipt.savesPlan).tint(GymPalette.accent).foregroundStyle(GymPalette.ink)
        .accessibilityIdentifier("workout-receipt-save-plan")
    } else if receipt.routineMoved || receipt.changes.offer == .routineChanged {
      Text("\(receipt.routine) changed since you started.").foregroundStyle(GymPalette.inkDim)
        .accessibilityIdentifier("workout-receipt-routine-changed")
    }
  }

  var band: some View {
    let stacked = typeSize.isAccessibilitySize
    let layout = stacked ? AnyLayout(VStackLayout(spacing: 12)) : AnyLayout(HStackLayout(spacing: 12))
    return VStack(spacing: 12) {
      if GymTransient(gym: gym).shown != nil { GymTransient(gym: gym) }
      layout {
        Button {
          gym.telemetry.event("gym_action", properties: ["screen": "workout", "action": "share"])
          gym.workout.handoff = .coach
          dismiss()
        } label: {
          HStack(spacing: 8) {
            Image("gym/coach-crown").renderingMode(.original).resizable().scaledToFit()
              .frame(width: crownSpace, height: crownSpace * 24 / 22)
              .frame(width: crownSpace, height: crownSpace).accessibilityHidden(true)
            Text("Coach")
          }.padding(.horizontal, RoomSpace.small).frame(maxWidth: stacked ? .infinity : nil, minHeight: 22)
        }
          .buttonStyle(RoomSecondaryStyle(room: .gym)).controlSize(.large).buttonBorderShape(.capsule)
          .accessibilityIdentifier("workout-share-coach")
          .accessibilityHint(gym.sharingNeedsSignIn ? "Sign in to continue" : gym.coachUnavailable ? "Coach is unavailable" : "Opens Coach to review this workout")
          .disabled(gym.coachUnavailable)
        Button {
          gym.telemetry.event("first_run_choice", properties: ["screen": "workout", "action": "close"])
          guard receipt.savePlan(gym) else { return }
          dismiss()
        } label: { Text("Done").frame(maxWidth: .infinity, minHeight: 22) }
          .buttonStyle(RoomPrimaryStyle(room: .gym)).accessibilityIdentifier("workout-done")
      }
    }.font(.headline).padding(.horizontal, RoomSpace.inset).padding(.top, RoomSpace.inset)
      .disabled(gym.accountTransition)
  }
}

// A movement on the receipt: its name, what changed in its plan in the accent and what it compares with in dim ink under
// it, and its reading trailing, or under the name where one line does not hold both sides.
struct ReceiptLine: View {
  let name: String
  let line: WorkoutReceiptData.Line

  var spoken: String {
    let reading = line.readings.isEmpty ? [] : [line.readings.map(\.spoken).joined(separator: SpokenText.then)]
    return ([name] + reading + line.changes.map(\.spoken) + [line.comparison?.spoken].compactMap { $0 }).joined(separator: ", ")
  }

  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: RoomSpace.inset) {
        VStack(alignment: .leading, spacing: 2) { title; notes }
        Spacer(minLength: 0)
        reading
      }
      VStack(alignment: .leading, spacing: 2) { title; reading; notes }.frame(maxWidth: .infinity, alignment: .leading)
    }.accessibilityElement(children: .ignore).accessibilityLabel(spoken)
  }

  var title: some View { Text(name).foregroundStyle(GymPalette.ink) }

  @ViewBuilder var reading: some View {
    if !line.readings.isEmpty { Text(line.readings.map(\.text).joined(separator: " › ")).font(.subheadline).foregroundStyle(GymPalette.inkDim) }
  }

  @ViewBuilder var notes: some View {
    if !line.changes.isEmpty { Text(line.changes.map(\.text).joined(separator: ", ")).font(.subheadline).foregroundStyle(GymPalette.accent) }
    if let comparison = line.comparison { Text(comparison.text).font(.subheadline).foregroundStyle(GymPalette.inkDim) }
  }
}

// A new record arrives with one gym/record pulse, never a burst; under Reduce Motion it fades in over 200 ms.
struct RecordArrival: ViewModifier {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var arrived = false

  func body(content: Content) -> some View {
    Group {
      if reduceMotion {
        content.opacity(arrived ? 1 : 0).roomMotion(arrived)
      } else {
        content.keyframeAnimator(initialValue: 0.0, trigger: arrived) { line, pulse in
          line.scaleEffect(1 + 0.04 * pulse, anchor: .leading).shadow(color: GymPalette.record, radius: 8 * pulse)
        } keyframes: { _ in
          SpringKeyframe(1, duration: 0.25)
          SpringKeyframe(0, duration: 0.45)
        }
      }
    }.onAppear { arrived = true }
  }
}
