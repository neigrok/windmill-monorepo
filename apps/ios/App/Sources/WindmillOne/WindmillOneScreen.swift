import SwiftUI
import WindmillPlatform

// Windmill One, the one screen every door opens: the picture, what the account holds, what Windmill One gives, and in reach
// the act that state allows. You pushes it; Coach and Talk open it over a room as WindmillOneSheet.
struct WindmillOneScreen: View {
  static let picture = "windmill-one/offer"

  // The picture gives way on a short screen: the room kept under it holds the headline, the first two gifts and the offer.
  static func pictureSize(screenHeight: CGFloat) -> CGFloat {
    min(max(screenHeight - 456, 120), 208)
  }

  let subscription: SubscriptionModel
  @State private var recordedBuyShown = false
  @Environment(\.dismiss) private var dismiss
  @Environment(\.openURL) private var openURL
  @Environment(\.dynamicTypeSize) private var typeSize

  private var isSignedIn: Bool {
    subscription.sessionProvider()?.token != nil && subscription.activityState != .signedOut
  }

  private var state: WindmillOneState {
    WindmillOneState(subscription, nowMs: Int64(Date().timeIntervalSince1970 * 1000))
  }

  private var paysTwice: Bool { subscription.subscription?.paysTwice == true }

  private var showsBuyControl: Bool {
    state.band == .offer && state.canBuy && subscription.product != nil
  }

  var body: some View {
    let state = state
    GeometryReader { screen in
      page(state, pictureSize: Self.pictureSize(screenHeight: screen.size.height))
    }
    .navigationTitle("Windmill One")
    .navigationBarTitleDisplayMode(.inline)
    .navigationBarBackButtonHidden(subscription.isBusy)
    .tint(ShellPalette.brand)
    .roomMotion(state)
    .onChange(of: isSignedIn, initial: true) { _, signedIn in
      if !signedIn { dismiss() }
    }
    .onChange(of: showsBuyControl, initial: true) { _, shows in
      guard shows, !recordedBuyShown else { return }
      recordedBuyShown = true
      subscription.recordBuyControlShown()
    }
    .onChange(of: subscription.windmillOne) { before, now in
      guard before != now, now != nil else { return }
      Task { await subscription.refreshAllowance() }
    }
    .task { await read() }
    .onDisappear { subscription.clearActivityState() }
  }

  // The picture comes in at its size: a list keeps the height a row is first given, so one that shrank there would leave a gap.
  private func page(_ state: WindmillOneState, pictureSize: CGFloat) -> some View {
    List {
      opening(state, pictureSize: pictureSize)
      if !state.offers {
        if paysTwice { otherSubscriptions }
        facts(state.standing)
        management(of: state.standing)
        if !paysTwice { otherSubscriptions }
      }
      if state.describes { gifts(state) }
      if typeSize.isAccessibilitySize {
        Section { band(state) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
      }
    }
    .listStyle(.insetGrouped).listSectionSpacing(.compact).scrollContentBackground(.hidden).background(ShellPalette.canvas)
    .contentMargins(.top, RoomSpace.related, for: .scrollContent)
    .reachBand(edge: .page(ShellPalette.canvas)) { if !typeSize.isAccessibilitySize { band(state) } }
  }

  private func opening(_ state: WindmillOneState, pictureSize: CGFloat) -> some View {
    Section {
      VStack(spacing: RoomSpace.inset) {
        Roundel(picture: Image(decorative: Self.picture))
          .frame(width: pictureSize, height: pictureSize)

        if let headline = state.headline {
          VStack(spacing: RoomSpace.related) {
            Text(headline)
              .font(ShellType.title)
              .foregroundStyle(ShellPalette.ink)
              .accessibilityAddTraits(.isHeader)
              .accessibilityIdentifier("windmill-one-headline")
            if !state.offers {
              if state.standing.sandbox { sandboxTag }
              ForEach(state.standing.lines, id: \.self) { line in
                Text(line)
                  .font(ShellType.subheadline)
                  .foregroundStyle(ShellPalette.inkDim)
              }
            }
          }
          .fixedSize(horizontal: false, vertical: true)
        } else {
          HStack(spacing: RoomSpace.related) {
            ProgressView()
            Text("Loading…").foregroundStyle(ShellPalette.inkDim)
          }
          .accessibilityIdentifier("windmill-one-loading")
        }
      }
      .multilineTextAlignment(.center)
      .frame(maxWidth: .infinity)
      .listRowBackground(Color.clear)
      .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: RoomSpace.related, trailing: 0))
    }
  }

  private var sandboxTag: some View {
    Text("Sandbox")
      .font(ShellType.caption)
      .foregroundStyle(ShellPalette.inkDim)
      .padding(.horizontal, RoomSpace.related)
      .padding(.vertical, RoomSpace.small)
      .background(ShellPalette.card, in: Capsule())
      .accessibilityIdentifier("windmill-one-sandbox")
  }

  // What Windmill One gives, in the words of what a person does with it, over what stays free without it.
  private func gifts(_ state: WindmillOneState) -> some View {
    Section {
      FeatureLabel(symbol: AiFeature.coach.symbol, title: String(localized: "More answers from Coach"),
                   detail: String(localized: "They come from your own roadmaps and workouts, and what changes is up to you."), room: .shell)
      FeatureLabel(symbol: AiFeature.talk.symbol, title: String(localized: "Talk to your journal"),
                   detail: String(localized: "Say how the day went, and your words land on the page as you speak."), room: .shell)
      if let offer = subscription.subscription?.offer {
        let amount = PlanFormat.money(offer.aiAllowance)
        FeatureLabel(symbol: "sparkles", title: String(localized: "\(amount) of AI each month"),
                     detail: String(localized: "Coach and Talk share it. Each use costs what the AI provider charges."), room: .shell)
      }
      FeatureLabel(symbol: "laptopcomputer.and.iphone", title: String(localized: "On all your devices"),
                   detail: String(localized: "Sign in anywhere, and Windmill One is on."), room: .shell)
    } header: {
      if !state.offers { Text("What’s included") }
    } footer: {
      footnote(String(localized: "By hand or with your own AI, Windmill stays free. Windmill One keeps it independent."))
    }
    .listRowBackground(ShellPalette.card)
  }

  @ViewBuilder
  private func facts(_ standing: PlanStanding) -> some View {
    let facts = standing.facts(allowance: subscription.allowance)
    if !facts.isEmpty {
      Section {
        ForEach(facts) { fact in
          LabeledContent {
            Text(fact.value).foregroundStyle(ShellPalette.inkDim)
          } label: {
            Text(fact.label).foregroundStyle(ShellPalette.ink)
          }
        }
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  @ViewBuilder
  private func management(of standing: PlanStanding) -> some View {
    if let store = standing.managedStore, store == SubscriptionWire.appStore || subscription.manageURL(for: store) != nil {
      Section {
        manageDoor(store)
        if standing.refundable {
          Button(action: requestRefund) {
            HStack {
              VStack(alignment: .leading, spacing: RoomSpace.small) {
                Text("Request a refund").foregroundStyle(ShellPalette.ink)
                Text("Apple decides. A refund ends Windmill One and the AI that’s left.")
                  .font(ShellType.subheadline)
                  .foregroundStyle(ShellPalette.inkDim)
              }
              Spacer()
              DoorChevron(room: .shell)
            }
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("windmill-one-refund")
        }
      } footer: {
        if let line = standing.manageFooter() { footnote(line) }
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  // The live subscriptions beside the governing one. When two are charged real money they come first, under "You’re paying twice".
  @ViewBuilder
  private var otherSubscriptions: some View {
    let others = subscription.liveOtherSubscriptions
    if !others.isEmpty {
      Section {
        ForEach(others, id: \.subscriptionId) { record in
          LabeledContent {
            Text(PlanFormat.stateLabel(record.state)).foregroundStyle(ShellPalette.inkDim)
          } label: {
            Text(PlanFormat.storeName(record.store)).foregroundStyle(ShellPalette.ink)
          }
          if record.store == SubscriptionWire.appStore { manageDoor(record.store) }
        }
      } header: {
        if paysTwice { Text("You’re paying twice") } else { Text("Other subscriptions") }
      } footer: {
        if paysTwice { footnote(String(localized: "Two subscriptions pay for Windmill One. Keep one and cancel the other where it’s billed.")) }
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  private func manageDoor(_ store: String) -> some View {
    Button { manage(store) } label: {
      HStack {
        Text("Manage subscription").foregroundStyle(ShellPalette.ink)
        Spacer()
        DoorChevron(room: .shell)
      }
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("windmill-one-manage")
  }

  @ViewBuilder
  private func band(_ state: WindmillOneState) -> some View {
    if state.band != .none {
      VStack(spacing: RoomSpace.related) {
        switch state.band {
        case .offer:
          offer(state)
        case .progress:
          outcome(state.progress)
        case .updatePayment(let store):
          primary(String(localized: "Update payment"), identifier: "windmill-one-update-payment") { manage(store) }
        case .readAgain:
          primary(String(localized: "Try again"), identifier: "windmill-one-read-again") { Task { await read() } }
        case .none:
          EmptyView()
        }
      }
      .multilineTextAlignment(.center)
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity)
      .padding(.horizontal, RoomSpace.panel)
      .padding(.vertical, RoomSpace.related)
    }
  }

  // The price with its renewal line, the buy control, then Restore purchase and the terms. What failed is said beside the
  // control it speaks of, and that control becomes its Try again.
  @ViewBuilder
  private func offer(_ state: WindmillOneState) -> some View {
    if state.canBuy { price }
    if state.progress == .purchaseFailed { said(state.progress) }
    if showsBuyControl {
      let subscribe = state.heldBefore ? String(localized: "Subscribe again") : String(localized: "Subscribe")
      primary(state.progress.retry == .purchase ? String(localized: "Try again") : subscribe, identifier: "windmill-one-subscribe") {
        Task { await subscription.buy() }
      }
      .disabled(subscription.isBusy)
    } else if subscription.productState == .failed, state.progress.retry != .restore {
      primary(String(localized: "Try again"), identifier: "windmill-one-price-again") { Task { await subscription.loadProduct() } }
        .disabled(subscription.isBusy)
    }

    if state.progress == .restoring {
      said(state.progress)
    } else {
      if state.progress != .purchaseFailed { said(state.progress) }
      ViewThatFits(in: .horizontal) {
        HStack(spacing: RoomSpace.panel) {
          restore(state.progress)
          policies
        }
        VStack(spacing: 0) {
          restore(state.progress)
          HStack(spacing: RoomSpace.panel) { policies }
        }
      }
    }
  }

  @ViewBuilder
  private var price: some View {
    switch subscription.productState {
    case .loaded(let product):
      VStack(spacing: RoomSpace.small) {
        HStack(alignment: .firstTextBaseline, spacing: RoomSpace.small) {
          Text(product.displayPrice)
            .font(ShellType.title)
            .foregroundStyle(ShellPalette.ink)
          Text(PlanFormat.periodSuffix(product.subscriptionPeriod))
            .font(ShellType.body)
            .foregroundStyle(ShellPalette.inkDim)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("windmill-one-price")
        Text("Renews monthly until you cancel in the App Store.")
          .font(ShellType.meta)
          .foregroundStyle(ShellPalette.inkDim)
      }
    case .idle, .loading:
      ProgressView().frame(minHeight: RoomSpace.minimumTarget)
    case .failed:
      Text("Couldn’t reach the App Store.")
        .font(ShellType.subheadline)
        .foregroundStyle(ShellPalette.inkDim)
        .accessibilityIdentifier("windmill-one-price-failed")
    }
  }

  private func restore(_ progress: PurchaseProgress) -> some View {
    Button(progress.retry == .restore ? "Try again" : "Restore purchase") {
      Task { await subscription.restore() }
    }
    .font(ShellType.meta.weight(.semibold))
    .foregroundStyle(ShellPalette.brand)
    .frame(minHeight: RoomSpace.minimumTarget)
    .accessibilityIdentifier("windmill-one-restore")
  }

  @ViewBuilder
  private var policies: some View {
    Link("Terms", destination: PlanFormat.termsURL)
      .font(ShellType.meta)
      .foregroundStyle(ShellPalette.inkDim)
      .frame(minHeight: RoomSpace.minimumTarget)
    Link("Privacy", destination: PlanFormat.privacyURL)
      .font(ShellType.meta)
      .foregroundStyle(ShellPalette.inkDim)
      .frame(minHeight: RoomSpace.minimumTarget)
  }

  // A purchase the App Store has taken, or one that ended elsewhere: what is so, and the way on.
  @ViewBuilder
  private func outcome(_ progress: PurchaseProgress) -> some View {
    said(progress)
    switch progress {
    case .notAdded:
      primary(String(localized: "Try again"), identifier: "windmill-one-claim-again") { subscription.claimAgain() }
      done
    case .notConfirmed:
      primary(String(localized: "Request a refund"), identifier: "windmill-one-refund-unconfirmed", action: requestRefund)
      done
    case .pending, .received, .on, .boundElsewhere:
      primary(String(localized: "Done"), identifier: "windmill-one-outcome-done") { dismiss() }
    case .adding, .idle, .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled, .restoring:
      EmptyView()
    }
  }

  private var done: some View {
    Button("Done") { dismiss() }
      .font(ShellType.secondaryAction)
      .foregroundStyle(ShellPalette.brand)
      .frame(minHeight: RoomSpace.minimumTarget)
      .accessibilityIdentifier("windmill-one-outcome-done")
  }

  @ViewBuilder
  private func said(_ progress: PurchaseProgress) -> some View {
    if let sentence = progress.sentence {
      Group {
        if let title = progress.title {
          VStack(spacing: RoomSpace.small) {
            Text(title).font(ShellType.action).foregroundStyle(ShellPalette.ink)
            Text(sentence).font(ShellType.subheadline).foregroundStyle(ShellPalette.inkDim)
          }
        } else {
          HStack(spacing: RoomSpace.related) {
            ProgressView()
            Text(sentence).font(ShellType.subheadline).foregroundStyle(ShellPalette.inkDim)
          }
          .frame(minHeight: RoomSpace.minimumTarget)
        }
      }
      .accessibilityElement(children: .combine)
      .accessibilityIdentifier("windmill-one-progress")
    }
  }

  private func primary(_ title: String, identifier: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(title).frame(maxWidth: .infinity)
    }
    .font(ShellType.action)
    .buttonStyle(RoomPrimaryStyle(room: .shell))
    .accessibilityIdentifier(identifier)
  }

  private func footnote(_ line: String) -> some View {
    Text(line).font(ShellType.meta).foregroundStyle(ShellPalette.inkDim)
  }

  // The plan may have changed in the App Store since it was last read, so every opening reads it again under what is shown.
  private func read() async {
    async let price: Void = subscription.loadProduct()
    await subscription.refresh(quietly: true)
    await price
    await subscription.refreshAllowance()
  }

  private func manage(_ store: String) {
    Task {
      await StoreKitActions.manageSubscriptions(store: store, manageURL: subscription.manageURL(for: store), subscription: subscription, openURL: openURL)
      await read()
    }
  }

  private func requestRefund() {
    Task {
      await StoreKitActions.requestRefund(subscription: subscription, openURL: openURL)
      await read()
    }
  }
}

struct WindmillOneSheet: View {
  let subscription: SubscriptionModel
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      WindmillOneScreen(subscription: subscription)
        .toolbarBackground(ShellPalette.canvas, for: .navigationBar)
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
              .disabled(subscription.isBusy)
              .accessibilityIdentifier("windmill-one-done")
          }
        }
        .roomBar(.shell)
    }
    .tint(ShellPalette.brand)
    .presentationDetents([.large])
    .presentationBackground(ShellPalette.canvas)
    .interactiveDismissDisabled(subscription.isBusy)
  }
}
