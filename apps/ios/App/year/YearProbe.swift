#if DEBUG && targetEnvironment(simulator)
import DomainKit
import Foundation
import JournalDomain
import SwiftUI
import SyncCore
import Synchronization
import UIKit

// THROWAWAY, never merged. How long the main thread is held while a journal of `-year-days` pages, each of `-year-parts` paragraphs of
// about 160 characters, opens, and from a tap on its page to the keyboard. Every time is in milliseconds from the start of the process. Nothing here ends the app.
@MainActor enum YearProbe {
  nonisolated static func value(_ name: String) -> String? {
    let arguments = ProcessInfo.processInfo.arguments
    guard let at = arguments.firstIndex(of: "-year-" + name), at + 1 < arguments.count else { return nil }
    return arguments[at + 1]
  }
  nonisolated static let log = value("log")
  nonisolated static func say(_ line: String) {
    guard let log, let out = fopen(log, "a") else { return }
    fputs(line + "\n", out); fclose(out)
  }

  nonisolated static func uptime() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
  nonisolated static let born: Double = {
    var info = kinfo_proc(), size = MemoryLayout<kinfo_proc>.stride, name = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
    guard sysctl(&name, 4, &info, &size, nil, 0) == 0 else { return uptime() }
    let start = info.kp_proc.p_starttime
    return uptime() - (Date().timeIntervalSince1970 - Double(start.tv_sec) - Double(start.tv_usec) / 1e6) * 1_000
  }()
  nonisolated static func now() -> Double { uptime() - born }
  nonisolated static func memory() -> String {
    var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let read = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
    return read == KERN_SUCCESS ? "\(info.phys_footprint / 1_000_000) MB, at most \(info.ledger_phys_footprint_peak / 1_000_000) MB" : "memory unread"
  }

  static var woke = 0.0, longest = 0.0, held = 0.0, last = 0.0, lifted = 0.0
  static var observers: [CFRunLoopObserver] = []
  nonisolated static let answered = Atomic<UInt64>(0), phase = Atomic<Int>(0), told = Atomic<Int>(0)

  final class Finger: UIGestureRecognizer, UIGestureRecognizerDelegate {
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {}
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
      YearProbe.lifted = (touches.first?.timestamp ?? 0) * 1_000 - YearProbe.born
      YearProbe.say("FINGER lifted \(Int(YearProbe.lifted)) handled \(Int(YearProbe.now()))")
      (YearProbe.longest, YearProbe.held) = (0, 0); YearProbe.phase.store(1, ordering: .relaxed)
      state = .failed
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { state = .failed }
    func gestureRecognizer(_ one: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
  }

  static func prepare(_ model: AppModel, restored: Bool) async {
    guard let days = value("days").flatMap(Int.init) else { return }
    say("STARTS at \(Int(now()))")
    if !restored { do { try fill(model, days) } catch { say("FAILED \(error)") } }
    model.openRoom(.journal)
    meter()
    Task {
      while window == nil { try? await Task.sleep(for: .milliseconds(20)) }
      let finger = Finger()
      finger.cancelsTouchesInView = false; finger.delaysTouchesBegan = false; finger.delaysTouchesEnded = false; finger.delegate = finger
      window?.addGestureRecognizer(finger)
    }
  }

  static func fill(_ model: AppModel, _ days: Int) throws {
    guard let runtime = model.runtime else { return }
    let parts = value("parts").flatMap(Int.init) ?? 3
    model.journal.markInkShown(); model.keepDismissed = true; model.preferences.set(true, forKey: "keepDismissed")
    let lines = ["I walked along the river in the morning and wrote down what I saw. ", "The baker had run out of rye, so I took the white loaf. ",
                 "John Doe called about the big task and we moved it to Friday. ", "It rained for an hour and then the light came back. ",
                 "I read two chapters before sleep. "]
    var length = 0
    for offset in 0..<days {
      let body = (0..<parts).map { part in (0..<3).map { lines[(offset * 3 + part * 2 + $0) % lines.count] }.joined() }.joined(separator: "\n\n")
      let saved = try runtime.journalRunner(daysAgo: offset).run(SavePage(day: model.journal.today.adding(days: -offset), document: PageDocument(body: body), typedOver: PageDocument()))
      guard saved.refusal == nil else { throw AppFailure(message: "page \(offset) refused") }
      length += body.count
    }
    say("FILLED \(days) pages, \(length) characters")
  }

  static func meter() {
    let wakes = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue, true, .min) { _, _ in MainActor.assumeIsolated { woke = now() } }
    let sleeps = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, .max) { _, _ in
      MainActor.assumeIsolated {
        let at = now(), turn = at - woke
        if turn > 100 { say("TURN from \(Int(woke)) to \(Int(at)) held \(Int(turn))"); longest = max(longest, turn); held += turn; last = at }
        woke = at
      }
    }
    woke = now(); observers = [wakes!, sleeps!]
    for observer in observers { CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes) }
    NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated { say("KEYBOARD after \(Int(now() - lifted)) from the finger") }
    }

    answered.store(UInt64(now()), ordering: .relaxed)
    Thread.detachNewThread {
      var spoken = 0.0, still = now()
      while true {
        usleep(100_000)
        DispatchQueue.main.async { answered.store(UInt64(now()), ordering: .relaxed) }
        let silence = now() - Double(answered.load(ordering: .relaxed))
        if silence > 500 { still = now() }
        if silence > 2_000, now() - spoken > 2_000 { spoken = now(); say("SILENT for \(Int(silence)) at \(Int(now())), \(memory())") }
        let phase = phase.load(ordering: .relaxed) + 1
        if now() - still > 3_000, told.load(ordering: .relaxed) < phase, phase == 1 || now() - still > 5_000 {
          told.store(phase, ordering: .relaxed)
          DispatchQueue.main.async { MainActor.assumeIsolated { quiet(phase) } }
        }
      }
    }
  }

  static func quiet(_ phase: Int) {
    say("QUIET \(phase == 1 ? "opening" : "tap") last hold ended \(Int(last)) longest \(Int(longest)) held \(Int(held)) now \(Int(now())), \(memory())")
    guard phase == 1, let window else { return }
    let drawn = layers(in: window.layer).filter { $0.contents != nil }, scale = window.screen.scale
    let pixels = drawn.reduce(0.0) { $0 + $1.bounds.width * $1.bounds.height * $1.contentsScale * $1.contentsScale }
    say("DRAWN \(drawn.count) layers with \(Int(pixels / 1_000_000)) million pixels, tallest \(Int(drawn.map(\.bounds.height).max() ?? 0)) points, on a screen of \(Int(window.bounds.width)) by \(Int(window.bounds.height)) at \(Int(scale))x")
    let pages = all(in: window) { $0.accessibilityIdentifier == "journal-editor" }
    let shown = pages.map { $0.convert($0.bounds, to: nil).intersection(window.bounds.insetBy(dx: 40, dy: 160)) }.filter { !$0.isNull && $0.height > 8 }
    guard let place = shown.max(by: { $0.maxY < $1.maxY }) else { return say("PLACE none of \(pages.count)") }
    say("PLACE \(Int(place.midX)) \(Int(place.midY)) of \(pages.count) editors, \(all(in: window) { $0 is UITextView }.count) text views, views \(all(in: window) { _ in true }.count)")
  }

  static func layers(in layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layers) }
  static func all(in view: UIView, _ met: (UIView) -> Bool) -> [UIView] { (met(view) ? [view] : []) + view.subviews.flatMap { all(in: $0, met) } }
  static var window: UIWindow? { UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first }
}
#endif
