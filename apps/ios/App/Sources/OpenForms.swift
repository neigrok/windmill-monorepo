import SwiftUI
import Observation
import SyncObservation

// A form with its own Save standing open, whether it holds words no one has saved, and how a door outside the app asks it to
// go (`AppModel.openPendingDoor`): one that holds them asks the person, so none is closed unasked, and one that does not goes.
struct OpenForm {
  let id: AnyHashable
  let holdsWords: Bool
  let ask: @MainActor () -> Void
}

// The forms a room's screens stand open on, each over the one it rose from. A form whose draft its view holds tells here;
// Roadmap's drafts are its models', which the room asks itself (`RoadmapModel.formToAsk`).
@Observable final class OpenForms {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  private(set) var forms: [OpenForm] = []

  // The form in front, while it or one under it holds words: a question can rise only from the form in front, so an
  // unchanged one goes first. With no words held a door closes them all by itself.
  var toAsk: OpenForm? { forms.contains(where: \.holdsWords) ? forms.last : nil }

  func stand(_ form: OpenForm) {
    if let place = forms.firstIndex(where: { $0.id == form.id }) { forms[place] = form } else { forms.append(form) }
  }

  func close(_ id: AnyHashable) { forms.removeAll { $0.id == id } }
}

// On the sheet's outermost view, since a page pushed inside the form takes the form's own page away. A form that holds words
// stays under a swipe and a tap beside it, so they go only by its Cancel or an answer to a door. Of two
// `interactiveDismissDisabled` the outer one counts, so a form sets none of its own.
struct HeldWords: ViewModifier {
  let changed: Bool
  let discard: @MainActor () -> Void
  @Environment(OpenForms.self) private var forms: OpenForms?
  @State private var id = UUID()
  @State private var asks = false

  func body(content: Content) -> some View {
    content
      .interactiveDismissDisabled(changed)
      .onAppear { stand(changed) }
      .onChange(of: changed) { _, changed in stand(changed) }
      .onDisappear { forms?.close(id) }
      .doorQuestion("Discard Changes?", isPresented: $asks, discard: discard)
  }

  func stand(_ changed: Bool) {
    forms?.stand(OpenForm(id: id, holdsWords: changed) { if changed { asks = true } else { discard() } })
  }
}

extension View {
  func holdsWords(_ changed: Bool, discard: @escaping @MainActor () -> Void) -> some View { modifier(HeldWords(changed: changed, discard: discard)) }

  // What a door asks a changed form. The person did not call the question up, so it is an alert, which shows both answers and
  // takes every tap behind it: a confirmation dialog drawn as a popover shows Discard alone, beside the form's live Cancel.
  func doorQuestion(_ title: LocalizedStringKey, isPresented: Binding<Bool>, discard: @escaping @MainActor () -> Void) -> some View {
    alert(title, isPresented: isPresented) {
      Button("Discard", role: .destructive, action: discard)
      Button("Keep editing", role: .cancel) {}
    }
  }
}
