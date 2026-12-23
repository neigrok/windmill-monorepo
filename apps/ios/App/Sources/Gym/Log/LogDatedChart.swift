import SwiftUI
import UIKit
import DomainKit
import GymDomain

struct LogPlotPoint: Identifiable, Equatable {
  let id: String
  let date: Date
  let value: Double
  let label: String
}

// A dated series of dots drawn across its window, with its window row under it: the window's menu beside how much it holds
// or, while a finger scrubs, the reading of the point under the scrub rule. The plot pans across a window wider than the
// screen, its month ticks moving with it.
struct LogDatedChart: View {
  // What the dots are: a workout's estimated strength in plate loads, or a typed bodyweight to one decimal.
  enum Series {
    case strength, bodyweight
    var gapDays: Int { self == .strength ? MovementProgress.gapDays : Bodyweight.gapDays }
    var axisStep: Double { self == .strength ? 5 : 0.1 }
    var title: String { self == .strength ? String(localized: "Estimated strength chart") : String(localized: "Bodyweight chart") }
    var earlier: String { self == .strength ? String(localized: "Earlier workout") : String(localized: "Earlier weigh-in") }
    var later: String { self == .strength ? String(localized: "Later workout") : String(localized: "Later weigh-in") }
    // The recent stretch its window menu offers beside All, and that menu.
    var recent: String {
      self == .strength ? String(localized: "12 weeks", comment: "A chart's window: its last 12 weeks, beside All")
        : String(localized: "90 days", comment: "A chart's window: its last 90 days, beside All")
    }
    var menu: String { self == .strength ? "gym-record-window" : "gym-bodyweight-window" }
    // A stretch of the chart with no dot in it, *no workout · Sep 2 – Sep 30*.
    func gap(_ from: String, _ to: String) -> String {
      self == .strength ? String(localized: "no workout · \(from) – \(to)") : String(localized: "no weigh-in · \(from) – \(to)")
    }
  }
  static let plotHeight: CGFloat = 176
  let points: [LogPlotPoint]
  let from: Date
  let through: Date
  let series: Series
  let dates: GymDate
  let holding: String
  let bestID: String?
  let selected: String?
  @Binding var window: ChartWindow
  @State var inspected: String?
  @State var revealID: String?
  @State var clearing: Task<Void, Never>?
  @State var viewportGeometry: ScrollGeometry?

  // `selected` opens the chart at that point, ringed, with the window row under it as it stands.
  init(points: [LogPlotPoint], from: Date, through: Date, series: Series, dates: GymDate, window: Binding<ChartWindow>, holding: String,
       bestID: String? = nil, selected: String? = nil) {
    self.points = points; self.from = from; self.through = through; self.series = series
    self.dates = dates; _window = window; self.holding = holding; self.bestID = bestID; self.selected = selected
  }
  var ordered: [LogPlotPoint] { points.filter { $0.value.isFinite }.sorted { $0.date == $1.date ? $0.id < $1.id : $0.date < $1.date } }
  // The ringed point: the one a finger inspects, else the one the chart opened at.
  var marked: String? { inspected ?? selected }
  var axis: ClosedRange<Double> { Self.axis(points.map(\.value), step: series.axisStep) }
  var low: Double { axis.lowerBound }
  var high: Double { axis.upperBound }
  var ticks: [Double] { [high, Self.middle(low, high), low] }
  var gaps: [(LogPlotPoint, LogPlotPoint)] {
    zip(ordered, ordered.dropFirst()).filter { LogPresentation.day($0.date).days(until: LogPresentation.day($1.date)) > series.gapDays }
  }
  // The first of every month inside the window, where its tick stands.
  var months: [LocalDay] {
    let first = LogPresentation.day(from), last = LogPresentation.day(through)
    var month = LocalDay("\(first.text.prefix(7))-01")!, result: [LocalDay] = []
    while month <= last {
      if month >= first { result.append(month) }
      month = month.adding(days: 32); month = LocalDay("\(month.text.prefix(7))-01")!
    }
    return result
  }
  // Where the plot first rests: on the selected point's place across the window, else at its latest end.
  var anchor: UnitPoint {
    guard let point = ordered.first(where: { $0.id == selected }) else { return .trailing }
    return UnitPoint(x: min(1, max(0, point.date.timeIntervalSince(from) / max(1, through.timeIntervalSince(from)))), y: 0.5)
  }
  var visibleDates: ClosedRange<Date> {
    guard let viewportGeometry else { return from...through }
    return dateInterval(in: viewportGeometry.visibleRect, contentWidth: viewportGeometry.contentSize.width)
  }

  var body: some View {
    let height = Self.plotHeight
    VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .top, spacing: 8) {
        ZStack(alignment: .topLeading) {
          VStack(alignment: .leading) { ForEach(ticks, id: \.self) { Text(GymReadout.weight($0)) } }.hidden()
          ForEach(ticks, id: \.self) { value in
            Text(GymReadout.weight(value)).fixedSize().frame(height: 14).offset(y: y(value, height: height) - 7)
          }
        }.font(.caption2).foregroundStyle(GymPalette.inkDim).frame(minWidth: 24, maxHeight: height, alignment: .topLeading)
          .frame(height: height, alignment: .top).accessibilityHidden(true)
        GeometryReader { geometry in
          let width = max(geometry.size.width, CGFloat(Set(points.map(\.date)).count) * 12), marked = marked
          ScrollViewReader { proxy in
          ScrollView(.horizontal) {
            VStack(alignment: .leading, spacing: 4) {
              Canvas { context, size in
                for value in ticks {
                  var grid = Path(); grid.move(to: CGPoint(x: 0, y: y(value, height: size.height)))
                  grid.addLine(to: CGPoint(x: size.width, y: y(value, height: size.height)))
                  context.stroke(grid, with: .color(GymPalette.line), lineWidth: 1)
                }
                if let point = ordered.first(where: { $0.id == inspected }) {
                  var rule = Path(); rule.move(to: CGPoint(x: position(point, size: size).x, y: 0))
                  rule.addLine(to: CGPoint(x: position(point, size: size).x, y: size.height))
                  context.stroke(rule, with: .color(GymPalette.inkFaint), lineWidth: 1)
                }
                for point in ordered {
                  let center = position(point, size: size)
                  let dot = CGRect(x: center.x - 3.5, y: center.y - 3.5, width: 7, height: 7)
                  context.fill(Path(ellipseIn: dot), with: .color(point.id == bestID ? GymPalette.record : GymPalette.accent))
                  if point.id == marked { context.stroke(Path(ellipseIn: dot.insetBy(dx: -5, dy: -5)), with: .color(GymPalette.ink), lineWidth: 1.5) }
                }
              }.frame(width: width, height: height).contentShape(Rectangle())
              .overlay {
                ZStack(alignment: .topLeading) {
                  ForEach(ordered) { point in
                    Color.clear.frame(width: 1, height: 1).accessibilityElement().accessibilityHidden(false)
                      .accessibilityLabel(point.label).id(point.id).position(position(point, size: CGSize(width: width, height: height)))
                  }
                }.allowsHitTesting(false)
              }
              ZStack(alignment: .topLeading) {
                ForEach(months, id: \.self) { month in
                  Text(dates.monthTick(month)).fixedSize().offset(x: x(LogPresentation.date(month), width: width))
                }
              }.font(.caption2).foregroundStyle(GymPalette.inkDim).frame(width: width, height: 14, alignment: .topLeading)
                .accessibilityHidden(true)
            }
          }.frame(width: geometry.size.width, height: height + 18).contentShape(Rectangle()).clipped()
            .simultaneousGesture(LongPressGesture(minimumDuration: 0.3).sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .local))
              .onChanged { value in
                guard case .second(true, let drag) = value, let drag else { return }
                clearing?.cancel()
                let size = CGSize(width: width, height: height)
                let x = drag.location.x + (viewportGeometry?.visibleRect.minX ?? 0)
                inspected = ordered.min { abs(position($0, size: size).x - x) < abs(position($1, size: size).x - x) }?.id
              }.onEnded { _ in
                clearing?.cancel()
                clearing = Task { try? await Task.sleep(for: .milliseconds(1500)); if !Task.isCancelled { inspected = nil } }
              })
            .defaultScrollAnchor(anchor).scrollIndicators(.hidden)
            .accessibilityIdentifier("gym-chart-viewport")
            .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { _, geometry in viewportGeometry = geometry }
            .onChange(of: revealID) { _, id in if let id { proxy.scrollTo(id, anchor: .center) } }
          }
        }.frame(height: height + 18).contentShape(Rectangle()).clipped()
      }
      // The axis words hold a size their 14 pt rows fit whole; the headline, the scrub reading and VoiceOver say the values.
      .dynamicTypeSize(...DynamicTypeSize.xLarge)
      .overlay(alignment: .bottom) {
        let first = day(visibleDates.lowerBound), last = day(visibleDates.upperBound)
        Color.clear.frame(height: 1)
          .accessibilityElement(children: .ignore).accessibilityLabel("Visible dates")
          .accessibilityValue("\(first) – \(last)").accessibilityIdentifier("gym-chart-dates")
      }
      ForEach(Array(gaps.enumerated()), id: \.offset) { _, gap in
        Text(series.gap(day(gap.0.date), day(gap.1.date)))
          .font(.caption).foregroundStyle(GymPalette.inkDim).padding(.horizontal, RoomSpace.inset)
      }
      let reading = ordered.first { $0.id == inspected }
      ChartWindowRow(series: series, window: $window, holding: holding, reading: reading?.label, best: reading != nil && reading?.id == bestID)
    }.contentShape(Rectangle()).clipped().accessibilityElement(children: .contain)
      .accessibilityLabel(series.title)
      .accessibilityValue((ordered.first { $0.id == marked } ?? ordered.last)?.label ?? String(localized: "No points"))
      .accessibilityAction(named: Text(series.earlier)) { step(-1) }
      .accessibilityAction(named: Text(series.later)) { step(1) }
      .sensoryFeedback(.selection, trigger: inspected)
      .onDisappear { clearing?.cancel() }
      .onChange(of: points) { _, _ in clearing?.cancel(); inspected = nil }
  }

  // Bounds follow the series' step while that step is representable at the logged magnitude.
  static func axis(_ values: [Double], step: Double) -> ClosedRange<Double> {
    let finite = values.filter(\.isFinite)
    guard let lowest = finite.min(), let highest = finite.max() else { return 0...(step * 2) }
    let reach = max(step, 1), middle = middle(lowest, highest)
    let lower = min(lowest, middle - reach), upper = max(highest, middle + reach)
    let roundedBottom = (lower / step + 1e-9).rounded(.down) * step
    let roundedTop = (upper / step - 1e-9).rounded(.up) * step
    var bottom = roundedBottom.isFinite ? min(lowest, roundedBottom) : lower
    var top = roundedTop.isFinite ? max(highest, roundedTop) : upper
    let count = ((top - bottom) / step).rounded()
    if count.isFinite && count.truncatingRemainder(dividingBy: 2) == 1 && (top + step).isFinite { top += step }
    if Self.middle(bottom, top) <= bottom || Self.middle(bottom, top) >= top {
      let below = bottom.nextDown, above = top.nextUp
      if below.isFinite { bottom = below }
      if above.isFinite { top = above }
      if !below.isFinite { top = top.nextUp }
      if !above.isFinite { bottom = bottom.nextDown }
    }
    return bottom...top
  }

  static func middle(_ low: Double, _ high: Double) -> Double {
    let sum = low + high
    return sum.isFinite ? sum / 2 : low / 2 + high / 2
  }

  func dateInterval(in viewport: CGRect, contentWidth: CGFloat) -> ClosedRange<Date> {
    let width = max(1, contentWidth - 12), span = max(0, through.timeIntervalSince(from))
    let leading = min(1, max(0, (viewport.minX - 6) / width))
    let trailing = min(1, max(leading, (viewport.maxX - 6) / width))
    return from.addingTimeInterval(span * leading)...from.addingTimeInterval(span * trailing)
  }

  func day(_ date: Date) -> String { dates.day(Instant(date)) }

  func x(_ date: Date, width: CGFloat) -> CGFloat {
    let span = max(1, through.timeIntervalSince(from))
    return 6 + min(1, max(0, date.timeIntervalSince(from) / span)) * max(0, width - 12)
  }
  func y(_ value: Double, height: CGFloat) -> CGFloat {
    let span = high - low
    let scale = max(abs(low), abs(high))
    let fraction = span.isFinite ? (high - value) / max(series.axisStep, span)
      : (high / scale - value / scale) / (high / scale - low / scale)
    return 6 + min(1, max(0, fraction)) * max(0, height - 12)
  }
  func position(_ point: LogPlotPoint, size: CGSize) -> CGPoint {
    CGPoint(x: x(point.date, width: size.width), y: y(point.value, height: size.height))
  }
  func step(_ direction: Int) {
    guard !ordered.isEmpty else { return }
    let index = ordered.firstIndex { $0.id == marked } ?? ordered.count - 1
    let next = ordered[min(ordered.count - 1, max(0, index + direction))]
    inspected = next.id; revealID = next.id
  }
}

// A chart's span: its recent stretch or everything logged.
enum ChartWindow: Hashable {
  case recent, all

  func title(_ series: LogDatedChart.Series) -> String {
    self == .recent ? series.recent : String(localized: "All", comment: "A chart's window: everything logged")
  }
}

// The row under a chart, there while the window holds too little to draw one: the window's menu, *12 weeks* or *All*, and
// trailing how much it holds, *28 workouts*, which a scrubbed point's reading takes the place of.
struct ChartWindowRow: View {
  let series: LogDatedChart.Series
  @Binding var window: ChartWindow
  let holding: String
  var reading: String?
  var best = false
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let stacked = typeSize.isAccessibilitySize
    let layout = stacked ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout(spacing: RoomSpace.inset))
    layout {
      Menu {
        Picker("Window", selection: $window) {
          ForEach([ChartWindow.recent, .all], id: \.self) { Text($0.title(series)) }
        }
      } label: {
        HStack(spacing: 6) {
          Text(window.title(series))
          Image(systemName: "chevron.down").font(.caption.weight(.semibold))
        }.frame(minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
      }.buttonStyle(.plain).foregroundStyle(GymPalette.accent).fixedSize()
        .accessibilityLabel(String(localized: "Window", comment: "The chart's window menu, read by VoiceOver: the stretch of time the chart shows"))
        .accessibilityValue(window.title(series)).accessibilityIdentifier(series.menu)
      Text(reading ?? holding).foregroundStyle(best ? GymPalette.record : reading == nil ? GymPalette.inkDim : GymPalette.ink)
        .multilineTextAlignment(stacked ? .leading : .trailing).frame(maxWidth: .infinity, alignment: stacked ? .leading : .trailing)
        .accessibilityIdentifier(reading == nil ? "gym-chart-holding" : "gym-chart-reading")
    }.font(.subheadline).padding(.horizontal, RoomSpace.inset)
  }
}

// What a dated record's page opens on (R.11, R.12): one number, and the day it was reached.
struct RecordHeadline: View {
  let value: String
  let line: String

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(value).font(.largeTitle.bold()).foregroundStyle(GymPalette.ink)
      Text(line).font(.subheadline).foregroundStyle(GymPalette.inkDim)
    }.accessibilityElement(children: .combine)
  }
}

// An earlier record under the chart: what was reached, its day trailing.
struct RecordRow: View {
  let value: String
  let line: String

  var body: some View {
    LabeledContent {
      Text(line).font(.subheadline).foregroundStyle(GymPalette.inkDim)
    } label: { Text(value).foregroundStyle(GymPalette.ink) }
      .accessibilityElement(children: .combine)
  }
}

extension View {
  // A line of a record's page, on the canvas with no card or rule: its words 32 pt from the edges, the chart 16.
  func recordPageRow(inset: CGFloat = RoomSpace.inset * 2) -> some View {
    listRowInsets(EdgeInsets(top: RoomSpace.related, leading: inset, bottom: RoomSpace.related, trailing: inset))
      .listRowBackground(Color.clear).listRowSeparator(.hidden)
  }
}

extension MovementProgress {
  func logPlotPoints(_ dates: GymDate) -> [LogPlotPoint] {
    estimates.compactMap { point in
      guard let fact = point.fact.estimate, let value = fact.e1rm else { return nil }
      return LogPlotPoint(id: point.id.description, date: point.startedAt.date, value: value,
        label: String(localized: "\(GymReadout.estimatedWeight(value)) kg est · \(dates.day(point.startedAt)) · \(GymReadout.effort(weightKg: fact.weightKg, reps: fact.reps))"))
    }
  }
}
