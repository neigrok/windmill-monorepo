import SwiftUI
import WindmillPlatform

// The ask before a feature first uses an AI service (Shell · iOS 36a–36d, `AI consent / Sheet`): the feature's question, the
// line that says an AI service we use receives what its row lists, the row, the Privacy policy, and the two answers pinned in
// reach. Kind=Ask (Coach, Talk) is put off by Not now or a swipe down; Kind=Blocking (Echoes) waits for Turn on or Leave off.
struct AiServicesAskSheet: View {
  let ask: AiAsk
  let choose: (AiAskChoice) -> Void
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var fitted: CGFloat = 420

  var body: some View {
    List {
      Section {
        VStack(alignment: .leading, spacing: RoomSpace.related) {
          Text(ask.feature.question).font(.title.bold()).foregroundStyle(ShellPalette.ink)
            .accessibilityAddTraits(.isHeader).accessibilityIdentifier("ai-consent-title")
          Text("It works with an AI service we use. Everything else works without it.")
            .font(.body).foregroundStyle(ShellPalette.inkDim).fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets(top: 0, leading: RoomSpace.related, bottom: RoomSpace.related, trailing: RoomSpace.related))
      }

      Section {
        AiFeatureLabel(feature: ask.feature)
      } footer: {
        AiServicesPrivacyLink()
      }
      .listRowBackground(ShellPalette.card)
    }
    .listStyle(.insetGrouped).listSectionSpacing(.compact).scrollContentBackground(.hidden).background(ShellPalette.canvas)
    .reachBand { answers }
    .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height + $0.contentInsets.top + $0.contentInsets.bottom } action: { _, height in
      fitted = height
    }
    .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(fitted)])
    .presentationBackground(ShellPalette.canvas)
    .presentationDragIndicator(ask.kind == .ask ? .visible : .hidden)
    .interactiveDismissDisabled(ask.kind == .blocking)
    .tint(ShellPalette.brand)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("ai-consent-\(ask.feature.rawValue)")
  }

  // Turn on, and the refusal as large beneath it, last and nearest the thumb; nothing is chosen beforehand.
  var answers: some View {
    VStack(spacing: RoomSpace.related) {
      Button { choose(.turnOn) } label: { Text("Turn on").frame(maxWidth: .infinity) }
        .buttonStyle(RoomPrimaryStyle(room: .shell)).accessibilityIdentifier("ai-consent-turn-on")
      Button { choose(ask.kind.refusal) } label: { Text(ask.kind.refusalTitle).frame(maxWidth: .infinity) }
        .buttonStyle(RoomSecondaryStyle(room: .shell)).controlSize(.large).buttonBorderShape(.capsule)
        .accessibilityIdentifier("ai-consent-refuse")
    }
    .padding(.horizontal, RoomSpace.panel).padding(.bottom, RoomSpace.related)
  }
}

// The privacy policy's section that names each AI service and what it receives: no screen names a company.
struct AiServicesPrivacyLink: View {
  static let processors = URL(string: "https://windmill.works/privacy.html#processors")!

  var body: some View {
    Link(destination: Self.processors) {
      HStack(spacing: RoomSpace.small) {
        Text("Privacy policy")
        Image(systemName: "arrow.up.forward").font(.footnote.weight(.semibold)).accessibilityHidden(true)
      }
    }
    .font(.body).textCase(nil).foregroundStyle(ShellPalette.brand).accessibilityIdentifier("ai-services-privacy")
  }
}

// A feature as the ask and Settings › AI services name it: its symbol, in ink, its name, and what it shares.
struct AiFeatureLabel: View {
  let feature: AiFeature

  var body: some View {
    Label {
      VStack(alignment: .leading, spacing: 2) {
        Text(feature.title).foregroundStyle(ShellPalette.ink)
        Text(feature.shares).font(.subheadline).foregroundStyle(ShellPalette.inkDim)
      }
    } icon: {
      Image(systemName: feature.symbol).foregroundStyle(ShellPalette.ink)
    }
  }
}

extension AiFeature {
  var title: String {
    switch self {
    case .coach: String(localized: "Coach")
    case .talk: String(localized: "Talk")
    case .echoes: String(localized: "Echoes", comment: "The AI feature that finds passages of earlier journal pages")
    }
  }

  var question: String {
    switch self {
    case .coach: String(localized: "Turn on Coach?")
    case .talk: String(localized: "Turn on Talk?")
    case .echoes: String(localized: "Turn on echoes?", comment: "The journal's ask: echoes in lower case, as the journal speaks of the passages")
    }
  }

  var shares: String {
    switch self {
    case .coach: String(localized: "Chats and photos, with the roadmap, log or notes they’re about")
    case .talk: String(localized: "Your voice, as you speak")
    case .echoes: String(localized: "Journal pages, after you save")
    }
  }

  var symbol: String {
    switch self {
    case .coach: "bubble.left.and.bubble.right"
    case .talk: "mic"
    case .echoes: "quote.opening"
    }
  }
}

extension AiAsk.Kind {
  var refusalTitle: String {
    switch self {
    case .ask: String(localized: "Not now")
    case .blocking: String(localized: "Leave off")
    }
  }
}

// The ask over a view while `ask` stands, answered through `services`: a choice, or a swipe down for an ask that may be put
// off, is told to `services` and then to `answered`, with the answer it gave, so the view's model can go on. The model clears
// its ask in `answered`, which takes the sheet down.
struct AiServicesAsking: ViewModifier {
  let ask: AiAsk?
  let services: AiServicesModel
  let answered: (AiAsk, AiSwitch?) -> Void

  func body(content: Content) -> some View {
    content.sheet(item: Binding(get: { ask }, set: { shown in
      guard shown == nil, let ask, ask.kind == .ask else { return }
      answered(ask, services.answer(ask, with: .dismissed))
    })) { ask in
      AiServicesAskSheet(ask: ask) { choice in answered(ask, services.answer(ask, with: choice)) }
        .onAppear { services.shown(ask) }
    }
  }
}

extension View {
  func aiServicesAsk(_ ask: AiAsk?, services: AiServicesModel, answered: @escaping (AiAsk, AiSwitch?) -> Void) -> some View {
    modifier(AiServicesAsking(ask: ask, services: services, answered: answered))
  }
}
