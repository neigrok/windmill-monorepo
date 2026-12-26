import SwiftUI
import UIKit

// The shell's one sheet: You, under the step that signs a paused account in again and the question that ends in, or a sign-in
// on its own.
struct AccountSheet: View {
  let model: AppModel
  // The step that signs in again is on screen, its leaving included: until it has gone no alert can stand over You.
  @State private var stepUp = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    Group {
      if model.sheet == .you || model.signsInOverYou { YouSheet(model: model) } else { SignInSheet(model: model) }
    }
    .sheet(isPresented: Binding(get: { model.signingInAgain }, set: { if !$0 { model.closeSignInAgain() } }), onDismiss: { stepUp = false }) {
      SignInSheet(model: model).onAppear { stepUp = true }
    }
    .presentationDragIndicator(.hidden)
    .interactiveDismissDisabled(model.signInSession?.isComplete == false || model.signOutSession != nil || model.deletion == .deleting
      || model.subscription.isBusy)
    // A step with a field stands at once, with no page still fading beside it (`SignInSheet.steps`). SwiftUI draws a fade on a thread
    // of its own, and UIKit, sizing the keyboard's bar, asks the field's parents: each can hold the lock the other waits for, for good.
    .animation(model.sheet?.takesKeyboard == true && !KeyboardProbe.fades ? nil : .easeOut(duration: reduceMotion ? 0.2 : 0.28), value: model.sheet)
    .sensoryFeedback(.success, trigger: model.authSuccess)
    .sensoryFeedback(.selection, trigger: model.authSelection)
    .onChange(of: model.sheet, initial: true) { _, sheet in
      if let sheet { model.screenViewed(sheet.telemetryName) }
    }
    .background { AccountConfirmation(model: model, isPresented: (model.identityTaken || model.sheet?.asks == true) && !stepUp).frame(width: 0, height: 0) }
  }
}

struct AccountConfirmation: UIViewControllerRepresentable {
  let model: AppModel
  let isPresented: Bool
  func makeUIViewController(context: Context) -> Presenter { Presenter() }
  func updateUIViewController(_ controller: Presenter, context: Context) {
    controller.model = model
    if isPresented { controller.showConfirmation() } else { controller.dialog?.dismiss(animated: true) }
  }

  final class Presenter: UIViewController {
    var model: AppModel?
    var settling = false
    weak var dialog: UIAlertController?
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); showConfirmation() }
    func afterDismissal(of controller: UIViewController, perform completion: @escaping () -> Void) {
      // A rejected transition can still invoke its completion after dismissal.
      var completed = false
      let finish = {
        guard !completed else { return }
        completed = true
        completion()
      }
      if let transition = controller.transitionCoordinator,
         transition.animate(alongsideTransition: nil, completion: { _ in finish() }) { return }
      controller.dismiss(animated: true, completion: finish)
    }
    func showConfirmation() {
      guard let model, !settling, view.window != nil else { return }
      guard model.identityTaken || model.sheet?.asks == true else {
        dialog?.dismiss(animated: true); return
      }
      var host: UIViewController = self
      while let parent = host.parent { host = parent }
      guard host.presentedViewController == nil else { return }
      let alert = UIAlertController(title: model.adoptionAlertTitle, message: model.adoptionAlertMessage, preferredStyle: .alert)
      let asked = model.pendingAdoptions
      dialog = alert
      for button in model.adoptionButtons {
        let style: UIAlertAction.Style = button.cancels ? .cancel : button.destructive ? .destructive : .default
        alert.addAction(UIAlertAction(title: button.title, style: style) { [weak self, weak alert] _ in
          guard let self, let alert else { return }
          self.settling = true
          let finish: () -> Void = { [weak self] in
            model.performAuthentication {
              await model.press(button, asked: asked)
              self?.settling = false
              self?.showConfirmation()
            }
          }
          self.afterDismissal(of: alert, perform: finish)
        })
      }
      host.present(alert, animated: true)
    }
  }
}
