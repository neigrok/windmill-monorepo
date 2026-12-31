import SwiftUI
import UIKit

// A field for what iOS suggests over the keyboard, as the code of an email it has just read. It is UIKit's own, because
// SwiftUI's `TextField` takes the tap on a suggestion and stays empty (iOS 27.3).
struct SuggestedField: UIViewRepresentable {
  let prompt: LocalizedStringResource
  @Binding var text: String
  let content: UITextContentType
  let keyboard: UIKeyboardType

  func makeUIView(context: Context) -> UITextField {
    let field = UITextField()
    field.textContentType = content
    field.keyboardType = keyboard
    field.autocapitalizationType = .none
    field.autocorrectionType = .no
    field.font = .preferredFont(forTextStyle: .body)
    field.adjustsFontForContentSizeCategory = true
    field.textColor = UIColor(ShellPalette.ink)
    field.tintColor = UIColor(ShellPalette.brand)
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    field.setContentHuggingPriority(.required, for: .vertical)
    field.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
    return field
  }

  func updateUIView(_ field: UITextField, context: Context) {
    context.coordinator.text = $text
    field.placeholder = prompt.text()
    if field.text != text { field.text = text }
  }

  func makeCoordinator() -> Coordinator { Coordinator(text: $text) }

  final class Coordinator: NSObject {
    var text: Binding<String>
    init(text: Binding<String>) { self.text = text }

    // What the binding refuses or rewrites is shown as the binding has it.
    @objc func changed(_ field: UITextField) {
      text.wrappedValue = field.text ?? ""
      if field.text != text.wrappedValue { field.text = text.wrappedValue }
    }
  }
}
