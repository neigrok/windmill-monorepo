import UIKit

// For the trial alone, never merged. It watches Gym's log while a test flings it, and writes where the log's end stands and how much
// of the screen's foot the bar takes; `HeldFoot` on the log tells it when its margin comes and goes. It draws and changes nothing.
@MainActor enum LogReader {
  static let tall: CGFloat = 4000
  static var watched: UIScrollView?
  static var watch: NSKeyValueObservation?
  static var last = ""
  static let clock = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
  static let file: FileHandle? = {
    let file = FileHandle(forWritingAtPath: "/tmp/windmill-log.txt")
    _ = try? file?.seekToEnd()
    return file
  }()

  static func begin() {
    Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { _ in MainActor.assumeIsolated { look() } }
  }

  // The log is the one list this tall; it is made anew when the room is.
  static func look() {
    if let watched, watched.window != nil { return log(watched) }
    let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
    guard let list = windows.lazy.compactMap({ lookedUp(in: $0) }).first, list !== watched else { return }

    watched = list
    watch = list.observe(\.contentOffset) { list, _ in MainActor.assumeIsolated { log(list) } }
  }

  static func lookedUp(in view: UIView) -> UIScrollView? {
    if let list = view as? UIScrollView, list.contentSize.height > tall { return list }
    return view.subviews.lazy.compactMap { lookedUp(in: $0) }.first
  }

  // time, points left to the end (below zero past it), the bar's part of the foot, the list's whole inset there, how it moves, its length, its offset
  static func log(_ list: UIScrollView) {
    let inset = list.adjustedContentInset.bottom
    let left = list.contentSize.height + inset - list.bounds.height - list.contentOffset.y
    let moves = list.isTracking ? "T" : list.isDecelerating ? "C" : "S"
    let line = String(format: "%.1f %.1f %.1f %@ %.1f %.1f", left, list.safeAreaInsets.bottom, inset, moves, list.contentSize.height, list.contentOffset.y)
    guard line != last else { return }

    last = line
    write(line)
  }

  static func log(_ word: String, _ value: CGFloat = 0) { write(String(format: "NOTE %@ %.1f", word, value)) }

  static func write(_ line: String) { file?.write(Data("\(Date.now.formatted(clock)) \(line)\n".utf8)) }
}
