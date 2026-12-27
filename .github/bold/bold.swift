import UIKit
// THROWAWAY: does the font the journal measures its words with change while the app runs, as Bold Text is turned on? No window is needed.
setvbuf(stdout, nil, _IOLBF, 0)
typealias Set = @convention(c) (Bool) -> Void
let access = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW)
let names = ["_AXSSetEnhanceTextLegibilityEnabled", "_AXSEnhanceTextLegibilitySetEnabled"]
let set = names.compactMap { name in dlsym(access, name).map { (name, unsafeBitCast($0, to: Set.self)) } }.first
print("system \(UIDevice.current.systemVersion), the switch: \(set?.0 ?? "none")")
let words = String(repeating: "I walked along the river in the morning and wrote down what I saw. ", count: 12)
@MainActor func tell(_ name: String) {
  for size in [17.0, 40.0] {
    let paragraph = NSMutableParagraphStyle(); paragraph.lineSpacing = 7; paragraph.paragraphSpacing = 10
    let font = UIFont.systemFont(ofSize: size)
    let height = (words as NSString).boundingRect(with: CGSize(width: 354, height: CGFloat.greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: font, .paragraphStyle: paragraph], context: nil).height
    let line = ("I walked along the river" as NSString).size(withAttributes: [.font: font]).width
    print(String(format: "%@: bold text %@, size %.0f: a line %.1f wide, the page %.1f high, %@", name, UIAccessibility.isBoldTextEnabled ? "on" : "off", size, line, height, font.fontName))
  }
}
MainActor.assumeIsolated {
let observer = NotificationCenter.default.addObserver(forName: UIAccessibility.boldTextStatusDidChangeNotification, object: nil, queue: nil) { _ in print("the system tells of a change") }
tell("before"); set?.1(true); RunLoop.main.run(until: Date(timeIntervalSinceNow: 3)); tell("turned on"); set?.1(false); RunLoop.main.run(until: Date(timeIntervalSinceNow: 3)); tell("turned off")
_ = observer
}
