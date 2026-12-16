import SwiftUI
import WindmillPlatform

// You › Settings › AI services (Shell · iOS 38b–38d): a switch for each feature, its row the ask's, and the Privacy policy
// beneath. A flip is that feature's answer, saved at once; an unasked feature draws off. Signed out, the switches are this
// phone's answers.
struct AiServicesView: View {
  let services: AiServicesModel

  var body: some View {
    Form {
      Section {
        ForEach(services.answers.switches) { setting in
          Toggle(isOn: Binding(get: { setting.on }, set: { services.turn(setting.feature, on: $0) })) {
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

// The AI services row's value in You › Settings (38a, 38e): the symbols of the features that are on, in feature order, or
// Off when none is; read as words, as "Coach and Talk on".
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
