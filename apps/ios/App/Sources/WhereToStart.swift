import SwiftUI

// Where to start?, the screen after the introduction: every room as an arched window over the kept-work note and Sign in, or, where the windows can't hold the words, as a row of a column that scrolls above Sign in.
struct WhereToStart: View {
  let model: AppModel
  @Environment(\.dynamicTypeSize) var typeSize
  @Environment(\.openURL) var openURL
  // The line boxes of a plate's name and tag, which grow with the text.
  @ScaledMetric(relativeTo: .subheadline) var nameLine = 20.0
  @ScaledMetric(relativeTo: .caption) var tagLine = 16.0
  @State var head = CGFloat.zero
  @State var plateWords = CGFloat.zero
  @State var foot = CGFloat.zero

  // A build without the Roadmap room still draws its window, which leads to the roadmap on the web and says so.
  var roadmapOnTheWeb: Bool { model.roadmap == nil }

  var body: some View {
    GeometryReader { screen in
      let windows = Windows(width: screen.size.width, height: screen.size.height, head: head, name: nameLine,
                            tag: roadmapOnTheWeb ? tagLine : nil, plateWords: plateWords, foot: foot,
                            accessible: typeSize.isAccessibilitySize)
      if let windows {
        VStack(spacing: 0) {
          words(centred: true).padding(.horizontal, Windows.textMargin).padding(.top, windows.above)
          ZStack(alignment: .topLeading) {
            ForEach(Windows.rooms, id: \.self) { room in
              roomButton(room) { window(room, windows) }.offset(x: windows.lefts[room] ?? 0)
            }
          }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, Windows.headGap)
          VStack(spacing: Windows.noteGap) {
            note
            signIn
          }.padding(.horizontal, Windows.textMargin).padding(.top, windows.below)
        }.frame(width: screen.size.width, height: screen.size.height, alignment: .top)
          // The windows draw once their words are measured, so their first frame already holds its sizes.
          .opacity(head > 0 && plateWords > 0 ? 1 : 0)
      } else {
        VStack(spacing: 0) {
          GeometryReader { column in
            ScrollView {
              VStack(spacing: 0) {
                // The words and the rows keep their own heights, so no text shrinks to widen the space above the note.
                VStack(spacing: Windows.headGap) {
                  words(centred: false)
                  VStack(spacing: 12) {
                    ForEach(Windows.rooms, id: \.self) { room in
                      roomButton(room) { row(room) }
                    }
                  }
                }.fixedSize(horizontal: false, vertical: true)
                if model.keptWork {
                  Spacer(minLength: Windows.leastBelow)
                  note.padding(.horizontal, Windows.textMargin - RoomSpace.inset).fixedSize(horizontal: false, vertical: true)
                }
              }.padding(.horizontal, RoomSpace.inset).frame(minHeight: max(0, column.size.height - 2 * RoomSpace.inset), alignment: .top)
            }.scrollBounceBehavior(.basedOnSize).modifier(SoftEdge(.top)).modifier(SoftEdge(.bottom))
          }
          signIn.padding(.horizontal, Windows.textMargin).padding(.bottom, Windows.foot)
        }
      }
    }
    // What the windows are sized from, measured in either layout: the centred words, the widest plate's words, the note with Sign in.
    .background {
      VStack(spacing: 0) {
        words(centred: true).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { head = $0 }
        ZStack {
          ForEach(Windows.rooms, id: \.self) { plate($0) }
        }.onGeometryChange(for: CGFloat.self) { $0.size.width } action: { plateWords = $0 }
        VStack(spacing: Windows.noteGap) {
          note
          signIn
        }.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { foot = $0 }
      }.fixedSize(horizontal: false, vertical: true).padding(.horizontal, Windows.textMargin).hidden().accessibilityHidden(true)
        .allowsHitTesting(false)
    }
    .background(ShellPalette.canvas.ignoresSafeArea())
  }

  // The title and the line that names the rooms this build carries: centred in balanced lines over the windows, leading over the rows, where the title shrinks before a word of it breaks.
  func words(centred: Bool) -> some View {
    let title: LocalizedStringResource = "Where to start?"
    let line: LocalizedStringResource = roadmapOnTheWeb ? "Your journal and training, no account needed."
      : "Your roadmap, journal and training, no account needed."
    return VStack(alignment: centred ? .center : .leading, spacing: 8) {
      if centred {
        BalancedLines {
          Text(title).foregroundStyle(ShellPalette.ink).multilineTextAlignment(.center).accessibilityAddTraits(.isHeader)
          BalancedLines.widestWord(of: title)
        }.font(ShellType.display)
        BalancedLines {
          Text(line).foregroundStyle(ShellPalette.inkDim).multilineTextAlignment(.center)
          BalancedLines.widestWord(of: line)
        }.font(ShellType.body)
      } else {
        Text(title).font(ShellType.display).foregroundStyle(ShellPalette.ink).lineLimit(2).minimumScaleFactor(Windows.leastWordScale)
          .accessibilityAddTraits(.isHeader)
        Text(line).font(ShellType.body).foregroundStyle(ShellPalette.inkDim)
      }
    }.frame(maxWidth: .infinity, alignment: centred ? .center : .leading)
  }

  // A room's button, drawn as its window or its row and read as one element named by the room; where it leads to the web it is a link that reads the tag after the name.
  func roomButton(_ room: AppModel.Room, @ViewBuilder label: () -> some View) -> some View {
    let web = room == .roadmap && roadmapOnTheWeb
    return Button(action: { model.openFromStart(room) { openURL($0, completion: $1) } }, label: label)
      .buttonStyle(StartPress())
      .accessibilityLabel(room.title).accessibilityValue(web ? String(localized: OnboardingPage.Location.web.label) : "")
      .accessibilityAddTraits(web ? .isLink : []).accessibilityRemoveTraits(web ? .isButton : [])
      .accessibilityIdentifier("open-" + room.rawValue)
  }

  // A window in the lead rim: the room's picture under a round arch, cut top and bottom where its box is shorter, over the plate that names the room.
  func window(_ room: AppModel.Room, _ windows: Windows) -> some View {
    let arch = UnevenRoundedRectangle(topLeadingRadius: windows.window.width / 2, bottomLeadingRadius: Windows.footRadius,
                                      bottomTrailingRadius: Windows.footRadius, topTrailingRadius: windows.window.width / 2)
    return VStack(spacing: Windows.rim) {
      Color.clear.frame(height: windows.picture.height)
        .overlay(alignment: .top) {
          Image(decorative: Windows.picture(room)).resizable().interpolation(.high)
            .frame(width: windows.picture.width, height: windows.picture.width * Windows.proportion)
            .offset(y: -(windows.topCuts[room] ?? 0))
        }
        .clipShape(UnevenRoundedRectangle(topLeadingRadius: windows.picture.width / 2, topTrailingRadius: windows.picture.width / 2))
      UnevenRoundedRectangle(bottomLeadingRadius: Windows.footRadius - Windows.rim, bottomTrailingRadius: Windows.footRadius - Windows.rim)
        .fill(ShellPalette.card).frame(height: windows.plate)
        .overlay(alignment: .top) { plate(room).scaleEffect(windows.wordScale, anchor: .top).padding(.top, Windows.plateTop) }
    }.padding(Windows.rim).frame(width: windows.window.width).background(OnboardingPage.rim, in: arch).contentShape(arch)
  }

  // A plate's words at their own size, the name over the tag of a room on the web, each in its line box; a window draws them at its row's one scale.
  func plate(_ room: AppModel.Room) -> some View {
    VStack(spacing: Windows.tagGap) {
      Text(room.title).font(ShellType.secondaryAction).foregroundStyle(ShellPalette.ink).frame(height: nameLine)
      if room == .roadmap && roadmapOnTheWeb {
        Text(OnboardingPage.Location.web.label).font(ShellType.caption).foregroundStyle(ShellPalette.inkDim).frame(height: tagLine)
      }
    }.lineLimit(1).fixedSize()
  }

  // A row: the introduction's round picture of the room beside its name, and under the name the tag where it leads to the web.
  func row(_ room: AppModel.Room) -> some View {
    let page: OnboardingPage = switch room {
    case .roadmap: .roadmap
    case .journal: .journal
    case .gym: .gym
    }
    return HStack(spacing: RoomSpace.inset) {
      Image(decorative: page.picture).resizable().interpolation(.high).clipShape(Circle())
        .overlay(Circle().strokeBorder(OnboardingPage.rim, lineWidth: Windows.rim)).frame(width: 72, height: 72)
      VStack(alignment: .leading, spacing: 0) {
        rowWords(Text(room.title).font(ShellType.action).foregroundStyle(ShellPalette.ink))
        if room == .roadmap && roadmapOnTheWeb {
          rowWords(Text(OnboardingPage.Location.web.label).font(ShellType.subheadline).foregroundStyle(ShellPalette.inkDim))
        }
      }.multilineTextAlignment(.leading)
    }.padding(RoomSpace.inset).frame(maxWidth: .infinity, minHeight: 96, alignment: .leading)
      .background(ShellPalette.card, in: .card).overlay(RoundedRectangle.card.strokeBorder(ShellPalette.line, lineWidth: 1))
      .contentShape(.card)
  }

  // A row's name or tag: whole on one line where shrinking to four fifths holds it, so no word of it breaks, else on two lines.
  func rowWords(_ words: Text) -> some View {
    ViewThatFits(in: .horizontal) {
      ShrinkingLine(least: Windows.leastWordScale) { words.lineLimit(1).minimumScaleFactor(Windows.leastWordScale - 0.05) }
      words.lineLimit(2).minimumScaleFactor(Windows.leastWordScale)
    }
  }

  // The kept-work note: the last line of the rows' column, and in the windows the line above Sign in.
  @ViewBuilder var note: some View {
    let words: LocalizedStringResource = "Changes you kept will return when you sign in to the same account."
    if model.keptWork {
      BalancedLines {
        Text(words).foregroundStyle(ShellPalette.inkDim).multilineTextAlignment(.center)
        BalancedLines.widestWord(of: words)
      }.font(ShellType.meta)
    }
  }

  // The system's glass Sign in, the last thing on the screen: under the windows, and pinned at the foot under the rows' column.
  @ViewBuilder var signIn: some View {
    if model.canSignIn {
      Button {
        model.choose("keep", screen: "welcome"); model.sheet = .keep
      } label: {
        Text("Sign in").font(ShellType.action).frame(maxWidth: .infinity)
      }.buttonStyle(RoomSecondaryStyle(room: .shell)).buttonBorderShape(.capsule).controlSize(.large)
    }
  }

  // The three windows as one screen draws them at one text size, or nil where rows stand in: at the accessibility sizes, where the widest plate's words can't stand in a plate at four fifths of their size, and where a picture would keep under three fifths of its height, which cuts a head or a hand.
  struct Windows: Equatable {
    static let rooms: [AppModel.Room] = [.roadmap, .journal, .gym]
    static let margin: CGFloat = 12
    static let gap: CGFloat = 6
    static let rim: CGFloat = 3
    static let footRadius: CGFloat = 14
    static let textMargin: CGFloat = 24
    static let leastAbove: CGFloat = 16
    static let headGap: CGFloat = 28
    static let leastBelow: CGFloat = 20
    static let foot: CGFloat = 16
    static let noteGap: CGFloat = 12
    static let plateTop: CGFloat = 10
    static let plateBottom: CGFloat = 12
    static let plateSide: CGFloat = 6
    static let tagGap: CGFloat = 1
    static let leastWordScale: CGFloat = 0.8
    // A window picture is 390 × 1521: 3.9 times as tall as it is wide.
    static let proportion: CGFloat = 3.9
    static let leastPicture: CGFloat = 0.6
    // Of what a short box cuts from a picture, the share that comes off its top, so heads and hands stay inside.
    static let topShares: [AppModel.Room: CGFloat] = [.roadmap: 0.70, .journal: 0.45, .gym: 0.50]

    // A window's whole size, its picture box, and its plate, which stands 10 pt above and 12 pt below its words; every plate is as tall as the one that carries the tag.
    let window: CGSize
    let picture: CGSize
    let plate: CGFloat
    // The share of their size every plate's words are drawn at, so the widest stands inside its plate and the three names stay one size.
    let wordScale: CGFloat
    // How far each room's picture is drawn above its box, in whole points.
    let topCuts: [AppModel.Room: CGFloat]
    let above: CGFloat
    let below: CGFloat
    // Each window's left edge: the first 12 pt from the screen's side, the next two 6 pt past the window before.
    var lefts: [AppModel.Room: CGFloat] {
      Dictionary(uniqueKeysWithValues: Self.rooms.enumerated().map { ($1, Self.margin + CGFloat($0) * (window.width + Self.gap)) })
    }

    // The scene of the room's page cut 390 × 1521 for its window. The Roadmap picture keeps a sliver of its source's frame in its top-right corner, which the arch covers: a window picture is only ever drawn under the arch.
    static func picture(_ room: AppModel.Room) -> String {
      switch room {
      case .roadmap: "onboarding/dusk-window"
      case .journal: "onboarding/deep-night-window"
      case .gym: "onboarding/dawn-window"
      }
    }
  }
}

extension WhereToStart.Windows {
  // Top to bottom inside the safe area: a space, the title and line (`head`), 28 pt, the windows, whose plates hold the `name` and `tag` line boxes, a space, the note and Sign in (`foot`), 16 pt; the two spaces share what is left, 16 pt above and 20 pt below at least.
  init?(width: CGFloat, height: CGFloat, head: CGFloat, name: CGFloat, tag: CGFloat?, plateWords: CGFloat, foot: CGFloat,
        accessible: Bool) {
    let window = (width - 2 * Self.margin - 2 * Self.gap) / 3
    let pictureWidth = window - 2 * Self.rim
    let wordRoom = pictureWidth - 2 * Self.plateSide
    guard !accessible, wordRoom > 0, plateWords * Self.leastWordScale <= wordRoom else { return nil }
    let wordScale = min(1, wordRoom / max(plateWords, wordRoom))
    let full = (pictureWidth * Self.proportion).rounded(.down)
    let plate = Self.plateTop + ((name + (tag.map { Self.tagGap + $0 } ?? 0)) * wordScale).rounded(.up) + Self.plateBottom
    let setting = 3 * Self.rim + plate
    let left = height - head - Self.headGap - setting - foot - Self.foot
    let box = min(full, (left - Self.leastAbove - Self.leastBelow).rounded(.down))
    guard box >= full * Self.leastPicture else { return nil }
    let below = max(Self.leastBelow, (left - box) / 2)
    self.init(window: CGSize(width: window, height: box + setting), picture: CGSize(width: pictureWidth, height: box), plate: plate,
              wordScale: wordScale, topCuts: Self.topShares.mapValues { ((full - box) * $0).rounded() }, above: left - box - below,
              below: below)
  }
}

// One line of text that asks ViewThatFits for the least share of its width it is offered at; the line may shrink a little further, since smaller type is set looser.
struct ShrinkingLine: Layout {
  let least: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let line = subviews.first else { return .zero }
    guard proposal.width == nil else { return line.sizeThatFits(proposal) }
    let whole = line.sizeThatFits(.unspecified)
    return CGSize(width: whole.width * least, height: whole.height)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
  }
}

// A window or a row drawn at 70 % while it is pressed, as one layer, so no part shows through another.
struct StartPress: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.compositingGroup().opacity(configuration.isPressed ? 0.7 : 1)
  }
}
