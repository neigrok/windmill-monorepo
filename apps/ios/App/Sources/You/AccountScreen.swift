import SwiftUI

// Account (Shell · iOS S.7), behind the name in You: how the account signs in, then the two ways out of it. A paused session
// reads no sign-in methods, so only the ways out stand.
struct AccountScreen: View {
  let model: AppModel
  let deleteAccount: () -> Void

  var body: some View {
    List {
      if !model.authPaused { signInMethods }
      Section {
        Button(role: .destructive) { model.performAuthentication { await model.beginSignOut() } } label: {
          Text("Sign out").foregroundStyle(ShellPalette.danger)
        }.accessibilityIdentifier("sign-out")
        Button(role: .destructive, action: deleteAccount) {
          Text("Delete account").foregroundStyle(ShellPalette.danger)
        }.disabled(model.signOutSession != nil).accessibilityIdentifier("delete-account")
      } footer: {
        if let refusal = model.signOutRefusal { Text(refusal).foregroundStyle(ShellPalette.danger).accessibilityIdentifier("sign-out-error") }
      }.listRowBackground(ShellPalette.card)
    }
    .listStyle(.insetGrouped).scrollContentBackground(.hidden).background(ShellPalette.canvas).listRowSeparatorTint(ShellPalette.line)
    .navigationTitle(Text("Account", comment: "The person's Windmill account: the page behind their name in You")).navigationBarTitleDisplayMode(.inline)
    .accessibilityIdentifier("account")
    .onAppear { model.screenViewed("account") }
  }

  private var signInMethods: some View {
    Section {
      method(String(localized: "Email"), model.accountEmail, symbol: "envelope")
      if let apple = model.signInMethods.first(where: { $0.kind == "apple" }) {
        Button { model.askToRemoveApple() } label: {
          method(String(localized: "Apple"), apple.relay ? String(localized: "Hide My Email") : apple.email, symbol: "apple.logo").contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityIdentifier("apple-method")
          .confirmationDialog("Remove Apple?", isPresented: Binding(get: { model.removingApple }, set: { if !$0 { model.cancelAppleRemoval() } }),
                              titleVisibility: .visible) {
            Button("Remove Apple", role: .destructive) { model.confirmAppleRemoval() }
            Button("Cancel", role: .cancel) { model.cancelAppleRemoval() }
          } message: {
            Text("You'll sign in with \(model.accountEmail) instead. Apple won't open this account.")
          }
          .swipeActions { Button("Remove Apple", role: .destructive) { model.askToRemoveApple() } }
      } else {
        AppleDoor(model: model)
      }
    } header: { Text("How you sign in").foregroundStyle(ShellPalette.inkDim) } footer: {
      if let footer = model.runtime?.settings.signInFooter(model.signInMethods) { Text(footer).foregroundStyle(ShellPalette.inkDim) }
    }.listRowBackground(ShellPalette.card)
  }

  private func method(_ name: String, _ address: String, symbol: String) -> some View {
    LabeledContent {
      Text(address).foregroundStyle(ShellPalette.inkDim)
    } label: {
      Label { Text(name).foregroundStyle(ShellPalette.ink) } icon: { Image(systemName: symbol).foregroundStyle(ShellPalette.inkDim) }
    }
  }
}
