import SwiftUI
import DomainKit
import RoadmapDomain
import RoadmapLayout
import SyncCore

// A proposal in the conversation and its review (Roadmap · iOS 11.9 to 11.15, 11.24, F.33, F.34): the card in the thread,
// which never applies, and the one review sheet, with the Graph drawing the changes, Changes one segment away, and Reject and
// Apply at its foot, Apply the sheet's one fill. Once applied the same sheet is its record, with nothing at its foot. The words
// are the shared ones (`ProposalWords`), made from the review's facts.

// The card (11.9): its changes counted and the first three by their symbols, then Reject and Review while it is pending; once
// decided, the changes stay with one quiet line and no buttons (11.9b, 11.13, 11.14, 11.24), and an applied card opens its
// record (F.33).
struct CoachProposalCard: View {
  // What the card says of a proposal: how many changes it holds, the first of them, each by its symbol and its line, and how
  // it was decided.
  nonisolated struct Content: Equatable, Sendable {
    struct Change: Equatable, Sendable {
      let symbol: String
      let line: String
    }

    let id: ID<CoachProposal>
    let count: Int
    let first: [Change]
    let outcome: ProposalWords.Outcome?

    @MainActor init(_ proposal: RoadmapCoach.Proposal) {
      id = proposal.record.id
      count = proposal.rows.count
      first = proposal.rows.prefix(CoachProposalCard.shown).map { Change(symbol: CoachProposalCard.symbol($0), line: ProposalWords.headline($0).0) }
      outcome = proposal.outcome
    }
  }

  let coach: RoadmapCoach
  let content: Content
  static let shown = 3
  @Environment(\.dynamicTypeSize) private var typeSize
  // The column the changes' symbols stand in, so their words start on one line (F.13).
  @ScaledMetric(relativeTo: .subheadline) private var symbols = 18.0

  var body: some View {
    if content.outcome == .applied {
      Button { coach.openRecord(content.id) } label: { card }.buttonStyle(.plain).accessibilityIdentifier("roadmap-coach-proposal")
    } else {
      card.accessibilityElement(children: .contain).accessibilityIdentifier("roadmap-coach-proposal")
    }
  }

  var card: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(ProposalWords.count(content.count)).font(.headline).foregroundStyle(RoadmapPalette.ink)
      changes
      if let outcome = content.outcome { decided(outcome) } else { decisions }
    }
    .padding(RoomSpace.inset).frame(maxWidth: .infinity, alignment: .leading)
    .background(RoadmapPalette.card, in: .card).overlay { RoundedRectangle.card.strokeBorder(RoadmapPalette.line) }
  }

  var changes: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      ForEach(Array(content.first.enumerated()), id: \.offset) { _, change in
        HStack(alignment: .firstTextBaseline, spacing: 10) {
          Image(systemName: change.symbol).foregroundStyle(RoadmapPalette.inkDim).frame(width: symbols).accessibilityHidden(true)
          Text(change.line).foregroundStyle(RoadmapPalette.ink)
        }
      }
      if content.count > Self.shown {
        Text(ProposalWords.more(content.count - Self.shown)).foregroundStyle(RoadmapPalette.inkDim).padding(.leading, symbols + 10)
      }
    }.font(.subheadline)
  }

  // Reject and Review in one quiet fill, the card's well, and only Review's words in the accent (F.13), Review trailing;
  // stacked at the accessibility sizes, Review first (12.4). The fill is the style's tint, which `.bordered` would thin.
  var decisions: some View {
    Group {
      if typeSize.isAccessibilitySize {
        VStack(spacing: RoomSpace.related) { review; reject }
      } else {
        HStack(spacing: RoomSpace.related) { reject; review }
      }
    }.buttonStyle(.borderedProminent).buttonBorderShape(.capsule).tint(RoadmapPalette.sunken)
  }

  var reject: some View {
    Button { coach.reject(content.id, from: .card) } label: { Text("Reject").frame(maxWidth: .infinity) }
      .foregroundStyle(RoadmapPalette.ink).accessibilityIdentifier("roadmap-coach-reject")
  }

  var review: some View {
    Button { coach.review(content.id) } label: { Text("Review").frame(maxWidth: .infinity) }
      .foregroundStyle(RoadmapPalette.accent).accessibilityIdentifier("roadmap-coach-review")
  }

  @ViewBuilder func decided(_ outcome: ProposalWords.Outcome) -> some View {
    switch outcome {
    case .applied:
      HStack {
        Label {
          Text(ProposalWords.outcome(outcome)).foregroundStyle(RoadmapPalette.inkDim)
        } icon: {
          Image(systemName: "checkmark.circle.fill").symbolRenderingMode(.palette).foregroundStyle(RoadmapPalette.card, RoadmapPalette.accent)
            .accessibilityHidden(true)
        }
        Spacer()
        DoorChevron(room: .roadmap)
      }.font(.footnote.weight(.semibold))
    case .undone:
      Label(ProposalWords.outcome(outcome), systemImage: "arrow.uturn.backward").font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim)
        .accessibilityIdentifier("roadmap-coach-proposal-outcome")
    default:
      Text(ProposalWords.outcome(outcome)).font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim)
        .accessibilityIdentifier("roadmap-coach-proposal-outcome")
    }
  }

  // A row's symbol, by what it does first, as its line says it.
  static func symbol(_ row: ProposalReview.Row) -> String {
    if row.subject == .kind { return "tag" }
    if row.added { return "plus" }
    if !row.parts.isEmpty { return "square.split.2x1" }
    if row.removed { return "minus.circle" }
    if !row.merged.isEmpty { return "arrow.triangle.merge" }
    if !row.requires.isEmpty || !row.drops.isEmpty { return "link" }
    if row.renamed != nil || row.described != nil || row.linksChanged { return "pencil" }
    if row.kind != nil { return "paintpalette" }
    return "checkmark.circle"
  }
}

// The review sheet (11.10, 11.11, 11.11b, 11.11c, 11.14b, 11.14d): the roadmap's name over how many changes, Graph and
// Changes one segment apart, a band saying why nothing was written where it says so, and Reject and Apply in the room's foot,
// never in a toolbar, under the room's own band. An applied proposal's record (F.34) says how many changes it made, opens on
// Changes and offers nothing.
struct CoachReviewSheet: View {
  enum Segment: Hashable {
    case graph, changes
  }

  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  @State private var segment: Segment
  @Environment(\.dynamicTypeSize) private var typeSize

  init(coach: RoadmapCoach, roadmap: RoadmapModel) {
    self.coach = coach
    self.roadmap = roadmap
    segment = coach.reviewed?.isRecord == true ? .changes : .graph
  }

  var body: some View {
    let proposal = coach.reviewed
    NavigationStack {
      VStack(spacing: 0) {
        Picker("View", selection: $segment) {
          Text("Graph").tag(Segment.graph)
          Text("Changes").tag(Segment.changes)
        }.pickerStyle(.segmented).padding(.horizontal, RoomSpace.inset).padding(.vertical, 8).accessibilityIdentifier("roadmap-review-segment")
        if let proposal {
          switch segment {
          case .graph: ReviewGraph(review: proposal.review, of: proposal.record.treeId ?? "", roadmap: roadmap)
          case .changes: ReviewChanges(coach: coach, proposal: proposal)
          }
        } else {
          Spacer()
        }
      }
      .background(RoadmapPalette.canvas)
      .navigationBarTitleDisplayMode(.inline)
      .roomTitle(proposal.map { roadmap.title(of: $0.record.treeId ?? "") } ?? "", subtitle: proposal.map(ProposalWords.title) ?? "")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          SheetClose(word: "Close") { coach.closeReview() }.tint(RoadmapPalette.ink).accessibilityIdentifier("roadmap-review-close")
        }
      }
      .roadmapFoot(roadmap, inSheet: true) { if let proposal, !proposal.isRecord { foot(proposal) } }
    }
    .tint(RoadmapPalette.accent)
    .sensoryFeedback(.warning, trigger: coach.reviewing?.refused) { _, refused in refused != nil }
  }

  // The band's reason, where there is one, over Reject and Apply: over changes that no longer fold, out of date, the steps that
  // went or that the roadmap changed, with nothing offered (11.11c); a proposal decided otherwise meanwhile says how, and
  // nothing is offered; one the review's opening or its last Apply could not write says why, with Apply on but where the
  // roadmap is gone (11.14b, 11.14d).
  @ViewBuilder func foot(_ proposal: RoadmapCoach.Proposal) -> some View {
    let refused = coach.reviewing?.refused
    let changed = proposal.deleted.isEmpty ? ProposalWords.outcome(.stale) : ProposalWords.deleted(proposal.deleted)
    let reason = proposal.state == .stale ? changed : proposal.outcome.map(ProposalWords.outcome) ?? refused.map(ProposalWords.refused)
      ?? (proposal.review == nil ? changed : nil)
    VStack(spacing: RoomSpace.related) {
      if let reason {
        RoomTransient(message: reason, room: .roadmap, type: .subheadline).accessibilityIdentifier("roadmap-review-band")
      }
      // At the accessibility sizes Apply stands over Reject, each at the full width (12.4).
      if proposal.state == .pending && (proposal.review != nil || refused != nil) {
        if typeSize.isAccessibilitySize {
          VStack(spacing: RoomSpace.related) { apply(proposal, off: refused == .gone); reject(proposal) }
        } else {
          HStack(spacing: RoomSpace.related) { reject(proposal); apply(proposal, off: refused == .gone) }
        }
      }
    }.padding(.horizontal, RoomSpace.inset).padding(.vertical, 8).background(RoadmapPalette.canvas)
  }

  func reject(_ proposal: RoadmapCoach.Proposal) -> some View {
    Button { coach.reject(proposal.record.id, from: .review) } label: { Text("Reject").frame(maxWidth: .infinity) }
      .modifier(GlassPlain()).accessibilityIdentifier("roadmap-review-reject")
  }

  func apply(_ proposal: RoadmapCoach.Proposal, off: Bool) -> some View {
    Button { coach.apply(proposal.record.id) } label: { Text("Apply").frame(maxWidth: .infinity) }
      .buttonStyle(RoomPrimaryStyle(room: .roadmap)).disabled(off).accessibilityIdentifier("roadmap-review-apply")
  }
}

// The Graph segment (11.10): the roadmap's own picture over the union the review reads, each step and link it adds, changes or
// removes marked, with the legend under it. Over changes that no longer fold, the copy as it stands, unmarked (11.11c).
// Its marks and its JSON are made from every step of the roadmap, so they are made as the review changes: what a finger
// moves is `ReviewGraphCanvas`, which draws itself again and none of this.
struct ReviewGraph: View {
  let review: ProposalReview?
  let treeId: String
  let roadmap: RoadmapModel
  @State private var graph: RoadmapGraph

  init(review: ProposalReview?, of treeId: String, roadmap: RoadmapModel) {
    self.review = review
    self.treeId = treeId
    self.roadmap = roadmap
    graph = RoadmapFixture.graph(reports: roadmap.graph.reports)
  }

  var body: some View {
    VStack(spacing: 12) {
      ReviewGraphCanvas(graph: graph, marks: review.map(GraphMarks.init) ?? .none)
        .overlay {
          Color.clear.allowsHitTesting(false).accessibilityElement().accessibilityLabel("Graph")
            .accessibilityValue(Text(ProposalWords.count(review?.rows.count ?? 0))).accessibilityIdentifier("roadmap-review-graph")
        }
      if review != nil { legend }
    }
    .padding(.bottom, 8)
    .task(id: read) { graph.show(.steps(steps), of: "review " + treeId) }
  }

  // The review as its JSON, which tells a changed review from the one drawn.
  var read: JSON? {
    guard let review else { return nil }
    graph.measured?(.reviewRead(steps: review.steps.count))
    return review.json
  }

  // The union's steps as the layout seats them: each with the stamp of its creation the copy holds, a step the set adds with
  // none, seated in free room near the steps it links to with its caption leading; over changes that no longer fold, the
  // roadmap as the copy holds it.
  var steps: GraphPicture.Steps {
    let tree = roadmap.account.trees.first { $0.id == treeId }
    guard let review else { return tree.flatMap { roadmap.account.graph($0.id) }.map(GraphPicture.Steps.init(of:)) ?? GraphPicture.Steps(seated: [], done: []) }
    let seated = review.steps.map { step in
      GraphPicture.Seated(id: UTF16Text(step.id), label: UTF16Text(step.label), ord: UTF16Text(step.ord), born: tree?.step(step.id)?.born ?? .unset,
                          follows: step.follows.map { UTF16Text($0.id) }, hue: UTF16Text(step.color))
    }
    let proposed = review.steps.filter { $0.mark == .added && tree?.step($0.id) == nil }
    return GraphPicture.Steps(seated: seated, done: review.steps.map(\.done), proposed: proposed.map { UTF16Text($0.id) })
  }

  // The legend under the picture: what each mark means, on one line where it fits, else one mark to a line.
  var legend: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 14) { marks }
      VStack(alignment: .leading, spacing: 6) { marks }
    }
    .font(.footnote).foregroundStyle(RoadmapPalette.inkDim).symbolRenderingMode(.hierarchical).tint(RoadmapPalette.accent)
    .labelStyle(ReviewLegendStyle())
  }

  @ViewBuilder var marks: some View {
    Label("Added", systemImage: "plus.circle.fill")
    Label("Changed", systemImage: "pencil.circle.fill")
    Label("Removed", systemImage: "minus.circle.fill").foregroundStyle(RoadmapPalette.inkDim)
    Label { Text("New link") } icon: {
      Canvas { context, size in
        var line = Path()
        line.move(to: CGPoint(x: 0, y: size.height / 2))
        line.addLine(to: CGPoint(x: size.width, y: size.height / 2))
        context.stroke(line, with: .color(RoadmapPalette.accent), style: StrokeStyle(lineWidth: 2, dash: [4, 3]))
      }.frame(width: 18, height: 10)
    }
  }
}

// The review's picture under a person's fingers: one finger pans and a pinch zooms about the point it began at, as on the
// room's Graph.
struct ReviewGraphCanvas: View {
  let graph: RoadmapGraph
  let marks: GraphMarks
  @GestureState private var dragged: CGSize?
  @GestureState private var pinched: Double?

  var body: some View {
    GeometryReader { space in
      GraphSurface(picture: graph.picture, camera: graph.camera, captions: graph.captions, selected: nil, marks: marks, pinched: graph.pinched,
                   crowd: graph.crowd) { _ in }
        .gesture(moves)
        .accessibilityHidden(true)
        .onChange(of: [space.size.width, space.size.height], initial: true) {
          graph.resize(Viewport(width: space.size.width, height: space.size.height), under: Insets())
        }
    }
    .onChange(of: dragged == nil && pinched == nil) { _, still in if still { graph.rest() } }
  }

  var moves: some Gesture {
    DragGesture(minimumDistance: 0).updating($dragged) { value, state, _ in
      let last = state ?? .zero
      graph.pan(by: CGSize(width: value.translation.width - last.width, height: value.translation.height - last.height))
      state = value.translation
    }.simultaneously(with: MagnifyGesture().updating($pinched) { value, state, _ in
      graph.zoom(by: value.magnification / (state ?? 1), about: value.startLocation)
      state = value.magnification
    })
  }
}

// A legend's mark beside its word, in the accent but where its symbol says otherwise.
struct ReviewLegendStyle: LabelStyle {
  func makeBody(configuration: Configuration) -> some View {
    HStack(spacing: 4) { configuration.icon.foregroundStyle(RoadmapPalette.accent); configuration.title }
  }
}

// The Changes segment (11.11, 11.11b, 12.4): one section for each row, its symbol in its own column beside its step's name
// over what the row does, then what changes, the old words struck over the new where a description is rewritten, and what a
// removal costs and takes with it in its footer. A record says each in the past, with the words it replaced over those that
// stand, each earlier one with its Copy.
struct ReviewChanges: View {
  let coach: RoadmapCoach
  let proposal: RoadmapCoach.Proposal

  var body: some View {
    let after = proposal.review.map(\.after)
    Form {
      ForEach(Array(proposal.rows.enumerated()), id: \.offset) { _, row in
        let words = proposal.isRecord ? ProposalWords.record(row) : ProposalWords.section(row, after: after, taking: proposal.words)
        let passages = proposal.isRecord ? ProposalWords.passages(row, proposal.words) : []
        Section {
          HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: CoachProposalCard.symbol(row)).foregroundStyle(row.removed ? RoadmapPalette.inkDim : RoadmapPalette.accent)
              .modifier(SymbolColumn()).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
              Text(row.label).foregroundStyle(RoadmapPalette.ink)
              Text(words.subtitle).font(.caption).foregroundStyle(RoadmapPalette.inkDim)
            }
          }
          ForEach(Array(words.details.enumerated()), id: \.offset) { _, detail in
            LabeledContent {
              Text(detail.value).foregroundStyle(RoadmapPalette.inkDim)
            } label: {
              Text(detail.label).foregroundStyle(RoadmapPalette.ink)
            }
          }
          if !passages.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
              ForEach(Array(passages.enumerated()), id: \.offset) { _, passage in kept(passage) }
            }
          }
          if let described = row.described, !proposal.isRecord {
            VStack(alignment: .leading, spacing: 6) {
              if !described.from.isEmpty { Text(described.from).strikethrough().foregroundStyle(RoadmapPalette.inkDim) }
              Text(described.to).foregroundStyle(RoadmapPalette.ink)
            }
          }
        } footer: {
          if let footer = words.footer { Text(footer) }
        }.listRowBackground(RoadmapPalette.card)
      }
    }
    .listSectionSpacing(RoomSpace.panel).contentMargins(.top, RoomSpace.small, for: .scrollContent)
    .scrollContentBackground(.hidden).background(RoadmapPalette.canvas).accessibilityIdentifier("roadmap-review-changes")
  }

  func kept(_ passage: ProposalWords.Passage) -> some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 2) {
        Text(passage.label).font(.caption).foregroundStyle(RoadmapPalette.inkDim)
        Text(passage.text).foregroundStyle(passage.isEarlier ? RoadmapPalette.inkDim : RoadmapPalette.ink).textSelection(.enabled)
      }.frame(maxWidth: .infinity, alignment: .leading)
      if passage.isEarlier {
        Button("Copy", systemImage: "square.on.square") { coach.copy(passage.text) }.labelStyle(.iconOnly).buttonStyle(.borderless)
          .accessibilityIdentifier("roadmap-review-copy")
      }
    }
  }
}

// Reject in the review's foot: plain glass, the size of Apply beside or over it, never destructive; bordered before iOS 26.
struct GlassPlain: ViewModifier {
  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) { content.buttonStyle(.glass).controlSize(.large).buttonBorderShape(.capsule).tint(RoadmapPalette.ink) }
    else { content.buttonStyle(.bordered).controlSize(.large).buttonBorderShape(.capsule).tint(RoadmapPalette.ink) }
  }
}
