import SwiftUI
import WindmillPlatform

// You › AI services (Shell · iOS S.8): a switch per feature over the one line that says what it uses, each flip its answer at once; an
// unasked one draws off.
struct AiServicesView: View {
  let services: AiServicesModel

  var body: some View {
    Form {
      Section {
        ForEach(services.answers.switches) { setting in
          Toggle(isOn: Binding(get: { setting.on }, set: { services.change(setting.feature, to: $0 ? .on : .off, from: .settings) })) {
            Text(setting.feature.title).foregroundStyle(ShellPalette.ink)
            Text(setting.feature.uses).foregroundStyle(ShellPalette.inkDim)
          }
          .accessibilityIdentifier("ai-services-\(setting.feature.rawValue)")
        }
      } footer: {
        AiServicesPrivacyLink()
      }
      .listRowBackground(ShellPalette.card)
    }
    .scrollContentBackground(.hidden).background(ShellPalette.canvas).tint(ShellPalette.brand)
    .navigationTitle("AI services").navigationBarTitleDisplayMode(.inline)
    .accessibilityIdentifier("ai-services")
  }
}

extension AiServiceAnswers {
  // The AI services row's value in You: the features that are on, in feature order, or Off.
  var summary: String {
    let on = switches.filter(\.on).map(\.feature.title)
    guard !on.isEmpty else { return String(localized: "Off", comment: "The AI services row's value while no AI feature is on") }
    return on.formatted(.list(type: .and, width: .narrow).locale(.app))
  }
}
