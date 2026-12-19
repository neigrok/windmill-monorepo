import SwiftUI
import SyncEngine

// Delete account (27a–27g): the sign-out flush, DELETE /v1/me naming the signed-in id, then this phone's discard.
enum AccountDeletion: Equatable {
  case confirming, deleting, failed, deleted(closingOn: Date)

  // The typed email confirms when it is the account's, trimmed and in any case.
  static func confirms(_ typed: String, email: String) -> Bool {
    !email.isEmpty && typed.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare(email) == .orderedSame
  }

  // 27f: the changes the account has not confirmed go with it.
  static func unconfirmedLine(_ count: Int) -> String? {
    if count == 0 { return nil }
    return String(localized: "\(count) changes on this phone haven’t been confirmed by your account. They are deleted too.",
                  locale: .app, comment: "Delete account's line for the changes the account has not confirmed")
  }

  // 27d: the last day a sign-in brings the account back, in the person's locale.
  static func returnLine(_ closingOn: Date, locale: Locale = .app) -> String {
    let day = closingOn.formatted(.app(locale).month(.abbreviated).day())
    return String(localized: "Sign in before \(day) to bring it back.", comment: "The account's last day back: Sign in before Dec 8 to bring it back.")
  }
}

// An account the server closed, or whose session is gone, that this phone still holds until its discard lands.
struct OwedDiscard: Codable, Equatable {
  static let key = "accountDiscardOwed"
  let account: String
  // The day the server named for the close; nil when its answer was a 401.
  let closingOn: Date?

  init(account: String, closingOn: Date?) { self.account = account; self.closingOn = closingOn }

  init?(_ preferences: UserDefaults) {
    guard let data = preferences.data(forKey: Self.key), let owed = try? JSONDecoder().decode(Self.self, from: data) else { return nil }
    self = owed
  }
}

extension AppModel {
  // What the engine has not had confirmed: entries ready to send and sent without an answer.
  var unsentChanges: Int { (runtime?.replicas.primary.status.ready ?? 0) + (runtime?.replicas.primary.status.sent ?? 0) }

  func openAccountDeletion() {
    deletion = .confirming
    telemetry.event("account_delete", properties: ["state": "shown"])
  }

  func cancelAccountDeletion() {
    guard deletion == .confirming || deletion == .failed else { return }
    deletion = nil
    telemetry.event("account_delete", properties: ["outcome": "cancelled"])
  }

  // The server's close, or a 401 after the person confirmed, leaves the phone owing the discard; 27d waits for it to land.
  func deleteAccount() async {
    guard deletion != .deleting, let runtime, let account else { return }
    guard !accountTransition else { return failDeletion() }
    if let owed = discardOwed {
      deletion = .deleting; accountTransition = true; journal.editing = false
      defer { accountTransition = false }
      return await settleDeletion(owed)
    }
    guard let token = runtime.replicas.primary.tokens.token(for: account) else { return failDeletion(reporting: "keychain") }
    journal.editing = false
    guard flushRooms() else { return failDeletion(reporting: "flush") }
    beforeAccountChange()
    defer { journal.talkSeatSettled() }
    deletion = .deleting; accountTransition = true; signingOut = true
    defer { accountTransition = false; signingOut = false }
    let session: JoinedSignOut
    do { session = try await runtime.replicas.signOut() } catch {
      reportBoundary("account_delete", error: error)
      return failDeletion()
    }
    let closingOn: Date?
    do { closingOn = try await runtime.auth.deleteAccount(account, token: token) } catch {
      switch (error as? AuthRefusal)?.code {
      case "unauthorized": closingOn = nil
      case "account-mismatch":
        await session.cancel(); deletion = nil
        telemetry.event("account_delete", properties: ["outcome": "failed"]); return
      default:
        await session.cancel()
        return failDeletion()
      }
    }
    let owed = OwedDiscard(account: account, closingOn: closingOn)
    discardOwed = owed
    await settleDeletion(owed, session: session)
  }

  // 27d once the phone holds none of the account; after a 401 there is no day to name, so the page closes onto You.
  func settleDeletion(_ owed: OwedDiscard, session: JoinedSignOut? = nil) async {
    guard await discard(owed, session: session) else { return failDeletion() }
    guard let closingOn = owed.closingOn else {
      deletion = nil; telemetry.event("account_delete", properties: ["outcome": "failed"]); return
    }
    deletion = .deleted(closingOn: closingOn)
    telemetry.event("account_delete", properties: ["outcome": "ok"])
  }

  // 27e: the field keeps the email and the button reads Try again; `kind` names a phone-side failure Sentry hears of.
  func failDeletion(reporting kind: String? = nil) {
    if let kind { telemetry.failure("account_delete", kind: kind) }
    deletion = .failed
    telemetry.event("account_delete", properties: ["outcome": "failed"])
  }

  // This phone's copy of a closed account and its Coach drafts go; a failure stays owed, holds the rooms and reports.
  func discard(_ owed: OwedDiscard, session held: JoinedSignOut? = nil) async -> Bool {
    guard let runtime else { return false }
    do {
      let bound = try runtime.account() == owed.account
      if bound {
        var session: JoinedSignOut
        if let held { session = held } else { session = try await runtime.replicas.signOut() }
        for attempt in 1...3 {
          do { try await session.finish(.discard); break }
          catch EngineError.signOutChanged where attempt < 3, EngineError.signOutMissed where attempt < 3 { session = try await runtime.replicas.signOut() }
        }
      } else { try runtime.replicas.discardDormant(account: owed.account) }
      try CoachDraftStore().delete(owed.account)
      discardOwed = nil
      if bound { runtime.updateTelemetryIdentity(); forgetAccount(owed.account) }
      return true
    } catch {
      if !SyncEngine.reported(error) { telemetry.failure("account_delete", kind: "unexpected") }
      return false
    }
  }
}

// 27a–27g: the facts, the email that confirms and the act pinned above the home indicator; 27d's Done returns to You.
struct DeleteAccountScreen: View {
  @Bindable var model: AppModel
  @State var typed = ""
  @FocusState var typing: Bool
  @Environment(\.dismiss) var dismiss
  @Environment(\.openURL) var openURL
  var deleting: Bool { model.deletion == .deleting }

  var body: some View {
    Group {
      if case .deleted(let closingOn) = model.deletion { deleted(closingOn) } else { confirmation }
    }
    .background(ShellPalette.canvas)
    .onAppear { if model.deletion == nil { model.openAccountDeletion() } }
    .onDisappear { model.cancelAccountDeletion() }
    .onChange(of: model.deletion) { _, deletion in if deletion == nil { dismiss() } }
    .task(id: model.deletion) {
      // Read as the page opens and after a failed delete, which reset the plan. A read another page began is begun again
      // here, so Delete never waits on one that page let go of; a paused session reads the plan as not known.
      guard model.deletion != .deleting, model.account != nil else { return }
      if case .loaded = model.subscription.readState { return }
      await model.subscription.refresh()
    }
  }

  // The plan's fact, but none while the account is being deleted: the sign-out flush resets the plan it was read from.
  var plan: DeletionPlanFact? { deleting ? nil : DeletionPlanFact(readState: model.subscription.readState) }

  var confirmation: some View {
    let plan = plan
    return Form {
      Section {
        if let plan { planFact(plan) }
        fact("trash", Text("This deletes your Windmill account and its copy in the cloud: your roadmaps, journal pages and gym log."))
        fact("iphone", Text("Every device signs out, and connected tools lose access, right away."))
        fact("clock.arrow.circlepath", Text("For 30 days, you can sign in again to bring it all back. After that, it is deleted for good."))
        fact("square.and.arrow.up", Text("To keep a copy, export it first at windmill.works."))
        if let unconfirmed = AccountDeletion.unconfirmedLine(model.unsentChanges) { fact("icloud.slash", Text(unconfirmed)) }
      } header: {
        Text("Delete your account?").font(.title.weight(.bold)).foregroundStyle(ShellPalette.ink).textCase(nil)
          .padding(.leading, -RoomSpace.inset).padding(.bottom, 8)
      }
      Section {
        TextField("Email", text: $typed).keyboardType(.emailAddress).textContentType(.username)
          .textInputAutocapitalization(.never).autocorrectionDisabled().focused($typing)
          .disabled(deleting).accessibilityIdentifier("delete-account-email").listRowBackground(ShellPalette.card)
      } header: { Text("Type your email to confirm").font(ShellType.meta).foregroundStyle(ShellPalette.inkDim).textCase(nil) } footer: {
        if model.deletion == .failed {
          Text("Couldn’t delete your account. Check your connection and try again.").font(ShellType.meta).foregroundStyle(ShellPalette.danger)
            .accessibilityIdentifier("delete-account-error")
        } else { Text("Signed in as \(model.accountEmail)").font(ShellType.meta).foregroundStyle(ShellPalette.inkDim) }
      }
    }
    .scrollContentBackground(.hidden).foregroundStyle(ShellPalette.ink)
    .listRowBackground(ShellPalette.card)
    .navigationTitle("Delete account").navigationBarTitleDisplayMode(.inline)
    .navigationBarBackButtonHidden(deleting)
    .safeAreaInset(edge: .bottom) {
      VStack(spacing: RoomSpace.related) {
        Button(role: .destructive) { typing = false; Task { await model.deleteAccount() } } label: {
          HStack(spacing: 8) {
            if deleting { ProgressView().tint(ShellPalette.onBrand) }
            Text(deleting ? "Deleting…" : model.deletion == .failed ? "Try again" : "Delete account")
          }.font(ShellType.action).foregroundStyle(ShellPalette.onBrand).frame(maxWidth: .infinity, minHeight: 34)
        }.buttonStyle(.borderedProminent).buttonBorderShape(.capsule).controlSize(.large).tint(ShellPalette.danger)
          .disabled(!AccountDeletion.confirms(typed, email: model.accountEmail) || plan?.holdsDelete == true)
          .accessibilityIdentifier("delete-account-confirm")
        Button("Cancel") { dismiss() }.font(ShellType.body).foregroundStyle(deleting ? ShellPalette.inkFaint : ShellPalette.brand).frame(minHeight: 44)
          .disabled(deleting).accessibilityIdentifier("delete-account-cancel")
      }.padding(.horizontal, RoomSpace.inset).padding(.bottom, 8).background(ShellPalette.canvas)
    }
  }

  func fact(_ symbol: String, _ line: Text) -> some View {
    Label { line.font(ShellType.subheadline).foregroundStyle(ShellPalette.ink) } icon: { Image(systemName: symbol).font(ShellType.subheadline).foregroundStyle(ShellPalette.ink) }
      .listRowBackground(ShellPalette.card)
  }

  // 35a: one short line for each subscription that keeps charging, with its store's page under it.
  @ViewBuilder
  func planFact(_ plan: DeletionPlanFact) -> some View {
    switch plan {
    case .reading:
      Label {
        HStack(spacing: 8) {
          ProgressView().tint(ShellPalette.brand)
          Text("Loading…").font(ShellType.subheadline).foregroundStyle(ShellPalette.inkDim)
        }
      } icon: {
        Image(systemName: "creditcard").font(ShellType.subheadline).foregroundStyle(ShellPalette.ink)
      }
      .accessibilityIdentifier("delete-account-plan-reading")
      .listRowBackground(ShellPalette.card)
    case .unknown:
      chargeFact(Text("Couldn’t load your plan. Any subscription keeps charging until you cancel."), store: SubscriptionWire.appStore, url: nil)
    case .charging(let subscriptions):
      ForEach(subscriptions.indices, id: \.self) { index in
        let subscription = subscriptions[index]
        chargeFact(Text(subscription.line), store: subscription.canManage ? subscription.store : nil, url: subscription.manageURL)
      }
    case .renewalOff:
      fact("creditcard", Text("Windmill One won’t renew, so Apple won’t charge again."))
    }
  }

  func chargeFact(_ line: Text, store: String?, url: URL?) -> some View {
    VStack(alignment: .listRowSeparatorLeading, spacing: 0) {
      fact("creditcard", line)
      if let store {
        Button {
          Task {
            await StoreKitActions.manageSubscriptions(store: store, manageURL: url, subscription: model.subscription, openURL: openURL)
            await model.subscription.refresh()
          }
        } label: {
          Text("Manage subscription").multilineTextAlignment(.leading).frame(minHeight: RoomSpace.minimumTarget)
        }
        .buttonStyle(.borderless).font(ShellType.secondaryAction).foregroundStyle(ShellPalette.brand)
        .accessibilityIdentifier("delete-account-manage-subscription")
      }
    }
    .listRowBackground(ShellPalette.card)
  }

  func deleted(_ closingOn: Date) -> some View {
    VStack(spacing: 10) {
      Spacer()
      Image(systemName: "checkmark.circle").font(.largeTitle).foregroundStyle(ShellPalette.ink).accessibilityHidden(true)
      Text("Your account is deleted").font(.title3.weight(.bold)).foregroundStyle(ShellPalette.ink)
      Text(AccountDeletion.returnLine(closingOn)).font(ShellType.body).foregroundStyle(ShellPalette.inkDim).multilineTextAlignment(.center)
      Spacer()
      Button { model.deletion = nil } label: { Text("Done").frame(maxWidth: .infinity) }
        .font(ShellType.action).buttonStyle(RoomPrimaryStyle(room: .shell)).accessibilityIdentifier("delete-account-done")
    }.padding(.horizontal, RoomSpace.inset).padding(.bottom, 8).frame(maxWidth: .infinity)
      .toolbar(.hidden, for: .navigationBar)
  }
}
