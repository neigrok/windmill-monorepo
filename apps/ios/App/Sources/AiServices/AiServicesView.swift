import SwiftUI
import WindmillPlatform

// You › Settings › AI services (Shell · iOS 38b–38d): a switch per feature, each flip its answer at once; an unasked one draws off.
struct AiServicesView: View {
  let services: AiServicesModel

  var body: some View {
    Form {
      Section {
        ForEach(services.answers.switches) { setting in
          Toggle(isOn: Binding(get: { setting.on }, set: { services.change(setting.feature, to: $0 ? .on : .off, from: .settings) })) {
            AiFeatureLabel(feature: setting.feature)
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

// The AI services row's value (38a, 38e): the symbols of the features on, in feature order, or Off; read as "Coach and Talk on".
struct AiServicesSummary: View {
  let answers: AiServiceAnswers

  var on: [AiFeature] { answers.switches.filter(\.on).map(\.feature) }

  var body: some View {
    Group {
      if on.isEmpty {
        Text("Off", comment: "The AI services row's value while no AI feature is on")
      } else {
        HStack(spacing: RoomSpace.related) {
          ForEach(on, id: \.self) { Image(systemName: $0.symbol) }
        }
      }
    }
    .foregroundStyle(ShellPalette.inkDim)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(spoken)
  }

  var spoken: Text {
    guard !on.isEmpty else { return Text("Off", comment: "The AI services row's value while no AI feature is on") }
    let names = on.map(\.title).formatted(.list(type: .and))
    return Text("\(names) on", comment: "The AI services row's value as VoiceOver reads it: the features that are on, as Coach and Talk")
  }
}
