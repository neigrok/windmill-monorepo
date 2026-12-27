import SwiftUI
import UIKit

enum ShellType {
  static let display = Font.largeTitle.bold()
  static let title = Font.title.bold()
  static let body = Font.body
  static let action = Font.body.weight(.semibold)
  static let subheadline = Font.subheadline
  static let secondaryAction = Font.subheadline.weight(.semibold)
  static let meta = Font.footnote
  static let caption = Font.caption
}

nonisolated enum JournalType {
  static let bodySize: CGFloat = 17
  static let handSize: CGFloat = 24
  static let lineSpacing: CGFloat = 7
  static let dateTracking: CGFloat = 0.7
  static let body = Font.body
  static let date = Font.caption2.monospacedDigit()

  // `date` as UIKit measures it.
  static func dateFont(at size: DynamicTypeSize) -> UIFont {
    let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
    let digits = [UIFontDescriptor.FeatureKey.type: kNumberSpacingType, .selector: kMonospacedNumbersSelector]
    let font = UIFont.preferredFont(forTextStyle: .caption2, compatibleWith: traits)
    return UIFont(descriptor: font.fontDescriptor.addingAttributes([.featureSettings: [digits]]), size: 0)
  }

  static func handFont(size: CGFloat) -> UIFont {
    UIFont(name: "Caveat-Regular", size: size) ?? .systemFont(ofSize: size)
  }
}

// The font of the journal's words, as the phone's settings have it now. UIKit gives the system's font in the weight Bold Text asks for
// and tells no view when that changes: reading the weight here draws whoever takes the font again.
@propertyWrapper struct JournalBodyFont: DynamicProperty {
  @ScaledMetric(relativeTo: .body) private var size = JournalType.bodySize
  @Environment(\.legibilityWeight) private var weight
  private static let readsWeight = !ProcessInfo.processInfo.arguments.contains("-year-oldkeys")

  var wrappedValue: UIFont {
    if Self.readsWeight { _ = weight }
    return .systemFont(ofSize: size)
  }
}

// The big numeral: the system face, bold, monospaced digits, scaled with the large title and capped, at the scaled size unless
// the host solved a size of its own.
struct GymNumeral: ViewModifier {
  static let scaled = 68.0
  static let cap = 92.0
  @ScaledMetric(relativeTo: .largeTitle) private var size = scaled
  var points: CGFloat? = nil
  func body(content: Content) -> some View {
    content.font(.system(size: points ?? min(size, Self.cap), weight: .bold)).monospacedDigit()
  }
  // The same face as UIKit measures it.
  static func uiFont(_ size: CGFloat) -> UIFont {
    UIFont.monospacedDigitSystemFont(ofSize: size, weight: .bold)
  }
}

nonisolated enum RoomSpace {
  static let small: CGFloat = 4
  static let related: CGFloat = 8
  static let inset: CGFloat = 16
  static let panel: CGFloat = 20
  // Every card on a room's canvas, drawn with continuous corners as `.card`.
  static let cardRadius: CGFloat = 22
  static let minimumTarget: CGFloat = 44
  // The side of the place an icon's key has in a bar's glass, the system's own measure from iOS 26 on.
  static let barKey: CGFloat = 38
  // A row-height control drawn by hand: a labelled floating act, onboarding's top row.
  static let controlHeight: CGFloat = 52
}

extension Shape where Self == RoundedRectangle {
  static var card: RoundedRectangle { RoundedRectangle(cornerRadius: RoomSpace.cardRadius, style: .continuous) }
}
