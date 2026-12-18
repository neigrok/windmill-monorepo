import SwiftUI
import WindmillPlatform

// The ask before a feature first uses an AI service (Shell · iOS 36a–36d): question, line, row, policy and two answers in reach.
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
  static let processors = URL(string: "https://windmill.works/privacy.html#processors") ?? PlanFormat.privacyURL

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

// The ask over a view while `ask` stands: a choice, or a swipe down of an ask that may be put off, goes to `services`, then `answered`.
struct AiServicesAsking: ViewModifier {
  let ask: AiAsk?
  let services: AiServicesModel
  let answered: (AiAsk, AiPosition?) -> Void
  // The ask a choice in its sheet answered: the sheet going away after it is no swipe down.
  @State private var chosen: AiAsk?

  func body(content: Content) -> some View {
    content.sheet(item: Binding(get: { ask }, set: { shown in
      guard shown == nil, let ask, ask.kind == .ask, chosen != ask else { return }
      answered(ask, services.answer(ask, with: .dismissed))
    })) { ask in
      AiServicesAskSheet(ask: ask) { choice in
        chosen = ask
        answered(ask, services.answer(ask, with: choice))
      }
      .onAppear {
        chosen = nil
        services.shown(ask)
      }
    }
  }
}

extension View {
  func aiServicesAsk(_ ask: AiAsk?, services: AiServicesModel, answered: @escaping (AiAsk, AiPosition?) -> Void) -> some View {
    modifier(AiServicesAsking(ask: ask, services: services, answered: answered))
  }
}
