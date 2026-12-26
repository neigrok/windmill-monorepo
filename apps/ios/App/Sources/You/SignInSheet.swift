import SwiftUI

// A sign-in and its steps, over the room or You that opened it: what it is for and its two doors, the address and the code
// that email takes, and the questions Apple's leaves open.
struct SignInSheet: View {
  @Bindable var model: AppModel
  @FocusState var focusedInput: AppModel.Sheet?
  @State var signInLink = ""
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @Environment(\.dynamicTypeSize) var typeSize
  var receipt: Bool { model.sheet == .appleAdded || (model.sheet?.asks == true && model.appleLinkedReceipt) }
  var inputStep: Bool { model.sheet?.takesKeyboard == true }
  var inputSurface: Color { ShellPalette.raised }
  var ink: Color { ShellPalette.ink }
  var dim: Color { ShellPalette.inkDim }
  var faint: Color { ShellPalette.inkFaint }
  var brand: Color { ShellPalette.brand }
  // Only the email door says it also creates an account; the address Apple asks for opens one that exists.
  var addressNote: LocalizedStringResource? { model.sheet == .appleAddress ? nil : "New here? This also creates your account." }

  var body: some View {
    NavigationStack {
      steps.background(ShellPalette.canvas)
        .navigationTitle(title).navigationBarTitleDisplayMode(.inline).toolbarBackground(ShellPalette.canvas, for: .navigationBar)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { backOrClose }
          ToolbarItem(placement: .confirmationAction) {
            if model.sheet?.asks == true {
              Button("Done") { model.choose("close", screen: "you"); model.closeSheet() }.tint(brand)
            } else if inputStep {
              Button("Close", role: .cancel, action: closeSignIn)
            }
          }
        }.roomBar(.shell)
    }
    .tint(brand)
    .presentationDragIndicator(.hidden)
    .presentationDetents(model.compactSignInStep && !typeSize.isAccessibilitySize ? [.medium] : [.large])
    .presentationBackground(ShellPalette.canvas)
    .onChange(of: model.sheet, initial: true) { _, step in
      if ["today", "outer"].contains(KeyboardProbe.shape) { focusedInput = inputStep && !(KeyboardProbe.shape == "today" && step == .link) ? step : nil }
    }
    .onChange(of: focusedInput) { old, new in KeyboardProbe.say("FOCUS \(old?.rawValue ?? "none") to \(new?.rawValue ?? "none") at step \(model.sheet?.rawValue ?? "none") after \(Int(KeyboardProbe.now() - KeyboardProbe.lifted))") }
  }

  // The step that signs a paused account in again says so itself, over the account it is for.
  var title: Text {
    switch model.sheet {
    case .keep: Text(verbatim: "")
    case .roomSignIn where model.signInFor == .again: Text(verbatim: "")
    case .appleQuestion, .appleAdded, .appleNoAccount, .appleExpired: Text("Apple")
    case .roomSignIn, .address, .appleAddress, .code, .link, .adoption, .discardAdoption, .you, nil: Text("Sign in")
    }
  }

  @ViewBuilder var backOrClose: some View {
    if inputStep {
      Button("Back", systemImage: "chevron.left", action: goBack)
    } else if model.signingInAgain, model.sheet == .roomSignIn {
      SheetClose(word: "Close") { model.closeSignInAgain() }
    } else if model.sheet == .keep {
      Button("Close") { model.cancelAuthentication(); model.closeKeep() }
    } else if model.sheet == .roomSignIn {
      Button("Close") { model.closeSheet() }
    } else if model.compactSignInStep {
      Button("Close") { model.cancelAuthentication(); model.closeAppleStep() }
    }
  }

  func goBack() {
    guard inputStep else { return }
    model.cancelAuthentication(); model.choose("back", screen: model.sheet?.telemetryName ?? "keep"); model.error = nil
    if model.sheet == .code { model.sheet = model.appleTicket == nil ? .address : .appleAddress }
    else if model.sheet == .appleAddress { model.sheet = model.account == nil ? .appleQuestion : model.appleOrigin }
    else { model.sheet = model.signInFor == nil ? .keep : .roomSignIn }
  }

  func closeSignIn() {
    guard inputStep else { return }
    if model.signingInAgain { model.closeSignInAgain(); return }
    model.cancelAuthentication()
    if model.sheet == .appleAddress || model.appleTicket != nil { model.closeAppleStep(); return }
    model.choose("close", screen: model.sheet?.telemetryName ?? "keep")
    model.error = nil; model.sheet = nil
  }

  var steps: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        switch model.sheet {
        case .keep: keep
        case .roomSignIn: if let reason = model.signInFor { signIn(for: reason) }
        case .address, .appleAddress, .code, .link: if let step = model.sheet { if KeyboardProbe.shape == "today" { fieldPage(step) } else { FieldPages(step: step, focus: $focusedInput, page: fieldPage) } }
        case .adoption, .discardAdoption: if model.appleLinkedReceipt { appleAdded } else { code }
        case .appleQuestion: appleQuestion
        case .appleAdded: appleAdded
        case .appleNoAccount: appleNoAccount
        case .appleExpired: appleExpired
        case .you, nil: EmptyView()
        }
        if model.sheet != .code, let error = model.error { errorText(error) }
      }.padding(.horizontal, 24).padding(.top, receipt ? 218 : inputStep ? 130 : model.compactSignInStep ? 18 : 14).padding(.bottom, inputStep ? 0 : 26)
        // The pages with a field are a stack of their own: a page still fading from the step before goes with the stack it stood in.
        .id(inputStep)
    }.defaultScrollAnchor(inputStep ? .bottom : .top).foregroundStyle(ink).font(ShellType.body)
  }

  func head(_ symbol: String) -> some View {
    Image(systemName: symbol).font(.largeTitle).foregroundStyle(brand).accessibilityHidden(true)
  }

  var appleQuestion: some View {
    VStack(alignment: .leading, spacing: 10) {
      head("person.crop.circle.badge.questionmark")
      Text("Already on Windmill?").font(ShellType.title)
      Text("This Apple ID doesn't open a Windmill account yet. If you have one, confirm its email and Apple will open it too.").font(ShellType.body).tracking(-0.3).foregroundStyle(dim).lineSpacing(2)
      VStack(spacing: 12) {
        equalButton("Use my account") { model.useAppleAccount() }
        equalButton("Create account", waits: model.signInTry == .slow) { model.performAuthentication { await model.createAppleAccount() } }
      }.padding(.top, 14)
    }
  }

  var appleNoAccount: some View {
    VStack(alignment: .leading, spacing: 10) {
      head("person.crop.circle.badge.questionmark")
      Text("No account at this email").font(ShellType.title)
      Text("\(model.email) doesn't open a Windmill account. Try the address you signed up with, or create one with Apple.").font(ShellType.body).tracking(-0.3).foregroundStyle(dim).lineSpacing(2)
      VStack(spacing: 12) {
        equalButton("Try another email") { model.cancelAuthentication(); model.choose("change_email", screen: "apple_no_account"); model.error = nil; model.code = ""; model.sheet = .appleAddress }
        equalButton("Create account", waits: model.signInTry == .slow) { model.performAuthentication { await model.createAppleAccount() } }
      }.padding(.top, 14)
    }
  }

  var appleExpired: some View {
    VStack(alignment: .leading, spacing: 10) {
      head("clock.arrow.circlepath")
      Text("Continue with Apple again").font(ShellType.title)
      Text(AuthRefusal.expired.message).foregroundStyle(dim).lineSpacing(3)
      SignInDoors(model: model).padding(.top, 14)
    }
  }

  var appleAdded: some View {
    VStack(alignment: .leading, spacing: 12) {
      receiptSymbol
      Text("Apple added").font(ShellType.title)
      Text("Apple now opens \(model.appleReceiptEmail).").font(ShellType.subheadline).foregroundStyle(dim)
      Text(model.code).font(ShellType.body).frame(maxWidth: .infinity, minHeight: 60, alignment: .leading).padding(.horizontal, 18)
        .background(inputSurface, in: RoundedRectangle(cornerRadius: 16)).overlay(RoundedRectangle(cornerRadius: 16).stroke(brand, lineWidth: 1.5)).padding(.top, 8)
    }
  }

  @ViewBuilder var receiptSymbol: some View {
    if #available(iOS 26.0, *) {
      if reduceMotion { head("checkmark.circle").transition(.opacity) }
      else { head("checkmark.circle").transition(.symbolEffect(.drawOn)) }
    } else { head("checkmark.circle") }
  }

  func equalButton(_ label: LocalizedStringResource, waits: Bool = false, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(label).font(ShellType.secondaryAction).foregroundStyle(brand).opacity(waits ? 0 : 1).frame(maxWidth: .infinity, minHeight: 27)
    }
    .buttonStyle(RoomSecondaryStyle()).controlSize(.large).buttonBorderShape(.capsule).tint(brand)
    .modifier(SignInWait(shows: waits))
  }

  func errorText(_ error: String) -> some View { Text(error).font(ShellType.meta).foregroundStyle(brand).accessibilityIdentifier("auth-error") }

  // The sign-in a room opens for one of its own verbs says that verb (Roadmap · iOS 09.2a, 09.9a, 09.10b); Talk says first
  // what it is part of, and that it works on an account that has it (Journal · iOS 03T.02); You's names the paused account.
  func signIn(for reason: AppModel.RoomSignIn) -> some View {
    VStack(alignment: .leading, spacing: 14) {
      VStack(alignment: .leading, spacing: 6) {
        Group {
          switch reason {
          case .fork: Text("Sign in to fork this roadmap.")
          case .link: Text("Sign in to open this roadmap.")
          case .share: Text("Sign in to share this roadmap.")
          case .talk: Text("Talk is part of Windmill One.")
          case .again: Text("Sign in again")
          }
        }.font(ShellType.title)
        switch reason {
        case .talk: Text("Sign in to use it on an account that has it.").font(ShellType.body).foregroundStyle(dim)
        case .again: Text(model.accountEmail).font(ShellType.subheadline).foregroundStyle(dim)
        case .fork, .link, .share: EmptyView()
        }
      }
      doors
    }
  }

  // From a room the sheet keeps what the phone holds; from Where to start? it brings the account back (02b).
  var keep: some View {
    let returning = model.welcome, journal = model.selectedRoom == .journal
    return VStack(alignment: .leading, spacing: 14) {
      head(returning ? "person.crop.circle.badge.checkmark" : "icloud.and.arrow.up")
      Text(returning ? "Pick up where you left off" : journal ? "Keep your pages" : model.keepRoutines ? "Keep your routines" : "Keep your log").font(ShellType.title)
      Text(returning ? "Your pages and log come back to this phone."
           : journal ? "They live only on this phone. Sign in to back them up and open them on the web."
           : model.keepRoutines ? "Your routines live only on this phone. Sign in to back them up and open them on the web. This Coach conversation and photo stay on this phone." : "It lives only on this phone. Sign in to back it up and open it on the web.").foregroundStyle(dim).lineSpacing(4)
      doors
    }
  }

  // Without a server to sign in to there is no door, and the sheet says where the work stays.
  @ViewBuilder var doors: some View {
    if model.canSignIn {
      SignInDoors(model: model).padding(.top, 10)
    } else {
      Text("Backup is not connected in this build. Your work stays on this phone.").font(ShellType.subheadline).foregroundStyle(dim)
    }
  }

  @ViewBuilder func fieldPage(_ step: AppModel.Sheet) -> some View {
    switch step {
    case .address, .appleAddress: address(step)
    case .code: code
    case .link: link
    case .keep, .roomSignIn, .you, .adoption, .discardAdoption, .appleQuestion, .appleAdded, .appleNoAccount, .appleExpired: EmptyView()
    }
  }

  // What is typed on a step. While the server is asked, and once the step has been left, its field takes nothing more.
  func typed(_ text: Binding<String>, on step: AppModel.Sheet) -> Binding<String> {
    Binding(get: { text.wrappedValue }, set: { if !model.working, model.sheet == step { text.wrappedValue = $0 } })
  }

  func address(_ step: AppModel.Sheet) -> some View {
    VStack(alignment: .leading, spacing: 18) {
      Image(systemName: "envelope").font(.system(size: 25)).foregroundStyle(brand)
      Text(step == .appleAddress ? "Your Windmill email" : "Sign in with email").font(ShellType.title)
      Text(step == .appleAddress ? "We’ll send a code to confirm it’s yours." : "We'll send a six-digit code.").font(ShellType.subheadline).foregroundStyle(dim)
      TextField("Email address", text: typed($model.email, on: step)).keyboardType(.emailAddress).textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled().focused($focusedInput, equals: step)
        .padding(18).background(inputSurface, in: RoundedRectangle(cornerRadius: 18)).overlay(RoundedRectangle(cornerRadius: 18).stroke(brand)).accessibilityIdentifier("email-address")
      Button { model.performAuthentication { await model.sendCode() } } label: {
        Text("Send code").frame(maxWidth: .infinity)
      }.font(ShellType.action).buttonStyle(RoomPrimaryStyle(room: .shell)).disabled(model.working || !model.email.contains("@"))
      if let addressNote { Text(addressNote).font(ShellType.meta).foregroundStyle(dim) }
    }
  }

  var link: some View {
    VStack(alignment: .leading, spacing: 18) {
      Image(systemName: "envelope").font(.system(size: 25)).foregroundStyle(brand)
      Text("Your sign-in link").font(ShellType.title)
      Text("Works once and lasts 15 minutes.").font(ShellType.subheadline).foregroundStyle(dim)
      TextField("Sign-in link or token", text: typed($signInLink, on: .link)).textInputAutocapitalization(.never).autocorrectionDisabled().focused($focusedInput, equals: .link)
        .padding(18).background(inputSurface, in: RoundedRectangle(cornerRadius: 18)).accessibilityIdentifier("sign-in-link")
      Button { model.performAuthentication { await model.verifyLink(signInLink) } } label: {
        Text("Sign in").frame(maxWidth: .infinity)
      }.font(ShellType.action)
        .buttonStyle(RoomPrimaryStyle(room: .shell)).disabled(model.working || signInLink.isEmpty).accessibilityIdentifier("sign-in-link-submit")
      Button(model.runtime?.settings.appleEnabled == true ? "Use email instead" : "Continue with email") { model.cancelAuthentication(); model.error = nil; model.sheet = .address }.frame(minHeight: 44)
    }
  }

  var code: some View {
    VStack(alignment: .leading, spacing: 16) {
      Image(systemName: "envelope").font(.system(size: 25)).foregroundStyle(brand)
      Text("Check your email").font(ShellType.title)
      HStack(spacing: 7) {
        Text("Sent to \(model.email)").font(ShellType.subheadline).foregroundStyle(dim)
        Button("Change") { model.cancelAuthentication(); model.choose("change_email", screen: "code"); model.error = nil; model.sheet = model.appleTicket == nil ? .address : .appleAddress }.font(ShellType.secondaryAction).foregroundStyle(brand)
      }
      TextField("6-digit code", text: typed(Binding(get: { model.code }, set: { model.code = String(TypedNumber.plain($0).filter { $0.isASCII && $0.isNumber }.prefix(6)) }), on: .code)).keyboardType(.numberPad).textContentType(.oneTimeCode).focused($focusedInput, equals: .code)
        .padding(18).frame(minHeight: 60).background(inputSurface, in: RoundedRectangle(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).stroke(brand, lineWidth: 1.5)).accessibilityIdentifier("email-code")
        .overlay(alignment: .trailing) { if model.signInTry == .slow { ProgressView().tint(brand).padding(.trailing, 18) } }
        .onChange(of: model.code) { _, value in
          if value.count == 6 { model.performAuthentication { await model.verifyCode() } }
        }
      if let error = model.error { errorText(error) }
      else { Text("It works once and lasts 15 minutes.").font(ShellType.meta).foregroundStyle(faint) }
      if model.appleTicket == nil {
        Button("Use a sign-in link") { model.cancelAuthentication(); model.code = ""; model.sheet = .link }
          .frame(minHeight: 44).accessibilityIdentifier("link-sign-in")
      }
      TimelineView(.periodic(from: .now, by: 1)) { context in
        let remaining = max(0, 30 - Int(context.date.timeIntervalSince(model.codeSentAt ?? .distantPast)))
        let clock = Duration.seconds(remaining).formatted(.time(pattern: .minuteSecond).locale(.app))
        Button(remaining == 0 ? "Resend code" : "Resend code in \(clock)") { model.performAuthentication { await model.sendCode() } }
          .font(ShellType.secondaryAction).foregroundStyle(remaining == 0 ? brand : faint).disabled(remaining > 0 || model.working).frame(minHeight: 44, alignment: .leading)
      }
    }
  }
}

// The pages with a field, one after another. A field that leaves gives the keyboard up, and the phone would drop it and raise it
// again for the next one: so the page left stays behind the new one, unseen, for as long as its field holds the keyboard.
struct FieldPages<Page: View>: View {
  let step: AppModel.Sheet
  let focus: FocusState<AppModel.Sheet?>.Binding
  @ViewBuilder let page: (AppModel.Sheet) -> Page
  // The step whose field holds the keyboard.
  @State private var holder: AppModel.Sheet?
  private var pages: [AppModel.Sheet] { holder == step ? [step] : [holder, step].compactMap { $0 } }

  var body: some View {
    ZStack(alignment: .topLeading) {
      ForEach(pages) { stands in
        page(stands).frame(height: stands == step ? nil : 0, alignment: .top).opacity(stands == step ? 1 : 0)
          .allowsHitTesting(stands == step).accessibilityHidden(stands != step)
          // Each page asks for the keyboard itself, for asked from around the pages the field may not stand yet, and is passed over.
          .onChange(of: stands == step, initial: true) { _, isNow in if isNow, KeyboardProbe.shape != "outer" { KeyboardProbe.say("ASKS \(stands.rawValue) after \(Int(KeyboardProbe.now() - KeyboardProbe.lifted))"); focus.wrappedValue = stands } }
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidEndEditingNotification)) { _ in if KeyboardProbe.shape != "stays" { holder = nil } }
    .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidBeginEditingNotification)) { _ in if KeyboardProbe.shape != "stays" || holder == nil { holder = step } }
  }
}
