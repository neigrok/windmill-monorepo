import SwiftUI
import RoadmapDomain

// The foot of the Board and the Graph (Roadmap · iOS F.1 to F.4, F.10, F.23 to F.25, F.35, F.37, F.38), in the room, in a
// roadmap gone into and on a reader's cover: one row of glass, a capsule that leads and circles beside it. At rest the
// capsule is Ask Coach, or a reader's Fork Roadmap, with the one circle the view asks for, Find past thirty steps on the
// Board, Next or Fit on the Graph, and + at the end. The line told once after a sync takes the row for its time, and on the
// Graph the selected step does while it is selected: Coach, or Fork, is then the one circle beside it. The row is one glass
// shape that changes its length. It leaves while Find has its field there and while several steps are selected.
struct RoomFoot: ViewModifier {
  // Past this many steps Find stands at the foot (F.23).
  static let findsPast = 30

  let roadmap: RoadmapModel
  let open: RoadmapModel.OpenRoadmap
  let graph: Bool
  // The cover the room stands on, for a reader; none in the person's own room.
  @Environment(RoadmapCover.self) private var cover: RoadmapCover?
  @Environment(\.openURL) private var openURL
  @Namespace private var glass

  func body(content: Content) -> some View {
    let selected = graph ? roadmap.selected : nil
    return content.reachBand(fades: !graph) {
      if !roadmap.reading.finds && roadmap.selection == nil {
        VStack(spacing: RoomSpace.related) {
          if let cover, cover.forks, let line = cover.forkRefused { ForkRefused(line: line) }
          joined(row).padding(.horizontal, CapsuleLayout.margin(isTyping: false))
        }.padding(.vertical, 6).roomMotion(roadmap.band).roomMotion(selected).roomMotion(offer)
      }
    }
  }

  // What the one circle between Coach and + does; none where the view needs none.
  enum Offer {
    case find, next, fit
  }

  var offer: Offer? {
    guard graph else { return open.board.overall.total > Self.findsPast ? .find : nil }
    return switch roadmap.graph.offer {
    case .next: .next
    case .fit: .fit
    case nil: nil
    }
  }

  @ViewBuilder func joined(_ row: some View) -> some View {
    if #available(iOS 26.0, *) { GlassEffectContainer(spacing: RoomSpace.related) { row } }
    else { row }
  }

  var row: some View {
    HStack(spacing: RoomSpace.related) {
      if roadmap.drawsBand(typing: false, inSheet: false), let band = roadmap.band {
        told(band).modifier(FootGlass(id: "lead", in: glass))
        beside(about: nil)
      } else if graph, let step = roadmap.selected.flatMap({ open.step($0) }) {
        self.step(step).modifier(FootGlass(id: "lead", in: glass))
        beside(about: step)
      } else {
        if let cover {
          if cover.forks { ForkButton(cover: cover).modifier(FootGlass(id: "lead", in: glass)) } else { Spacer(minLength: 0) }
        } else if let coach = roadmap.coach {
          AskCoach(coach: coach, roadmap: roadmap, from: .foot, fills: true).modifier(FootGlass(id: "lead", in: glass))
        } else {
          Spacer(minLength: 0)
        }
        if let offer { circle(offer).modifier(FootGlass(id: "offer", in: glass)) }
        if roadmap.owns { add.modifier(FootGlass(id: "end", in: glass)) }
      }
    }
  }

  // F.10: the band in the row's place, a line in two parts whose tap opens its step's page.
  func told(_ band: RoadmapModel.Band) -> some View {
    Button { roadmap.follow(band, opening: openURL) } label: {
      HStack(spacing: RoomSpace.related) {
        VStack(alignment: .leading, spacing: 0) {
          if case .landed(let line) = band {
            Text(line.heading).font(.subheadline.weight(.semibold)).foregroundStyle(RoadmapPalette.ink)
            Text(line.detail).font(.footnote).foregroundStyle(RoadmapPalette.inkDim).minimumScaleFactor(0.7)
          } else {
            Text(band.words).font(.subheadline.weight(.semibold)).foregroundStyle(RoadmapPalette.ink)
          }
        }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        switch band {
        case .landed: DoorChevron(room: .roadmap)
        case .pasteRefused: Text("Settings").font(.subheadline.weight(.semibold)).foregroundStyle(RoadmapPalette.accent)
        case .refused, .noText: EmptyView()
        }
      }
    }.buttonStyle(FootCapsule()).accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-band")
      .onAppear { roadmap.drew(band) }
  }

  // F.3: the selected step, whose tap opens its page.
  func step(_ row: RoadmapModel.Row) -> some View {
    NavigationLink(value: roadmap.stacked(.step(row.id, by: .graph))) {
      HStack(spacing: 12) {
        Image(systemName: row.card.column.symbol).imageScale(.large).foregroundStyle(RoadmapPalette.kind(row.step.color))
          .accessibilityLabel(row.colour ?? "").accessibilityHidden(row.colour == nil)
        Text(row.name).fontWeight(.semibold).foregroundStyle(RoadmapPalette.ink).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        DoorChevron(room: .roadmap)
      }
    }.buttonStyle(FootCapsule()).accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-graph-step")
  }

  // The one circle beside a line or the selected step: Coach, about the step where there is one, or a reader's Fork.
  @ViewBuilder func beside(about step: RoadmapModel.Row?) -> some View {
    if let cover {
      if cover.forks {
        Button { cover.fork() } label: {
          Label { Text("Fork Roadmap") } icon: {
            if cover.forking.state == .running { ProgressView() } else { Image(systemName: "arrow.triangle.branch") }
          }
        }.buttonStyle(CapsuleCircle(ink: RoadmapPalette.accent)).heldAtBarSize(Label("Fork Roadmap", systemImage: "arrow.triangle.branch"))
          .disabled(!cover.canFork).modifier(FootGlass(id: "end", in: glass)).accessibilityIdentifier("roadmap-fork")
      }
    } else if let coach = roadmap.coach {
      AskCoach(coach: coach, roadmap: roadmap, about: step, from: .foot, fills: false).modifier(FootGlass(id: "end", in: glass))
    }
  }

  @ViewBuilder func circle(_ offer: Offer) -> some View {
    switch offer {
    case .find:
      Button("Find", systemImage: "magnifyingglass") { roadmap.find() }
        .buttonStyle(CapsuleCircle(ink: RoadmapPalette.ink)).heldAtBarSize(Label("Find", systemImage: "magnifyingglass"))
        .accessibilityIdentifier("roadmap-find")
    // F.4: a tap goes to the first step Up next, and a long press lists them all under their count. The long press stays the
    // menu's at every text size, so the circle shows no Large Content Viewer, which would take that press.
    case .next:
      Button(String(localized: "roadmap.graph.next", defaultValue: "Next",
                    comment: "The Graph's button that goes to the first Up next step: the step to take next"),
             systemImage: "scope") { if let first = open.upNext.first { roadmap.pick(first) } }
        .buttonStyle(CapsuleCircle(ink: RoadmapPalette.ink)).heldAtBarSize()
        .contextMenu {
          Section(String(localized: "\(open.upNext.count) up next", locale: .app, comment: "The title of Next's menu on the Graph: how many steps are Up next")) {
            ForEach(open.upNext) { row in
              Button { roadmap.pick(row) } label: {
                // A menu draws a template symbol in its own ink, so the kind's colour is the image's own.
                Label { Text(row.name) } icon: {
                  Image(uiImage: (UIImage(systemName: row.card.column.symbol) ?? UIImage())
                    .withTintColor(UIColor(RoadmapPalette.kind(row.step.color)), renderingMode: .alwaysOriginal))
                }
              }
            }
          }.onAppear { roadmap.nextOpened() }
        }.menuOrder(.fixed).accessibilityIdentifier("roadmap-graph-next")
    case .fit:
      Button("Fit", systemImage: "arrow.up.left.and.arrow.down.right") { roadmap.fit() }
        .buttonStyle(CapsuleCircle(ink: RoadmapPalette.ink)).heldAtBarSize(Label("Fit", systemImage: "arrow.up.left.and.arrow.down.right"))
        .accessibilityIdentifier("roadmap-fit")
    }
  }

  // 02.16: a tap is New Step, and a long press offers it above Paste Steps. The tap is a Button's, since a Menu's primary
  // action opens nothing on iOS 26.3 when the app is built with the iOS 27 SDK. The long press stays the menu's at every
  // text size, so the circle shows no Large Content Viewer.
  var add: some View {
    Button("New Step", systemImage: "plus") { roadmap.newStep(from: .foot) }
      .buttonStyle(CapsuleCircle(ink: RoadmapPalette.ink)).heldAtBarSize()
      .contextMenu {
        Button("New Step", systemImage: "plus") { roadmap.newStep(from: .foot) }
        Button("Paste Steps", systemImage: "list.clipboard") { Task { await roadmap.pasteSteps() } }.accessibilityIdentifier("roadmap-paste-steps")
      }
      .menuOrder(.fixed).modifier(RefusedHere(roadmap: roadmap, control: .newStep)).accessibilityIdentifier("roadmap-new-step")
  }
}

// Ask Coach at a foot of the room, about the step the foot stands under where there is one: the capsule that leads the row,
// or the circle beside what does. While a turn of Coach's runs (F.16) the capsule says what it is doing and the circle's
// symbol moves, and once one ended with its chat closed (F.17) the door says how, each in the accent; it then leads to that
// chat, which grows out of it.
struct AskCoach: View {
  let coach: RoadmapCoach
  let roadmap: RoadmapModel
  var about: RoadmapModel.Row?
  let from: RoadmapCoach.Entry
  let fills: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let works = coach.running != nil
    let waits = coach.ended != nil
    let words = coach.running?.line ?? coach.ended?.outcome.words ?? String(localized: "Ask Coach")
    Group {
      if fills {
        Button(action: ask) {
          HStack(spacing: 12) {
            Image(systemName: works ? "ellipsis" : Self.symbol).foregroundStyle(works || waits ? RoadmapPalette.accent : RoadmapPalette.inkDim)
              .contentTransition(RoomMotion.symbol(reduceMotion: reduceMotion)).symbolEffect(.variableColor.iterative, isActive: works && !reduceMotion)
              .accessibilityHidden(true)
            Text(words).fontWeight(waits ? .semibold : .regular).foregroundStyle(waits ? RoadmapPalette.ink : RoadmapPalette.inkDim)
              .lineLimit(1).minimumScaleFactor(0.7).contentTransition(.opacity)
          }.frame(maxWidth: .infinity, alignment: .leading)
        }.buttonStyle(FootCapsule()).accessibilityShowsLargeContentViewer { Label(words, systemImage: Self.symbol) }
      } else {
        Button(action: ask) {
          Label(words, systemImage: Self.symbol).symbolEffect(.breathe, isActive: works && !reduceMotion)
        }.buttonStyle(CapsuleCircle(ink: works || waits ? RoadmapPalette.accent : RoadmapPalette.ink)).heldAtBarSize(Label(words, systemImage: Self.symbol))
      }
    }.modifier(OpensChat(foot: ChatFoot(depth: roadmap.depth, step: from == .step ? about?.id : nil)))
      .accessibilityAddTraits(works ? .updatesFrequently : []).accessibilityIdentifier("roadmap-ask-coach")
  }

  static let symbol = "bubble.left.and.bubble.right"

  func ask() { coach.ask(in: roadmap, about: about?.id, from: from) }
}

// The foot's leading capsule: the system's glass, as tall as the circles beside it, filled where it is the screen's one act.
// Its words stop growing where one line still fits it.
struct FootCapsule: ButtonStyle {
  var fill: Color?
  @Environment(\.isEnabled) private var isEnabled

  func makeBody(configuration: Configuration) -> some View {
    configuration.label.dynamicTypeSize(...DynamicTypeSize.accessibility2)
      .padding(.horizontal, 22).frame(maxWidth: .infinity).frame(height: CapsuleLayout.height)
      .roomGlass(in: Capsule(), interactive: true, fill: fill).contentShape(Capsule())
      .opacity(isEnabled ? 1 : RoomColors.disabled)
      .scaleEffect(configuration.isPressed ? 0.98 : 1).animation(.easeOut(duration: 0.12), value: configuration.isPressed)
  }
}

// One of the row's glass shapes by its place, so the row's change of content is a change of its length.
struct FootGlass: ViewModifier {
  let id: String
  let namespace: Namespace.ID

  init(id: String, in namespace: Namespace.ID) {
    self.id = id
    self.namespace = namespace
  }

  @ViewBuilder func body(content: Content) -> some View {
    if #available(iOS 26.0, *) { content.glassEffectID(id, in: namespace) }
    else { content }
  }
}

// Fork at a reader's foot (Roadmap · iOS 09.7, 09.9b, F.37): one glass capsule the width of the foot, its label a spinner
// and *Forking…* while the server copies the roadmap and the copy comes, when it takes no second tap. With no connection
// it is dimmed.
struct ForkButton: View {
  let cover: RoadmapCover

  var body: some View {
    Button { cover.fork() } label: {
      HStack(spacing: RoomSpace.related) {
        if cover.forking.state == .running {
          ProgressView()
          Text("Forking…")
        } else {
          Text("Fork Roadmap")
        }
      }.fontWeight(.semibold).lineLimit(1).minimumScaleFactor(0.7)
        .foregroundStyle(cover.canFork ? RoadmapPalette.accent : RoadmapPalette.inkFaint)
    }.buttonStyle(FootCapsule()).disabled(!cover.canFork)
      .accessibilityShowsLargeContentViewer { Label("Fork Roadmap", systemImage: "arrow.triangle.branch") }.accessibilityIdentifier("roadmap-fork")
  }
}

// Why Fork waits, or that a fork came to nothing, over it.
struct ForkRefused: View {
  let line: String

  var body: some View {
    RoomTransient(message: line, room: .roadmap, type: .subheadline).accessibilityIdentifier("roadmap-fork-band")
  }
}

// Fork at the foot of a reader's screens over the Board, a step's page among them. A subtree's cover has none.
struct ForkFoot: View {
  let cover: RoadmapCover

  var body: some View {
    if cover.forks {
      VStack(spacing: RoomSpace.related) {
        if let line = cover.forkRefused { ForkRefused(line: line) }
        ForkButton(cover: cover).padding(.horizontal, CapsuleLayout.margin(isTyping: false))
      }.padding(.vertical, 6)
    }
  }
}

extension RoadmapCover {
  var canFork: Bool { online && forking.state != .running }

  var forkRefused: String? {
    if !online || forking.state == .offline { return String(localized: "Forking needs a connection.") }
    if forking.state == .failed { return String(localized: "Couldn’t fork this roadmap. Try again.") }
    return nil
  }
}
