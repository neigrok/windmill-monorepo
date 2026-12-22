import SwiftUI

// What Windmill One's row in You says (Shell · iOS S.13): what the account holds, or where a purchase of its own stands.
enum WindmillOneLine: Equatable {
  // Windmill One is on, or the account may buy it: what it gives.
  case gives(on: Bool)
  // A fact of the subscription or of a purchase that asks nothing of the person.
  case stands(String)
  // A fact that waits on the person.
  case needsYou(String)
  // An account that cannot buy, or whose plan is not known, is offered nothing: Plan, and what is known of it.
  case plan(String?)

  // A purchase the account does not show yet comes first, then a payment that failed, then two subscriptions paid at once.
  init(_ state: WindmillOneState, paysTwice: Bool, locale: Locale = .app) {
    if state.progress == .received {
      self = .stands(String(localized: "Confirming"))
      return
    }
    if state.progress == .notAdded {
      self = .needsYou(String(localized: "Couldn’t add your purchase"))
      return
    }

    switch state.standing {
    case .grace, .onHold:
      self = .needsYou(String(localized: "Payment didn’t go through", comment: "Windmill One's row in You, while its payment fails or it is on hold"))
    case .activeRenewing where paysTwice:
      self = .needsYou(String(localized: "You’re paying twice"))
    case .activeRenewing(_, _, _, _, _, let renewalSlack, _):
      self = renewalSlack ? .stands(String(localized: "Renewing")) : .gives(on: true)
    case .activeEnds(let endsOn, _, _):
      let day = PlanFormat.shortDate(endsOn, locale: locale)
      self = .stands(String(localized: "Ends \(day)"))
    case .paused:
      self = .stands(String(localized: "Paused"))
    case .ownerActive:
      self = .gives(on: true)
    case .free, .ended, .refunded:
      self = state.canBuy ? .gives(on: false) : .plan(String(localized: "Free"))
    case .loading:
      self = .plan(nil)
    case .unavailable:
      self = .plan(String(localized: "Couldn’t load", comment: "The Plan row's value in You, when the account's plan could not be read"))
    }
  }
}

// One minimum height in every state, so the rows under it stay where they are as the account's answer lands.
struct WindmillOneRow: View {
  let line: WindmillOneLine

  var body: some View {
    Group {
      switch line {
      case .gives(let on):
        portrait(on ? String(localized: "Windmill One is on") : String(localized: "Windmill One")) {
          Text("Journal by voice, more from Coach", comment: "What Windmill One gives, under its name in You")
        }
      case .stands(let fact):
        portrait(String(localized: "Windmill One")) { Text(fact) }
      case .needsYou(let fact):
        portrait(String(localized: "Windmill One")) {
          HStack(alignment: .firstTextBaseline, spacing: 5) {
            Image(systemName: "exclamationmark.circle").accessibilityHidden(true)
            Text(fact)
          }.foregroundStyle(ShellPalette.ink)
        }
      case .plan(let value):
        SettingRow(title: LocalizedStringResource("Plan", comment: "You's row for the subscription of a person who cannot buy one here: Free"),
                   values: [value].compactMap { $0 })
      }
    }.frame(minHeight: 60).roomMotion(line)
  }

  private func portrait(_ title: String, @ViewBuilder _ line: @escaping () -> some View) -> some View {
    PortraitRow(title: title) { Roundel(picture: Image(decorative: WindmillOneScreen.picture)) } line: { line() }
  }
}
