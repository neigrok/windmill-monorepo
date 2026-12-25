import SwiftUI
import AuthenticationServices
import CryptoKit

// The two ways into an account, Apple's where this build offers it, then email. Both wait for a connection, and for a
// sign-in under way to finish.
struct SignInDoors: View {
  let model: AppModel

  var body: some View {
    VStack(spacing: RoomSpace.inset) {
      AppleDoor(model: model)
      EmailDoor(model: model)
      if model.offline { Text("Sign-in needs a connection.").font(ShellType.meta).foregroundStyle(ShellPalette.inkDim) }
    }
  }
}

struct EmailDoor: View {
  let model: AppModel

  var body: some View {
    let waits = model.signInTry == .slow
    Button { model.useEmail() } label: {
      Text(model.runtime?.settings.appleEnabled == true ? "Use email instead" : "Continue with email")
        .multilineTextAlignment(.center).opacity(waits ? 0 : 1)
        .frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
    }
    .font(ShellType.action).foregroundStyle(ShellPalette.brand).buttonStyle(.plain)
    .disabled(model.offline || model.signInWaits || waits).accessibilityIdentifier("email-sign-in")
    .modifier(SignInWait(shows: waits))
  }
}

// A sign-in that takes its time shows in the place of a button's words, which the button hides itself, so nothing moves: of *Use
// email instead* under Apple's door, as Apple's own button takes nothing over it, and of *Create account*. VoiceOver goes there
// from the button that was pressed, and hears it once.
struct SignInWait: ViewModifier {
  let shows: Bool
  @AccessibilityFocusState private var heard: Bool

  func body(content: Content) -> some View {
    content.accessibilityHidden(shows).overlay {
      if shows {
        ProgressView().tint(ShellPalette.brand).accessibilityLabel("Signing in…").accessibilityFocused($heard).onAppear { heard = true }
      }
    }
  }
}

// Continue with Apple: Apple's own button, and over the fake server its likeness, one text size as Apple's is, which signs in without Apple's sheet.
struct AppleDoor: View {
  let model: AppModel
  @State private var nonce = ""
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    if model.runtime?.settings.appleEnabled == true {
      if model.runtime?.settings.modelServer == true {
        Button {
          model.performAuthentication {
            guard let auth = model.runtime?.auth else { model.error = String(localized: "Sign-in is unavailable."); return }
            await model.authenticateApple { token in
              return try auth.authorizeFakeApple(token: token)
            }
          }
        } label: {
          HStack { Image(systemName: "apple.logo"); Text("Continue with Apple") }.font(ShellType.action).dynamicTypeSize(.large)
            .frame(maxWidth: .infinity).frame(height: 52).foregroundStyle(colorScheme == .dark ? .black : .white).background(colorScheme == .dark ? .white : .black, in: Capsule())
        }.disabled(model.signInTry != .none || model.signInPending).disabled(model.offline).opacity(model.offline ? 0.4 : 1).accessibilityIdentifier("apple-sign-in")
      } else {
        SignInWithAppleButton(.continue) { request in
          nonce = UUID().uuidString + UUID().uuidString
          request.requestedScopes = [.fullName, .email]
          request.nonce = SHA256.hash(data: Data(nonce.utf8)).map { String(format: "%02x", $0) }.joined()
        } onCompletion: { result in
          model.performAuthentication {
            do {
              let authorization = try result.get()
              guard let credential = authorization.credential as? ASAuthorizationAppleIDCredential,
                    let data = credential.identityToken, let identityToken = String(data: data, encoding: .utf8), let auth = model.runtime?.auth else { throw URLError(.cannotParseResponse) }
              let name = credential.fullName.map { PersonNameComponentsFormatter().string(from: $0) } ?? ""
              let authorizationCode = credential.authorizationCode.flatMap { String(data: $0, encoding: .utf8) }
              let nonce = nonce
              await model.authenticateApple { token in try await auth.apple(identityToken: identityToken, nonce: nonce, authorizationCode: authorizationCode, name: name, token: token) }
            } catch {
              let cancelled = (error as? ASAuthorizationError)?.code == .canceled
              model.telemetry.event("auth_signed_in", properties: ["method": "apple", "outcome": cancelled ? "cancelled" : "failed"])
              if !cancelled { model.telemetry.failure("auth_apple", kind: "unexpected") }
              if !cancelled { model.error = String(localized: "Couldn't continue with Apple. Try again, or use email instead.") }
            }
          }
        }.signInWithAppleButtonStyle(colorScheme == .dark ? .white : .black).frame(height: 52).clipShape(Capsule())
          .disabled(model.signInTry != .none || model.signInPending).disabled(model.offline).opacity(model.offline ? 0.4 : 1)
      }
    }
  }
}
