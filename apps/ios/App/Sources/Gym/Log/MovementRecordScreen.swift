import SwiftUI
import DomainKit
import GymDomain

// A movement's record (R.11): its best estimate over the chart it comes from, then the records it holds, plainly listed.
struct MovementRecordScreen: View {
  let gym: GymModel
  let exerciseID: ID<Exercise>
  // The session a moment opened this Record at: the chart's window holds it and its point is marked.
  let selected: ID<Session>?
  @State private var window: ChartWindow
  @State var renaming = false
  var movement: Exercise? { gym.catalogue.find(exerciseID) }
  var progress: MovementProgress? { gym.logRecords?.progress.movement(exerciseID) }
  var syncing: Bool { !gym.isAnonymous && gym.log?.firstPullComplete == false }
  var all: Bool { window == .all }

  init(gym: GymModel, exerciseID: ID<Exercise>, selected: ID<Session>? = nil) {
    self.gym = gym; self.exerciseID = exerciseID; self.selected = selected
    let recent = gym.log.flatMap { log in gym.logRecords?.progress.movement(exerciseID).window(now: log.moment.now, zone: log.moment.zone) }
    let outside = selected.map { id in recent?.sessions.contains { $0.id == id } == false } ?? false
    _window = State(initialValue: outside ? .all : .recent)
  }

  var body: some View {
    List {
      if syncing && !gym.readFailed {
        ContentUnavailableView("Still syncing", systemImage: "arrow.triangle.2.circlepath",
                               description: Text("Your full training record needs a connection to finish syncing."))
          .recordPageRow()
      } else if let progress, let log = gym.log {
        let dates = gym.dates
        if progress.sessions.isEmpty && !gym.sets.contains(where: { $0.exerciseId == exerciseID }) {
          ContentUnavailableView {
            Label("Nothing logged yet", systemImage: "chart.xyaxis.line")
          } description: {
            Text("The first set you log lands here.").accessibilityIdentifier("gym-record-empty")
          }.recordPageRow()
        }
        if let headline = headline(progress, dates: dates) { headline.recordPageRow() }
        if !progress.estimates.isEmpty { strength(progress, log: log, dates: dates).recordPageRow(inset: RoomSpace.inset) }
        let records = records(progress, dates: dates)
        if !records.isEmpty {
          Text("Records").font(.subheadline.weight(.semibold)).foregroundStyle(GymPalette.inkDim).accessibilityAddTraits(.isHeader).recordPageRow()
          ForEach(Array(records.enumerated()), id: \.offset) { _, record in
            record.recordPageRow()
          }
        }
      }
    }.listStyle(.plain).contentMargins(.top, RoomSpace.small, for: .scrollContent).modifier(GymPage())
      .roomTitle(movement?.name ?? String(localized: "Movement"), subtitle: movement.map { MovementEquipment($0).title })
      .gymTabBar()
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Button("Edit") { renaming = true }.accessibilityIdentifier("gym-record-rename")
            .disabled(gym.readFailed || gym.accountTransition || movement == nil)
        }
      }
      .reachBand { GymTransient(gym: gym, errorIdentifier: "gym-log-error") }
      .sheet(isPresented: $renaming) { if let movement { RenameMovementSheet(gym: gym, exercise: movement) } }
      .onAppear {
        gym.telemetry.event("gym_screen_viewed", properties: ["screen": "record"])
        if selected != nil { gym.telemetry.event("gym_moment_opened", properties: [:]) }
      }
      .accessibilityIdentifier("gym-movement-record")
  }

  // The chart over its window's menu; a window with too few estimates to draw says what it holds instead.
  @ViewBuilder func strength(_ progress: MovementProgress, log: TrainingLog, dates: GymDate) -> some View {
    let display = all ? progress : progress.window(now: log.moment.now, zone: log.moment.zone)
    let holding = GymCount.of(display.sessions.count, .workout)
    let points = display.logPlotPoints(dates)
    if display.hasChart(in: log.moment.zone), let first = points.first {
      LogDatedChart(points: points, from: all ? first.date : LogPresentation.date(MovementProgress.windowStart(now: log.moment.now, zone: log.moment.zone)),
                    through: log.moment.now.date, series: .strength, dates: dates, window: $window, holding: holding,
                    bestID: progress.best?.id.description, selected: selected?.description)
        .accessibilityIdentifier("gym-record-chart")
    } else {
      VStack(alignment: .leading, spacing: RoomSpace.small) {
        Group {
          if let best = display.best, best.id != progress.best?.id, let estimate = best.fact.estimate, let value = estimate.e1rm {
            Text("Best in 12 weeks: \(GymReadout.estimate(value)), from \(GymReadout.effort(weightKg: estimate.weightKg, reps: estimate.reps)).")
              .foregroundStyle(GymPalette.ink)
          }
          if display.isComplete && display.estimatesComplete && display.estimates.isEmpty {
            Text("No eligible estimate in this window.").foregroundStyle(GymPalette.inkDim)
          }
        }.font(.subheadline).padding(.horizontal, RoomSpace.inset)
        ChartWindowRow(series: .strength, window: $window, holding: holding)
      }
    }
  }

  // The page's one number: the best estimate or, for a movement no estimate is drawn from, the heaviest load lifted.
  func headline(_ progress: MovementProgress, dates: GymDate) -> RecordHeadline? {
    if let best = progress.best, let value = best.fact.estimate?.e1rm {
      return RecordHeadline(value: String(localized: "\(GymReadout.estimatedWeight(value)) kg"),
                            line: String(localized: "Estimated best · \(dates.subtitle(best.startedAt))", comment: "Under a movement's best estimated load: Estimated best · Fri, 23 Oct"))
    }
    return loaded(progress).map { heaviest in
      RecordHeadline(value: String(localized: "\(GymReadout.weight(heaviest.fact.heaviest.weightKg)) kg"), line: Self.heaviest(dates.subtitle(heaviest.startedAt)))
    }
  }

  // Under the chart, the heaviest load where the number is not it, then each best an estimate has passed since, newest
  // first; a set that is both is told once.
  func records(_ progress: MovementProgress, dates: GymDate) -> [RecordRow] {
    guard let best = progress.best else { return [] }
    let heaviest = loaded(progress)
    let heaviestRow = heaviest.map { point in
      RecordRow(value: GymReadout.effort(weightKg: point.fact.heaviest.weightKg, reps: point.fact.heaviest.reps), line: Self.heaviest(dates.day(point.startedAt)))
    }

    let earlier = progress.records.reversed().filter { $0.id != best.id && $0.fact.estimate?.setId != heaviest?.fact.heaviest.setId }
    let earlierRows = earlier.compactMap { point in
      point.fact.estimate.map { RecordRow(value: GymReadout.effort(weightKg: $0.weightKg, reps: $0.reps), line: dates.day(point.startedAt)) }
    }
    return [heaviestRow].compactMap { $0 } + earlierRows
  }

  // The workout of the heaviest load, once a load is on it.
  func loaded(_ progress: MovementProgress) -> MovementProgress.Point? { progress.heaviest.flatMap { $0.fact.heaviest.weightKg == 0 ? nil : $0 } }

  static func heaviest(_ day: String) -> String {
    String(localized: "Heaviest · \(day)", comment: "The heaviest load of a movement, and when it was lifted: Heaviest · 9 Oct")
  }
}
