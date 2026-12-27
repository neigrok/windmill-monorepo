import SwiftUI
import UIKit

// A date's lines as TextKit measures them and as SwiftUI lays them out, one to four of them, in the date's own font at every text size.
@MainActor func measure() {
  print("system \(UIDevice.current.systemVersion), scale \(UIScreen.main.scale)")
  let words = [("latin", "SAT 26 SEP"), ("cyrillic", "СБ 26 СЕНТ."), ("bengali", "শনি 26 সেপ্ট")]
  for (script, line) in words {
    for size in DynamicTypeSize.allCases {
      let digits = [UIFontDescriptor.FeatureKey.type: kNumberSpacingType, .selector: kMonospacedNumbersSelector]
      let styled = UIFont.preferredFont(forTextStyle: .caption2, compatibleWith: UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size)))
      let font = UIFont(descriptor: styled.fontDescriptor.addingAttributes([.featureSettings: [digits]]), size: 0)
      let said = (1...4).map { count in
        let text = Array(repeating: line, count: count).joined(separator: "\n")
        let measured = (text as NSString).boundingRect(with: CGSize(width: 9_000, height: 9_000), options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: font, .tracking: 0.7], context: nil).height
        let view = Text(text).font(Font.caption2.monospacedDigit()).tracking(0.7).fixedSize().environment(\.dynamicTypeSize, size)
        let drawn = UIHostingController(rootView: view).sizeThatFits(in: CGSize(width: 9_000, height: 9_000)).height
        return "\(String(format: "%.4f", measured))/\(String(format: "%.4f", drawn))"
      }
      print("LINES \(script) \(size) \(font.pointSize): \(said.joined(separator: "  "))")
    }
  }
}
@main struct Program: App {
  var body: some Scene { WindowGroup { Color.black.onAppear { setvbuf(stdout, nil, _IONBF, 0); measure(); exit(0) } } }
}
