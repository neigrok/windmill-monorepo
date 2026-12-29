#if DEBUG && targetEnvironment(simulator)
import DomainKit
import Foundation
import JournalDomain
import OSLog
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
  // Each looked up once, for the canvas asks them page by page.
  nonisolated static let before = value("before") != nil, late = value("late") != nil || wrong.contains("wrong=late"), newest = value("newest") != nil, oldkeys = value("oldkeys") != nil
  nonisolated static let wrong = ProcessInfo.processInfo.environment["WM_PROBE"] ?? value("wrong") ?? ""
  nonisolated static let filmed = value("film") != nil, draft = value("cure") == "draft"
  // A far place mounts all its pages at once, as before the pages that show came first.
  nonisolated static let allAtOnce = value("allatonce") != nil || wrong.contains("wrong=far")
  // The screen's own road to a place on the canvas.
  static var bring: ((LocalDay?, UnitPoint, Animation?) -> Void)?
  // Whether the room is as VoiceOver has it, and whether the commits that carry the canvas are counted, which walks its views at each.
  nonisolated static let aloud = value("aloud") != nil, still = value("still") != nil, commits = value("commits") != nil
  static var spent: [String: (count: Int, ms: Double)] = [:]
  static func time<T>(_ what: String, _ work: () -> T) -> T {
    guard filmed else { return work() }
    let from = CACurrentMediaTime(), done = work(), was = spent[what] ?? (0, 0)
    spent[what] = (was.count + 1, was.ms + (CACurrentMediaTime() - from) * 1_000)
    return done
  }
  // What happened to the canvas between two commits, in its order, while it is filmed: told where a commit left the screen bare.
  static var steps: [String] = []
  static var made = 0
  static func step(_ name: String) {
    guard filmed else { return }
    if name == "made" { made += 1 }
    steps.append(name + " " + String(Int(now()))); if steps.count > 60 { steps.removeFirst(20) }
  }
  nonisolated static let counts = value("counts") != nil || !wrong.isEmpty, traces = wrong.contains("trace=")
  nonisolated static func passes(_ number: Int, at width: CGFloat, for pages: Int, in canvas: ObjectIdentifier) {
    tells("PASS \(number) at \(width) for \(pages) pages, canvas \(String(UInt(bitPattern: canvas.hashValue) % 0xffff, radix: 16))")
  }
  nonisolated static func lands(_ number: Int, at width: CGFloat, taken: Bool) { tells("LANDS \(number) at \(width), \(taken ? "taken" : "thrown away")") }
  nonisolated static func tells(_ line: String) { guard counts else { return }; print(line); say(line) }
  // Why pages are measured again: how many the journal let go of, and what of the others has changed.
  nonisolated static func keeps(_ held: Int, _ left: Int, of pages: Int) { if left != held { tells("KEEPS \(left) of \(held) held, the journal has \(pages)") } }
  nonisolated static func changes(_ all: [(old: PageRoom, new: PageRoom)]) {
    guard counts, !all.isEmpty else { return }
    func count(_ differ: ((old: PageRoom, new: PageRoom)) -> Bool) -> Int { all.filter(differ).count }
    tells("CHANGES \(all.count): text \(count { $0.old.words.text != $0.new.words.text }), font \(count { $0.old.words.font != $0.new.words.font }), date font \(count { $0.old.row.font != $0.new.row.font }), echoes \(count { $0.old.row.echoes != $0.new.row.echoes }), capsule \(count { $0.old.row.echoCapsule != $0.new.row.echoCapsule }); \(all[0].old.words.font) to \(all[0].new.words.font)")
  }
  // What stands on today's page as the room opens, and what earlier the journal had already said.
  static func todays() { if let journal = app?.journal { say("PLACE of today's page: placeholder \(journal.showPlaceholder), keep \(journal.keepDue), written \(journal.document.isWritten) \(journal.document.body.prefix(24)), error \(journal.error == nil ? "none" : "one")") } }
  // 1.0's room in a hosted window, for the test that turns this on.
  static var hostsBefore = false
  nonisolated static let costs = value("costs") != nil
  nonisolated static let costing = Mutex<[String: (count: Int, ms: Double)]>([:])
  nonisolated static func begins() -> Double { costs ? CACurrentMediaTime() : 0 }
  nonisolated static func ends(_ what: String, _ from: Double) {
    guard costs else { return }
    let took = (CACurrentMediaTime() - from) * 1_000
    costing.withLock { let was = $0[what] ?? (0, 0); $0[what] = (was.count + 1, was.ms + took) }
  }
  nonisolated static func spends() {
    guard costs else { return }
    let all = costing.withLock { let all = $0; $0 = [:]; return all }
    say("COSTS " + all.sorted { $0.value.ms > $1.value.ms }.map { String(format: "%@ %d in %.1f", $0.key, $0.value.count, $0.value.ms) }.joined(separator: "; "))
  }
  // Asked once a page, so read once a launch.
  nonisolated static let every = wrong.contains("wrong=every"), byDay = wrong.contains("wrong=days")
  // A cure to compare.
  static var readsFromTheScreensEdge = false
  // Write's way to the keyboard: tapped (writable, held), arrived (the last asked, writable, held), focused (from, to), responds (took, in a
  // window, the key one, where the editor stands), ended (focused).
  static var jumpedFrom = CGFloat(0), tapped = 0.0, callers = ""
  static func write(_ step: String, _ says: Any...) { if step == "tapped" { tapped = now(); follows() }; say("WRITE " + step + says.map { " " + String(describing: $0) }.joined()) }
  nonisolated static let moves = value("moves") != nil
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
  static let film = CanvasFilm()
  nonisolated static func now() -> Double { uptime() - born }
  nonisolated static func memory() -> String {
    var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let read = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
    return read == KERN_SUCCESS ? "\(info.phys_footprint / 1_000_000) MB, at most \(info.ledger_phys_footprint_peak / 1_000_000) MB" : "memory unread"
  }

  // The page on the screen: when it came, and what the main thread did for it.
  static var shown = 0.0, opened = false, busy = 0.0, most = 0.0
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
    say("STARTS at \(Int(now()))"); app = model
    if value("echo") != nil, let server = model.runtime?.auth.fake { do { try await model.signIn(server.identity(email: "echo-probe@example.com")) } catch { say("FAILED \(error)") } }
    if !restored { do { try fill(model, days) } catch { say("FAILED \(error)") } }
    model.openRoom(.journal)
    // Tonight's echo leads to the year's first page.
    if value("echo") != nil {
      let way = (value("echo") ?? "").split(separator: "-").compactMap { Int($0) }, today = model.journal.today, back = way.count == 2 ? way[1] : days - 1, first = today.adding(days: -back)
      if way.count == 2 { aim = (first.text, "The passage of page \(back).") }
      let match = JournalEchoMatch(day: first.text, text: aim?.text ?? "Earlier page \(back).", isSelf: true, source: "typed", useful: false, occurrenceHint: 0)
      let both = [15, 16, 45].map { JournalEchoMatch(day: today.adding(days: -$0).text, text: "The passage of page \($0).", isSelf: true, source: "typed", useful: false, occurrenceHint: 0) }
      let response = value("passages") != nil ? JournalEchoResponse(pages: [JournalEchoPage(day: today.text, matches: [JournalEchoMatch(day: today.adding(days: -1).text, text: "The passage of page 1.", isSelf: true, source: "typed", useful: false, occurrenceHint: 0)]), JournalEchoPage(day: today.adding(days: -14).text, matches: both)], pagesWritten: days, floorWaived: false, firstEchoEver: false) : JournalEchoResponse(pages: [JournalEchoPage(day: today.text, matches: [match])] + (value("echo") == "yes" ? [] : [JournalEchoPage(day: today.adding(days: -(way.first ?? 1)).text, matches: [match])]), pagesWritten: days, floorWaived: false, firstEchoEver: false)
      model.journal.echoes = JournalEchoes(service: JournalEchoFixtureService(response: response), preferences: model.preferences, telemetry: model.telemetry)
      model.refresh()
      say("ECHO \(today.text) \(first.text)")
      say("EARLIER \(today.adding(days: -(way.first ?? 1)).text) \(first.text)")
    }
    meter()
    if value("film") != nil { film.begin(model) }
    Task {
      while window == nil { try? await Task.sleep(for: .milliseconds(20)) }
      let finger = Finger()
      finger.cancelsTouchesInView = false; finger.delaysTouchesBegan = false; finger.delaysTouchesEnded = false; finger.delegate = finger
      window?.addGestureRecognizer(finger)
    }
  }

  static func fill(_ model: AppModel, _ days: Int) throws {
    guard let runtime = model.runtime else { return }
    let parts = value("parts").flatMap(Int.init) ?? 3, uneven = value("parts") == "uneven" ? [3, 40, 1, 12, 0, 25, 6, 18, 2, 30, 9] : []
    model.journal.markInkShown(); if value("keep") == nil { model.keepDismissed = true; model.preferences.set(true, forKey: "keepDismissed") }
    let lines = ["I walked along the river in the morning and wrote down what I saw. ", "The baker had run out of rye, so I took the white loaf. ",
                 "John Doe called about the big task and we moved it to Friday. ", "It rained for an hour and then the light came back. ",
                 "I read two chapters before sleep. "]
    var length = 0
    for offset in (value("blank") == nil && value("today") != "empty" ? 0 : 1)..<days {
      let body = offset == 0 && value("today") == "fourteen" ? (1...14).map { "Line \($0)." }.joined(separator: "\n") : !uneven.isEmpty ? "Earlier page \(offset)." + String(repeating: " Then it rained for an hour.", count: uneven[offset % uneven.count] / 2) + (value("echo")?.hasPrefix("to-") == true ? " The passage of page \(offset)." : "") + String(repeating: " Then it rained for an hour.", count: uneven[offset % uneven.count] - uneven[offset % uneven.count] / 2) : (0..<parts).map { part in (0..<3).map { lines[(offset * 3 + part * 2 + $0) % lines.count] }.joined() }.joined(separator: "\n\n")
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
        busy += turn; most = max(most, turn)
        if shown == 0, let window, all(in: window, { $0.accessibilityIdentifier == "journal-editor" && $0.bounds.height > 0 }).first != nil {
          shown = at
          if !opened { opened = true; say("OPENED at \(Int(at)), the main thread busy \(Int(busy)) of it") }
        }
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
    if phase == 1, value("words") != nil { keyboards() }
    if phase == 1, value("watch") != nil, let window { watch.cancelsTouchesInView = false; watch.delaysTouchesEnded = false; window.addGestureRecognizer(watch) }
    if phase == 1, let asked = value("passages") { Passages.run(asked) }
    if phase == 1 { say("BUSY \(Int(busy)) by now"); todays(); say("ASKED at the opening: \(Asked.take())"); switches(); if value("film") == "short" { film.shortWays() }; if value("film") == "rolls" { film.cutsOverWhatRolls() }; if value("film") == "stops" { film.stopsWhatRolls() } }
    guard phase == 1, let window else { return }
    let drawn = layers(in: window.layer).filter { $0.contents != nil }, scale = window.screen.scale
    let pixels = drawn.reduce(0.0) { $0 + $1.bounds.width * $1.bounds.height * $1.contentsScale * $1.contentsScale }
    say("DRAWN \(drawn.count) layers with \(Int(pixels / 1_000_000)) million pixels, tallest \(Int(drawn.map(\.bounds.height).max() ?? 0)) points, on a screen of \(Int(window.bounds.width)) by \(Int(window.bounds.height)) at \(Int(scale))x")
    let pages = all(in: window) { $0.accessibilityIdentifier == "journal-editor" }
    let shown = pages.map { $0.convert($0.bounds, to: nil).intersection(window.bounds.insetBy(dx: 40, dy: 160)) }.filter { !$0.isNull && $0.height > 8 }
    guard let place = shown.max(by: { $0.maxY < $1.maxY }) else { return say("PLACE none of \(pages.count)") }
    say("PLACE \(Int(place.midX)) \(Int(place.midY)) of \(pages.count) editors, \(all(in: window) { $0 is UITextView }.count) text views, views \(all(in: window) { _ in true }.count)")
  }

  // From Gym to Journal, again and again: from the switch to the page's first picture, and the main thread's work in the second after it.
  static func switches() {
    guard let count = value("switches").flatMap(Int.init), let model = film.model ?? app else { return }
    Task {
      for number in 1...count {
        model.switchRoom(.gym)
        try? await Task.sleep(for: .milliseconds(1_500))
        let from = now()
        (shown, busy, most, woke) = (0, 0, 0, from)
        spends()
        model.switchRoom(.journal)
        try? await Task.sleep(for: .milliseconds(1_500))
        say("ASKED at switch \(number): \(Asked.take())")
        say(String(format: "SWITCH %d shown after %.1f busy %.1f most %.1f", number, shown - from, busy, most))
        spends()
      }
      if value("signs") != nil, let server = model.runtime?.auth.fake {
        say("PASSES an echo's sheet opens")
        model.journal.echoes.open(model.journal.today.text); try? await Task.sleep(for: .seconds(3))
        say("PASSES and closes, sheet \(model.journal.echoes.sheetDay ?? "none")")
        model.journal.echoes.close(); try? await Task.sleep(for: .seconds(2))
        say("PASSES signs out")
        await model.beginSignOut(); await model.finishSignOut(.keep); try? await Task.sleep(for: .seconds(3))
        say("PASSES signs in, was signed in: \(model.account != nil)")
        do { try await model.signIn(server.identity(email: "echo-probe@example.com")) } catch { say("FAILED \(error)") }
        try? await Task.sleep(for: .seconds(1)); model.openRoom(.journal); try? await Task.sleep(for: .seconds(6))
        say("PASSES end with \(model.journal.earlierPages.count) earlier pages, signed in: \(model.account != nil)")
      }
      say("SWITCHES END")
    }
  }
  static weak var app: AppModel?

  static func layers(in layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layers) }
  // A thread of its own asks the main thread ten times a second. Once that hasn't answered for a second it leaves the app's process id
  // for the walk's script, which samples the process, and tells how long the main thread stood still.
  nonisolated static func watches() {
    Thread.detachNewThread {
      while true {
        let asked = now(), answered = DispatchSemaphore(value: 0)
        DispatchQueue.main.async { answered.signal() }
        if answered.wait(timeout: .now() + 1) == .timedOut {
          try? String(getpid()).write(toFile: "/tmp/windmill-stalls", atomically: true, encoding: .utf8)
          answered.wait()
          say("STALLED \(Int(now() - asked)) ms from \(Int(asked - tappedAt.value))")
        }
        Thread.sleep(forTimeInterval: 0.1)
      }
    }
  }
  nonisolated final class TappedAt: @unchecked Sendable { var value = 0.0 }
  nonisolated static let tappedAt = TappedAt(), overslept = TappedAt()
  nonisolated static func sleeps() {
    Thread.detachNewThread {
      while true {
        let from = now()
        Thread.sleep(forTimeInterval: 0.05)
        overslept.value = max(overslept.value, now() - from - 50)
      }
    }
  }
  static func computed() -> (main: Double, all: Double, ours: Double) {
    (Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6, Double(clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)) / 1e6, spent.values.reduce(0) { $0 + $1.ms })
  }
  static var tellsWhoScrolls: @MainActor () -> Void = {
    typealias Rect = @convention(c) (UIScrollView, Selector, CGRect, Bool) -> Void
    typealias Offset = @convention(c) (UIScrollView, Selector, CGPoint, Bool) -> Void
    @MainActor func says(_ what: String, _ to: CGFloat, _ animated: Bool, _ scroll: UIScrollView) {
      guard tapped > 0, animated, !(scroll is UITextView) else { return }
      let by = Thread.callStackSymbols.dropFirst(3).map { $0.split(separator: " ", omittingEmptySubsequences: true).dropFirst(1).filter { !$0.hasPrefix("0x") }.prefix(9).joined(separator: " ") }.prefix(30).joined(separator: " < ")
      say("SCROLLS at \(Int(now() - tapped)) \(what) \(Int(to)), animated, from \(Int(scroll.contentOffset.y))\(how(scroll)) by \(by)")
    }
    let rect = #selector(UIScrollView.scrollRectToVisible(_:animated:)), offset = #selector(UIScrollView.setContentOffset(_:animated:))
    guard let first = class_getInstanceMethod(UIScrollView.self, rect), let second = class_getInstanceMethod(UIScrollView.self, offset) else { return }
    let one = unsafeBitCast(method_getImplementation(first), to: Rect.self), two = unsafeBitCast(method_getImplementation(second), to: Offset.self)
    let shows: @convention(block) @MainActor (UIScrollView, CGRect, Bool) -> Void = { says("to show", $1.maxY, $2, $0); one($0, rect, $1, $2) }
    let goes: @convention(block) @MainActor (UIScrollView, CGPoint, Bool) -> Void = { says("to", $1.y, $2, $0); two($0, offset, $1, $2) }
    method_setImplementation(first, imp_implementationWithBlock(shows)); method_setImplementation(second, imp_implementationWithBlock(goes))
  }
  // What covers the canvas's foot, where the keyboard's upper edge is and where the canvas stands, each time one of them is another, for
  // fifteen seconds from the moment an echo's sheet opens.
  static var covered = { "" }
  static func asksForEcho() { guard value("passages") == nil else { return }; say("COVERED the echo is asked for at \(Int(now())): \(covered())"); follows(aim) }
  static var aim: (day: String, text: String)?
  static var askedAt = 0.0
  static weak var aimed: UIScrollView?
  static func wayIsOver() { Passages.over(); tellsCover("the way is over") }
  static func tellsCover(_ what: String) {
    if let aimed { say("PLACE \(what): \(Int(now() - askedAt)) ms, \(Int(aimed.adjustedContentInset.bottom)) at the foot, the canvas at \(Int(aimed.contentOffset.y))") }
  }
  // Every frame for seven seconds from the moment an echo is asked for: what is covered, where the canvas stands, where on the screen the
  // passage's first line is and where the sheet's upper edge.
  static func follows(_ aim: (day: String, text: String)?) {
    guard let aim, let window, let scroll = all(in: window, { $0 is UIScrollView && !($0 is UITextView) }).compactMap({ $0 as? UIScrollView }).max(by: { $0.contentSize.height < $1.contentSize.height }) else { return }
    struct Seen { let at: Int; let top, foot, stands, sheet: CGFloat; let line: CGRect? }
    func line() -> CGRect? {
      guard let page = all(in: window, { $0 is UITextView && $0.accessibilityIdentifier == "journal-body-\(aim.day)" }).first as? UITextView else { return nil }
      let words = (page.text as NSString).range(of: aim.text)
      guard words.location != NSNotFound, let start = page.position(from: page.beginningOfDocument, offset: words.location), let end = page.position(from: start, offset: 1),
            let one = page.textRange(from: start, to: end) else { return nil }
      return page.convert(page.firstRect(for: one), to: window)
    }
    func look(_ at: Double) -> Seen {
      var above = window.rootViewController
      while let next = above?.presentedViewController { above = next }
      let sheet = above === window.rootViewController ? window.bounds.height : above?.view.map { $0.convert($0.bounds, to: window).minY } ?? -1
      return Seen(at: Int(at), top: scroll.adjustedContentInset.top, foot: scroll.adjustedContentInset.bottom, stands: scroll.contentOffset.y, sheet: sheet, line: line())
    }
    func told(_ seen: Seen) -> String {
      "\(seen.at) ms, \(Int(seen.foot)) at the foot, the sheet from \(Int(seen.sheet)), the canvas at \(Int(seen.stands)), the line \(seen.line.map { "from \(Int($0.minY)) to \(Int($0.maxY))" } ?? "not mounted")"
    }
    let from = now()
    askedAt = from; aimed = scroll
    var seen = [look(0)]
    Task {
      await Ticks.run { let at = now() - from; seen.append(look(at)); return at < 7_000 }
      let moves = seen.indices.dropFirst().filter { abs(seen[$0].stands - seen[$0 - 1].stands) >= 1 }
      say("PLACE asked: " + told(seen[0]))
      if let first = moves.first, let last = moves.last {
        say("PLACE sets out, the frame before: " + told(seen[first - 1])); say("PLACE sets out: " + told(seen[first])); say("PLACE arrives: " + told(seen[last]))
        say("PLACE \(moves.count) frames moved, the longest step \(Int(moves.map { abs(seen[$0].stands - seen[$0 - 1].stands) }.max() ?? 0))")
      }
      for at in seen.indices.dropFirst() where seen[at].foot != seen[at - 1].foot || seen[at].top != seen[at - 1].top { say("PLACE another cover: " + told(seen[at])) }
      let rest = seen[seen.count - 1], free = (rest.top, min(rest.sheet, window.bounds.height - rest.foot))
      say("PLACE at rest: " + told(rest))
      guard let line = rest.line else { return say("PLACE ends, NO LINE") }
      say(String(format: "PLACE ends, free from %.1f to %.1f, its middle %.1f, the line's middle %.1f, off by %.1f, a line's height %.1f, %@", free.0, free.1, (free.0 + free.1) / 2, line.midY, line.midY - (free.0 + free.1) / 2, line.height, line.minY >= free.0 && line.maxY <= free.1 ? "whole" : "NOT WHOLE"))
    }
  }
  static func covers() {
    guard value("passages") == nil else { return }
    guard let window, let scroll = all(in: window, { $0 is UIScrollView && !($0 is UITextView) }).compactMap({ $0 as? UIScrollView }).max(by: { $0.contentSize.height < $1.contentSize.height }) else { return }
    let from = now(), guide = window.keyboardLayoutGuide
    var told = (foot: CGFloat(-1), keys: CGFloat(-1), stands: CGFloat(-9_999))
    covered = { "\(Int(scroll.adjustedContentInset.bottom)) points at the foot, the keyboard's edge at \(Int(guide.layoutFrame.minY)), the canvas at \(Int(scroll.contentOffset.y))" }
    say("COVERED the sheet opens at \(Int(from)): \(covered())")
    Task {
      await Ticks.run {
        let foot = scroll.adjustedContentInset.bottom, keys = guide.layoutFrame.minY, stands = scroll.contentOffset.y
        if foot != told.foot || keys != told.keys || abs(stands - told.stands) > 200 {
          told = (foot, keys, stands)
          say("COVERED \(Int(now())): \(Int(foot)) points at the foot, the keyboard's edge at \(Int(keys)), the canvas at \(Int(stands))")
        }
        return now() - from < 15_000
      }
    }
  }
  static func follows() {
    if value("who") != nil { tellsWhoScrolls(); tellsWhoScrolls = {} }
    tappedAt.value = now()
    if value("stalls") != nil { watches(); sleeps() }
    Task {
      guard let window, let scroll = all(in: window, { $0 is UIScrollView && !($0 is UITextView) }).compactMap({ $0 as? UIScrollView }).max(by: { $0.contentSize.height < $1.contentSize.height }) else { return say("WRITE stood no canvas") }
      var page: UIView?, tracked = false, held = CGFloat(-1), lifted: CGFloat?, liftedAt = 0.0, last = CGFloat(-1), frame = 0, longest = (ms: 0.0, at: 0.0)
      let from = tappedAt.value
      var before = now(), had = computed(), gap = "", sent: [(at: Int, y: CGFloat)] = [], over = false
      var path: [(at: Int, y: CGFloat, how: String)] = [], keyboard = "", next = -1.0
      var drawn = drawnPages(window), went = CGFloat(0), ends: [(at: Int, y: CGFloat, shows: Bool)] = [(0, 0, true)], leaps = 0, bare = (under: 0, after: 0), frames = (under: 0, after: 0), underIt: CGFloat?
      let foot = window.bounds.height - 300
      let hears = [(UIResponder.keyboardWillShowNotification, "up"), (UIResponder.keyboardDidShowNotification, "open"), (UIResponder.keyboardWillHideNotification, "down")].map { name, word in
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in MainActor.assumeIsolated { keyboard += " \(word) \(Int(now() - from))\(scroll.isTracking ? " under the finger" : "")" } }
      }
      say("HOLD as Write is tapped: " + hold(scroll))
      await Ticks.run {
        let at = now(), has = computed()
        if at - from < 6_000 { afterThisCommit { path.append((Int(now() - from), scroll.contentOffset.y, how(scroll) + (scroll.isScrollAnimating ? "A" : ""))) } }
        if at - from < 6_000 {
          let now = drawnPages(window), shows = now.values.contains { $0.maxY > 100 && $0.minY < foot }
          if let page = now.keys.first(where: { drawn[$0] != nil }) { went += drawn[page]!.minY - now[page]!.minY } else if let earlier = drawn.keys.max(), let later = now.keys.max() { went += later > earlier ? 1_000 : -1_000; leaps += 1 }
          if watch.down > 0 { frames.under += 1; bare.under += shows ? 0 : 1; underIt = now["today"]?.minY } else { frames.after += 1; bare.after += shows ? 0 : 1 }
          if !now.isEmpty { drawn = now }
          let last = ends[ends.count - 1], before = ends.count > 1 ? ends[ends.count - 2].y : last.y
          if last.y == before { if abs(went - last.y) >= 400 { ends.append((Int(at - from), went, shows)) } }
          else if (went - last.y) * (last.y - before) > 0 { ends[ends.count - 1] = (Int(at - from), went, shows) }
          else if abs(went - last.y) >= 400 { ends.append((Int(at - from), went, shows)) }
        }
        if at - from > next, next < 3_000 { next += 250; say("HOLD \(Int(at - from)) ms on: " + hold(scroll)) }
        if at - before > longest.ms {
          longest = (at - before, before - from)
          gap = "GAP \(Int(at - before)) ms at \(Int(before - from)): the main thread computed \(Int(has.main - had.main)) ms, of these our canvas \(Int(has.ours - had.ours)), the whole app \(Int(has.all - had.all)), a sleeping thread woke \(Int(overslept.value)) ms late"
        }
        (had, overslept.value) = (has, 0)
        if lifted == nil, at - from < 6_000 {
          afterThisCommit {
            if scroll.isTracking { sent.append((Int(now() - from), scroll.contentOffset.y)) }
          }
        } else if !over {
          over = true
          let steps = zip(sent, sent.dropFirst()).map { $1.y - $0.y }, wide = steps.filter { abs($0) > 400 }
          let returns = zip(wide, wide.dropFirst()).filter { $0 * $1 < 0 }.count
          say("SENT under the finger \(sent.count) commits, \(wide.count) of them more than 400 points on, \(returns) back again: " + zip(sent.dropFirst(), steps).filter { abs($1) > 400 }.map { "\($0.0.at):\(Int($0.0.y))" }.joined(separator: " "))
        }
        (before, frame) = (at, frame + 1)
        if page?.window == nil, frame % 10 == 1 { page = all(in: window, { $0.accessibilityIdentifier == "journal-editor" }).first }
        last = page?.window == nil ? -1 : page!.convert(page!.bounds, to: nil).minY
        if scroll.isTracking { (tracked, held) = (true, last) } else if tracked, lifted == nil { (lifted, liftedAt) = (last, at - from); lift = Array(lift.suffix(4)) + ["LIFTED"] }
        if !lift.contains("LIFTED") || lift.count < 60 {
          lift.append("\(Int(at - from)):\(Int(scroll.contentOffset.y))" + how(scroll))
          if !lift.contains("LIFTED") { lift = Array(lift.suffix(12)) }
        }
        return at - from < min(20_000, max(7_000, liftedAt + 4_000)) || scroll.isTracking && at - from < 20_000
      }
      for one in hears { NotificationCenter.default.removeObserver(one) }
      let wide = zip(path, path.dropFirst()).map { $1.y - $0.y }.filter { abs($0) > 400 }
      var told: (y: CGFloat, how: String)?, way: [String] = []
      for one in path where told == nil || told!.how != one.how || abs(told!.y - one.y) > 300 { told = (one.y, one.how); way.append("\(one.at):\(Int(one.y))\(one.how)") }
      let lifts = Int(watch.liftedAt - from), all = zip(ends.dropFirst(), ends.dropFirst(2)).map { $0.0 }, turns = all.filter { $0.shows }.map { $0.at }
      say("SEEN \(turns.filter { $0 < lifts }.count) turns before the lift at \(lifts), \(turns.filter { $0 >= lifts }.count) after it, \(all.count - turns.count) on an empty screen, today's page drawn at \(underIt.map { String(Int($0)) } ?? "none") before it and \(drawn["today"].map { String(Int($0.minY)) } ?? "none") at last, no page in \(bare.under) of \(frames.under) frames and \(bare.after) of \(frames.after), \(leaps) leaps: " + ends.map { "\($0.at):\(Int($0.y))\($0.shows ? "" : "e")" }.joined(separator: " "))
      say("PATH \(path.count) commits, \(zip(wide, wide.dropFirst()).filter { $0 * $1 < 0 }.count) back again, keyboard\(keyboard.isEmpty ? " none" : keyboard): " + way.prefix(90).joined(separator: " "))
      say(gap)
      say("LIFT longest gap \(Int(longest.ms)) ms at \(Int(longest.at)), at last \(Int(scroll.contentOffset.y)) of \(Int(scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)): " + lift.joined(separator: " "))
      if let editor = page as? UITextView {
        let line = editor.convert(editor.caretRect(for: editor.selectedTextRange?.end ?? editor.endOfDocument), to: window), covered = scroll.adjustedContentInset
        say(String(format: "CARET %.1f %.1f %.1f %.1f %.1f %@", line.minY, line.maxY, covered.top, window.bounds.height - covered.bottom,
                   scroll.contentSize.height + covered.bottom - scroll.bounds.height - scroll.contentOffset.y, editor.isFirstResponder ? "writes" : "doesn't write"))
      }
      say("WRITE stood \(Int(held)) \(lifted.map { Int($0) } ?? -1) \(Int(last)) lifted after \(Int(liftedAt))")
    }
  }
  static var fingers = (false, false, false)
  static func finger(_ tracks: Bool, _ drags: Bool, _ phase: Bool) {
    guard fingers != (tracks, drags, phase) else { return }
    fingers = (tracks, drags, phase)
    say("FINGERS at \(Int(now())): the scroll view tracks \(tracks), drags \(drags), SwiftUI's phase \(phase)")
  }
  static var lift: [String] = []
  static func how(_ scroll: UIScrollView) -> String { (scroll.isTracking ? "T" : "") + (scroll.isDragging ? "D" : "") + (scroll.isDecelerating ? "R" : "") + "p" + String(scroll.panGestureRecognizer.state.rawValue) }
  static func lit(_ view: UITextView, _ range: NSRange) {
    guard value("passages") == nil else { return }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
      guard let window = view.window, NSMaxRange(range) <= view.textStorage.length,
            view.textStorage.attribute(.backgroundColor, at: range.location, effectiveRange: nil) != nil,
            let start = view.position(from: view.beginningOfDocument, offset: range.location), let end = view.position(from: start, offset: range.length),
            let words = view.textRange(from: start, to: end) else { return say("LIT nothing") }
      let line = view.convert(view.firstRect(for: words), to: window)
      say("LIT \(range.length) characters at \(Int(line.midY)) of \(Int(window.bounds.height))")
    }
  }

  static func drawnPages(_ window: UIWindow) -> [String: CGRect] {
    guard let screen = window.layer.presentation() else { return [:] }
    var drawn: [String: CGRect] = [:]
    for page in all(in: window, { $0 is UITextView && $0.accessibilityIdentifier?.hasPrefix("journal-") == true }) {
      guard let name = page.accessibilityIdentifier, let seen = page.layer.presentation() else { continue }
      drawn[name == "journal-editor" ? "today" : name] = seen.convert(seen.bounds, to: screen)
    }
    return drawn
  }
  static func lets(_ scroll: UIScrollView, _ before: Bool) { say((before ? "LETS before: " : "LETS on again: ") + hold(scroll)) }
  static let watch = Fingers()
  static func keyboards() {
    for (name, word) in [(UIResponder.keyboardWillShowNotification, "comes up"), (UIResponder.keyboardDidShowNotification, "is open"), (UIResponder.keyboardWillHideNotification, "goes"), (UIResponder.keyboardDidHideNotification, "is gone")] {
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in MainActor.assumeIsolated { say("WORDS the keyboard \(word), \(watch.down) fingers down, \(Int(now() - watch.liftedAt)) ms after the last lift") } }
    }
  }
  final class Fingers: UIGestureRecognizer {
    var down = 0, liftedAt = 0.0
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { down += touches.count; tells("comes", touches) }
    func tells(_ what: String, _ touches: Set<UITouch>) {
      guard YearProbe.value("words") != nil, let window = YearProbe.window, let scroll = YearProbe.all(in: window, { $0.accessibilityIdentifier == "journal-editor" }).first.flatMap({ page in sequence(first: page as UIView, next: \.superview).first { $0 !== page && $0 is UIScrollView } }) as? UIScrollView else { return }
      let fingers = down
      YearProbe.say("WORDS a finger \(what), \(fingers) down: " + YearProbe.hold(scroll) + ", touch " + touches.map { "\(UInt(bitPattern: ObjectIdentifier($0).hashValue) % 100_000) at \(Int($0.location(in: nil).x)) \(Int($0.location(in: nil).y)) at \(Int($0.timestamp * 1_000) % 1_000_000) ms, tap \($0.tapCount), kind \($0.type.rawValue)" }.joined(separator: " and "))
      for later in [50, 150, 300, 500, 700, 1_000] { DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(later)) { YearProbe.say("WORDS \(later) ms after a finger \(what): " + YearProbe.hold(scroll)) } }
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { lifts(touches) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { lifts(touches) }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }
    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    func lifts(_ touches: Set<UITouch>) { down = max(0, down - touches.count); tells("lifts", touches); if down == 0 { liftedAt = YearProbe.now() } }
  }
  static func hold(_ scroll: UIScrollView) -> String {
    var above: [UIView] = [], view = scroll.superview, said = "", count: [String: Int] = [:]
    while let next = view { above.append(next); view = next.superview }
    let views: [UIView] = all(in: scroll) { _ in true } + above
    for one in views {
      for asks in one.gestureRecognizers ?? [] where asks.state == .began || asks.state == .changed || asks.state == .possible && asks.numberOfTouches > 0 { count["\(type(of: asks)) \(asks.state.rawValue)", default: 0] += 1 }
      if let words = one as? UITextView, words.selectedRange.length > 0 { said += ", words chosen in \(words.accessibilityIdentifier ?? "?") \(words.selectedRange.location)+\(words.selectedRange.length)" }
    }
    let held: [String] = count.map { "\($0.value) \($0.key)" }.sorted()
    return how(scroll) + " at \(Int(scroll.contentOffset.y)), " + held.joined(separator: ", ") + said
  }
  static func lets(_ scroll: UIScrollView) {
    say("LETS before: " + hold(scroll))
    scroll.panGestureRecognizer.isEnabled = false
    say("LETS off: " + hold(scroll))
    scroll.panGestureRecognizer.isEnabled = true
    say("LETS on again: " + hold(scroll))
    DispatchQueue.main.async { say("LETS a turn later: " + hold(scroll)) }
  }
  static func goes(_ scroll: UIScrollView) {
    lift.append("GOES" + how(scroll))
    guard wrong.contains("meets=end") else { return }
    scroll.contentOffset.y = scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
    lift.append("PUT:\(Int(scroll.contentOffset.y))" + how(scroll))
  }
  static func cuts(_ scroll: UIScrollView, _ glides: Bool) { Passages.note(glides ? "the glide's last step" : "a cut"); tellsCover(glides ? "the glide's last step" : "the cut is made"); lift.append((glides ? "CUT-glide" : "CUT") + how(scroll)) }
  static func all(in view: UIView, _ met: (UIView) -> Bool) -> [UIView] { (met(view) ? [view] : []) + view.subviews.flatMap { all(in: $0, met) } }
  static var window: UIWindow? { UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first }
}

// Every frame of the canvas while it moves: where it stands, where the page being read stands on the screen, and the widest stretch of the
// screen that stands without words. As `-year-film` asks, an older page comes in while a finger holds the canvas or it glides.
// Runs once the transaction under way is committed: the very state the screen is given. Private, so only in the probe.
@MainActor func afterThisCommit(_ look: @escaping () -> Void) {
  let add = NSSelectorFromString("addCommitHandler:forPhase:")
  guard let method = class_getClassMethod(CATransaction.self, add) else { return YearProbe.say("NO commit handler on this system") }
  typealias Add = @convention(c) (AnyClass, Selector, @escaping @convention(block) () -> Void, Int32) -> Void
  unsafeBitCast(method_getImplementation(method), to: Add.self)(CATransaction.self, add, { look() }, 2)
}

@MainActor final class Ticks: NSObject {
  let step: () -> Bool; var left: CheckedContinuation<Void, Never>?
  lazy var link = CADisplayLink(target: self, selector: #selector(tick))
  init(_ step: @escaping () -> Bool) { self.step = step }
  @objc func tick() { if !step() { link.invalidate(); left?.resume(); left = nil } }
  static func run(_ step: @escaping () -> Bool) async { let ticks = Ticks(step); await withCheckedContinuation { ticks.left = $0; ticks.link.add(to: .main, forMode: .common) } }
}

@MainActor final class CanvasFilm: NSObject {
  // Set where an older page comes in by itself, for the next frame to tell.
  var came = false, stood = 0.0, checked = 0.0, behind = 0
  struct Frame { var at = 0.0, offset = 0.0, page = "", y = 0.0, gap = 0.0, held = false, glides = false, came = false, made = 0, moved: Double? = 0, today = false, spent: [String: (count: Int, ms: Double)] = [:] }

  var model: AppModel?, frames: [Frame] = [], still = 0, walk = 0, since = 0.0, due: [Double] = []
  var asked: String { YearProbe.value("film") ?? "" }
  lazy var link = CADisplayLink(target: self, selector: #selector(take))
  weak var scroll: UIScrollView?
  var moves: NSKeyValueObservation?
  // The commits that carried the canvas somewhere else, and those among them that left the screen bare.
  var carries = false, carried = 0, sentBare = 0
  // Where the scroll's modifier last said the canvas stands, how far that is from the scroll view's own word at rest, and the commits in
  // which the two differed: a call SwiftUI dropped. Its log tells of the first alone.
  var told: Double?, apart: Double?, untold = 0, untoldBare = 0
  // What the modifier last called the visible part, beside the scroll view's bounds while the canvas rests: said once for each difference.
  var toldShows = CGRect.zero, saidBounds = ""
  func compares(_ scroll: UIScrollView) {
    func said(_ rect: CGRect) -> String { [rect.minX, rect.minY, rect.width, rect.height].map { String(Int(($0 * 10).rounded()) / 10) }.joined(separator: " ") }
    let inset = scroll.adjustedContentInset
    let line = "BOUNDS told \(said(toldShows)), the scroll view \(said(scroll.bounds)), covered above \(Int(inset.top)) and below \(Int(inset.bottom)), of \(Int(scroll.contentSize.height))"
    guard line != saidBounds else { return }
    saidBounds = line; YearProbe.say(line)
  }

  // A cut to a page far away, asked for once the canvas has rolled by itself for eight frames, or once a finger has held it for thirty.
  func cutsOverWhatRolls() {
    let held = ["held", "thrown"].contains(YearProbe.value("rolls"))
    Task {
      for turn in 0..<6 {
        YearProbe.bring?(nil, .bottom, nil); try? await Task.sleep(for: .seconds(2))
        guard let scroll, let window = YearProbe.window, let page = model?.journal.earlierPages.dropFirst(20).first?.day else { return YearProbe.say("ROLLS END, no page") }
        YearProbe.say("ROLLS ready \(turn)")

        var was = scroll.contentOffset.y, met = 0, frames = 0
        await Ticks.run {
          let at = scroll.contentOffset.y
          met = (held ? scroll.isTracking : at != was && !scroll.isTracking) ? met + 1 : 0
          was = at; frames += 1
          return met < (held ? 30 : 8) && frames < 1_800
        }
        let how = [scroll.isTracking ? "a finger holds it" : "", scroll.isDecelerating ? "decelerating" : "", met == 0 ? "NEVER ROLLED" : ""].joined(separator: " ")
        let from = scroll.contentOffset.y
        YearProbe.bring?(page, .top, nil)
        try? await Task.sleep(for: .milliseconds(400))
        let soon = scroll.contentOffset.y
        try? await Task.sleep(for: .seconds(4))
        let words = YearProbe.all(in: scroll) { $0.accessibilityIdentifier == "journal-body-" + page.text }.first
        YearProbe.say("ROLLS \(turn) \(how) from \(Int(from)), at \(Int(soon)) after 400 ms and \(Int(scroll.contentOffset.y)) at last, its page at \(words.map { String(Int($0.convert($0.bounds, to: window).minY)) } ?? "none")")
      }
      YearProbe.say("ROLLS END")
    }
  }

  func stopsWhatRolls() {
    let ways = ["nothing", "set to its end", "cut where it stands", "set to its end and cut there", "cut to its end"]
    func how(_ scroll: UIScrollView) -> String { YearProbe.how(scroll) + (scroll.isScrollAnimating ? "A" : "") }
    Task {
      for turn in 0..<10 {
        YearProbe.bring?(nil, .bottom, nil); try? await Task.sleep(for: .seconds(2))
        guard let scroll else { return YearProbe.say("ROLLS END, no canvas") }
        let first = scroll.contentOffset.y, what = ways[turn % ways.count]
        YearProbe.say("ROLLS ready \(turn)")

        var was = first, met = 0, frames = 0
        await Ticks.run {
          let at = scroll.contentOffset.y
          met = at != was && !scroll.isTracking ? met + 1 : 0
          was = at; frames += 1
          return met < 8 && frames < 1_800
        }
        let from = "\(Int(scroll.contentOffset.y))" + how(scroll)
        switch what {
        case "set to its end": scroll.contentOffset.y = first
        case "cut where it stands": scroll.setContentOffset(scroll.contentOffset, animated: false)
        case "set to its end and cut there": scroll.contentOffset.y = first; scroll.setContentOffset(scroll.contentOffset, animated: false)
        case "cut to its end": scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: first), animated: false)
        default: break
        }
        let after = "\(Int(scroll.contentOffset.y))" + how(scroll)
        var path: [String] = []
        await Ticks.run { path.append("\(Int(scroll.contentOffset.y))" + how(scroll)); return path.count < 12 }
        try? await Task.sleep(for: .seconds(4))
        YearProbe.say("STOPS \(turn) \(what): its end \(Int(first)), rolled to \(from), then \(after), frames \(path.joined(separator: " ")), at last \(Int(scroll.contentOffset.y))\(how(scroll))")
      }
      YearProbe.say("ROLLS END")
    }
  }

  // An echo's short way, from today's page to one about two pages up, twelve times: an older page of about 1,700 points comes in with its
  // first frame or its second, and in the last two none does. Told: how far the pages on the screen went from one frame to the next.
  func shortWays() {
    func places() -> [String: CGFloat] {
      guard let scroll, let window = YearProbe.window else { return [:] }
      let words = YearProbe.all(in: scroll) { $0 is UITextView && ($0.accessibilityIdentifier ?? "").hasPrefix("journal-") }
      return Dictionary(words.map { ($0.accessibilityIdentifier ?? "", $0.convert($0.bounds, to: window)) }.filter { $0.1.intersects(window.bounds) }.map { ($0.0, $0.1.minY) }, uniquingKeysWith: { one, _ in one })
    }
    Task {
      for turn in 0..<12 {
        YearProbe.bring?(nil, .bottom, nil); try? await Task.sleep(for: .milliseconds(1_500))
        guard let model, let page = model.journal.earlierPages.dropLast(2).last?.day else { return YearProbe.say("SHORT END, no page") }

        let day = page.text, lands = turn < 10 ? turn % 2 : -1
        var stood = places(), shifts: [String] = [], frame = 0
        YearProbe.bring?(page, .top, .easeInOut(duration: 0.35))
        await Ticks.run {
          let stands = places(), common = stood.keys.filter { stands[$0] != nil }.min()
          shifts.append(common.map { String(Int((stands[$0]! - stood[$0]!).rounded())) } ?? "-")
          stood = stands
          if frame == lands { self.older(122) }
          frame += 1
          return frame < 70
        }
        try? await Task.sleep(for: .milliseconds(600))
        YearProbe.say("SHORT \(turn), an older page \(lands < 0 ? "never" : "with frame \(lands)"): \(shifts.joined(separator: " ")); its page ends at \(places()["journal-body-" + day].map { String(Int($0)) } ?? "none")")
      }
      YearProbe.say("SHORT END")
    }
  }
  func sent(_ scroll: UIScrollView) {
    carries = false
    guard let window = YearProbe.window else { return }
    let left = scroll.contentOffset.y < 0 ? 0 : Int(gap(in: scroll, window))
    carried += 1
    let isUntold = if let told, let apart { abs(told - Double(scroll.contentOffset.y) - apart) > 1 } else { false }
    if isUntold { untold += 1; if left > 90 { untoldBare += 1 } }
    YearProbe.step((left > 90 ? "COMMIT bare" : "COMMIT") + (isUntold ? " untold" : ""))
    guard left > 90 else { return }
    sentBare += 1
    if sentBare < 13 { YearProbe.say("SENT bare \(left) at \(Int(YearProbe.now())), stands at \(Int(scroll.contentOffset.y)): " + YearProbe.steps.suffix(22).joined(separator: ", ")) }
  }

  func begin(_ model: AppModel) {
    self.model = model
    link.add(to: .main, forMode: .common)
    // An older page comes in the very moment the keyboard starts to, and again as it goes.
    for moment in [UIResponder.keyboardWillShowNotification, UIResponder.keyboardWillHideNotification] where asked == "keyboard" {
      NotificationCenter.default.addObserver(forName: moment, object: nil, queue: nil) { _ in
        MainActor.assumeIsolated {
          self.older(); self.stands("KEYBOARD moves")
          Task { try? await Task.sleep(for: .seconds(2)); self.stands("KEYBOARD stands") }
        }
      }
    }
  }

  // The page being read, and today's page with the caret on it.
  func stands(_ name: String) {
    guard let window = YearProbe.window, let scroll else { return }
    let words = YearProbe.all(in: scroll) { $0 is UITextView && ($0.accessibilityIdentifier ?? "").hasPrefix("journal-") }.compactMap { $0 as? UITextView }
    let read = words.map { ($0.accessibilityIdentifier ?? "", $0.convert($0.bounds, to: window)) }.filter { $0.1.maxY > scroll.adjustedContentInset.top && $0.1.minY < window.bounds.height }.min { $0.1.minY < $1.1.minY }
    let writes = words.first { $0.isFirstResponder }, caret = writes.flatMap { view in view.selectedTextRange.map { view.convert(view.caretRect(for: $0.end), to: window) } }
    YearProbe.say("STANDS \(name): reads \(read?.0 ?? "none") at \(Int(read?.1.minY ?? 0)), caret from \(Int(caret?.minY ?? -1)) to \(Int(caret?.maxY ?? -1)), room ends at \(Int(window.bounds.height - scroll.adjustedContentInset.bottom)), offset \(Int(scroll.contentOffset.y)) of \(Int(scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height))")
  }

  // The text grows two sizes above and under the reader, and comes back.
  func grows() {
    guard let window = YearProbe.window else { return }
    Task {
      stands("SIZE as it was")
      window.traitOverrides.preferredContentSizeCategory = .extraExtraExtraLarge
      try? await Task.sleep(for: .seconds(2)); stands("SIZE larger")
      window.traitOverrides.preferredContentSizeCategory = .large
      try? await Task.sleep(for: .seconds(2)); stands("SIZE as it was")
    }
  }

  // Bold Text goes on while the app runs, and off again: what each mounted page has of the canvas, and what its words take.
  func bolder() {
    typealias Set = @convention(c) (Bool) -> Void
    guard let symbol = dlsym(dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW), "_AXSSetEnhanceTextLegibilityEnabled") else { return YearProbe.say("BOLD has no switch") }
    let set = unsafeBitCast(symbol, to: Set.self)
    Task {
      rooms("BOLD off, as it opened")
      set(true); try? await Task.sleep(for: .seconds(4)); rooms("BOLD on")
      if let scroll { scroll.contentOffset.y -= 3 * scroll.bounds.height }
      try? await Task.sleep(for: .seconds(2)); rooms("BOLD on, three screens up")
      set(false); try? await Task.sleep(for: .seconds(4)); rooms("BOLD off again")
    }
  }
  func rooms(_ name: String) {
    guard let scroll, let window = YearProbe.window else { return }
    let words = YearProbe.all(in: scroll) { $0 is UITextView && ($0.accessibilityIdentifier ?? "").hasPrefix("journal-") }.compactMap { $0 as? UITextView }
      .map { ($0, $0.convert($0.bounds, to: window)) }.filter { $0.1.intersects(window.bounds.insetBy(dx: 0, dy: -window.bounds.height)) }.sorted { $0.1.minY < $1.1.minY }
    let said = words.map { view, place in
      let needs = JournalBodyText.height(for: view.text, width: place.width, font: .systemFont(ofSize: view.font?.pointSize ?? 17)), drawn = view.font.map { JournalBodyText.height(for: view.text, width: place.width, font: $0) } ?? 0
      return "\(view.accessibilityIdentifier?.suffix(5) ?? "") has \(Int(place.height)) draws \(Int(drawn)) in \(view.font?.fontName.suffix(9) ?? "none") would take \(Int(needs))"
    }
    YearProbe.say("\(name): \(UIAccessibility.isBoldTextEnabled ? "bold" : "plain"); " + said.joined(separator: "; "))
  }

  func gap(in scroll: UIScrollView, _ window: UIWindow) -> CGFloat {
    let words = YearProbe.all(in: scroll) { $0 is UITextView && ($0.accessibilityIdentifier ?? "").hasPrefix("journal-") }.map { $0.convert($0.bounds, to: window) }
      .filter { $0.intersects(window.bounds) }.sorted { $0.minY < $1.minY }
    var gap = max(0, (words.first?.minY ?? window.bounds.height) - scroll.adjustedContentInset.top), end = words.first?.maxY ?? 0
    for place in words.dropFirst() { gap = max(gap, place.minY - end); end = place.maxY }
    return gap
  }

  @objc func take() {
    guard let window = YearProbe.window else { return }
    if scroll == nil {
      guard let page = YearProbe.all(in: window, { $0.accessibilityIdentifier == "journal-editor" }).first else { return }
      var above = page.superview
      while above != nil, !(above is UIScrollView) { above = above?.superview }
      scroll = above as? UIScrollView
      moves = scroll?.observe(\.contentOffset) { [weak self] scroll, _ in
        MainActor.assumeIsolated {
          YearProbe.step("moved to \(Int(scroll.contentOffset.y))")
          if YearProbe.tapped > 0, abs(scroll.contentOffset.y - YearProbe.jumpedFrom) > 400 {
            YearProbe.lift.append("JUMP:\(Int(scroll.contentOffset.y))" + YearProbe.how(scroll))
            if YearProbe.value("who") != nil {
              let by = Thread.callStackSymbols.dropFirst(4).map { $0.split(separator: " ", omittingEmptySubsequences: true).dropFirst(1).filter { !$0.hasPrefix("0x") }.prefix(9).joined(separator: " ") }.prefix(45).joined(separator: " < ")
              YearProbe.say("JUMPED at \(Int(YearProbe.now() - YearProbe.tapped)) from \(Int(YearProbe.jumpedFrom)) to \(Int(scroll.contentOffset.y))" + YearProbe.how(scroll) + (scroll.isScrollAnimating ? "A" : "") + " by \(by)")
            }
          }
          YearProbe.jumpedFrom = scroll.contentOffset.y
          if YearProbe.tapped > 0, YearProbe.value("who") != nil {
            let by = Thread.callStackSymbols.dropFirst(4).filter { !$0.contains("Foundation") && !$0.contains("libswift") }.prefix(40)
              .map { $0.split(separator: " ", omittingEmptySubsequences: true).dropFirst(3).prefix(8).joined(separator: " ") }.prefix(16).joined(separator: " < ")
            YearProbe.write("moved", Int(YearProbe.now() - YearProbe.tapped), Int(scroll.contentOffset.y), scroll.isTracking, scroll.isDecelerating, scroll.isScrollAnimating, Int(scroll.adjustedContentInset.bottom), by == YearProbe.callers ? "same" : by)
            YearProbe.callers = by
          }
          guard let self, YearProbe.commits, !self.carries else { return }
          self.carries = true; afterThisCommit { [weak self] in self?.sent(scroll) }
        }
      }
    }
    guard let scroll else { return }
    // The system may move the canvas as a picture alone, its true place already at the way's end.
    if let shown = scroll.layer.presentation(), abs(shown.bounds.minY - scroll.bounds.minY) > 1, behind < 120 {
      behind += 1
      let moves = (scroll.layer.animationKeys() ?? []).map { key in [key, String(Int((scroll.layer.animation(forKey: key)?.duration ?? 0) * 1_000))].joined(separator: "/") }
      YearProbe.say("BEHIND \(Int(YearProbe.now())): stands at \(Int(scroll.bounds.minY)), shown at \(Int(shown.bounds.minY)), moved by \(moves.joined(separator: " ")), drags \(scroll.isDragging) glides \(scroll.isDecelerating)")
    }
    let mounted = YearProbe.all(in: scroll) { $0 is UITextView && ($0.accessibilityIdentifier ?? "").hasPrefix("journal-") }
      .map { ($0.accessibilityIdentifier ?? "", $0.convert($0.bounds, to: window)) }
    let words = mounted.filter { $0.1.intersects(window.bounds) }.sorted { $0.1.minY < $1.1.minY }
    let top: CGFloat = words.first?.1.minY ?? window.bounds.height
    var gap: CGFloat = max(0, top - scroll.adjustedContentInset.top), end: CGFloat = words.first?.1.maxY ?? 0
    for (_, place) in words.dropFirst() { gap = max(gap, place.minY - end); end = place.maxY }
    if scroll.contentOffset.y < 0 { gap = min(gap, 72) }

    var frame = Frame(at: YearProbe.now(), offset: Double(scroll.contentOffset.y), page: words.first?.0 ?? "none", y: Double(top), gap: Double(gap),
                      held: scroll.isTracking, glides: scroll.isDecelerating, made: YearProbe.made)
    frame.spent = YearProbe.spent; frame.today = words.contains { $0.0 == "journal-editor" }
    if frame.held != (frames.last?.held ?? false) || frame.glides != (frames.last?.glides ?? false) { since = frame.at; due = asked == "held" ? [800, 1_900] : [350] }
    if (asked == "held" && frame.held) || (asked == "glides" && frame.glides), let next = due.first, frame.at - since > next { due.removeFirst(); older() }
    if came { frame.came = true; came = false }
    // How far the page that was at the top in the last frame has gone on the screen since, or that it is mounted no more.
    if let last = frames.last, last.page != "none" { frame.moved = mounted.first { $0.0 == last.page }.map { Double($0.1.minY) - last.y } }
    let rests = frame.offset == stood
    stood = frame.offset
    still = rests && !frame.held ? still + 1 : 0
    if still > 20, still % 30 == 0 { compares(scroll) }
    if still == 20, let told { apart = told - frame.offset }
    if still < 60 { frames.append(frame) } else if still == 60 { tell() }
  }

  // What SwiftUI said in this walk of a scroll's modifier it wouldn't call again in a frame, read once the canvas rests.
  func tellOfTheLog(from began: Double) {
    let walk = walk, until = YearProbe.now(), date = Date()
    Task.detached(priority: .utility) {
      guard let store = try? OSLogStore(scope: .currentProcessIdentifier),
            let said = try? store.getEntries(at: store.position(date: date.addingTimeInterval((began - until) / 1_000)), matching: NSPredicate(format: "composedMessage CONTAINS %@", "multiple times per frame")) else {
        return YearProbe.say("SAID \(walk): the log can't be read")
      }
      let lines = said.map { "\(Int(until + $0.date.timeIntervalSince(date) * 1_000)) \($0.composedMessage.prefix(90))" }
      YearProbe.say("SAID \(walk): \(lines.count) times\(lines.isEmpty ? "" : ": ")\(lines.prefix(6).joined(separator: "; "))")
    }
  }

  func older(_ long: Int = 40) {
    guard let model, let first = model.journal.earlierPages.first?.day else { return }
    let page = SavePage(day: first.adding(days: -1), document: PageDocument(body: String(repeating: "An older page came in. ", count: long)), typedOver: PageDocument())
    _ = try? model.journal.runner.run(page); model.journal.refresh(); came = true
  }

  func tell() {
    defer { frames = [] }
    if let scroll, let window = YearProbe.window, let bar = scroll.subviews.filter({ String(describing: type(of: $0)).contains("ScrollIndicator") && $0.bounds.height > $0.bounds.width }).first {
      let place = bar.convert(bar.bounds, to: window)
      YearProbe.say("INDICATOR \(Int(place.midX)) \(Int(place.midY)) \(Int(place.height))")
    }
    guard frames.count > 65 else { return }
    walk += 1
    if asked == "size" { grows() }
    if asked == "bold", walk == 1 { bolder() }
    let longest = zip(frames, frames.dropFirst()).map { $1.at - $0.at }.max() ?? 0
    let steps = zip(frames, frames.dropFirst()).map { abs($1.offset - $0.offset) }.filter { $0 > 0.5 }
    let commits = YearProbe.commits ? "\(sentBare) of \(carried) commits that carried the canvas were bare, \(untold) with a place not told" : "commits not counted"
    YearProbe.say("WALK \(walk) frames \(frames.count) from \(Int(frames[0].offset)) to \(Int(frames.last!.offset)), moved in \(steps.count) of them by \(Int(steps.max() ?? 0)) at most, longest \(Int(longest)) ms; \(commits)")
    for (one, next) in zip(frames, frames.dropFirst()) where next.at - one.at > 100 {
      let spent = next.spent.map { what, now in (what, now.count - (one.spent[what]?.count ?? 0), now.ms - (one.spent[what]?.ms ?? 0)) }.filter { $0.1 > 0 }.sorted { $0.2 > $1.2 }
      YearProbe.say("LONG \(walk) \(Int(next.at - one.at)) ms at \(Int(next.at)), rolled \(Int(next.offset - one.offset)), today's page \(one.today ? "on" : "off") the screen, then \(next.today ? "on" : "off"): " + spent.map { "\($0.0) \($0.1) in \(Int($0.2.rounded())) ms" }.joined(separator: ", "))
    }
    (carried, sentBare, untold, untoldBare) = (0, 0, 0, 0)
    tellOfTheLog(from: frames[0].at)
    for (index, frame) in frames.enumerated() where frame.came {
      let after = zip(frames, frames.dropFirst()).dropFirst(max(0, index - 1)).prefix(8).map { $1.at - $0.at }
      YearProbe.say("ARRIVAL \(walk) \(frame.held ? "held" : frame.glides ? "glides" : "rests") longest \(Int(after.max() ?? 0)) of \(after.map { "\(Int($0))" }.joined(separator: " ")), pages made \(frames[min(frames.count - 1, index + 7)].made - frames[max(0, index - 1)].made) in them, \(frames.last!.made - frames[0].made) in the walk")
      let around = Array(zip(frames.indices, frames))[max(0, index - 4)...min(frames.count - 1, index + 8)]
      let stays = index == 0 || frames[index - 1].page == frame.page
      YearProbe.say("JUMP \(walk) \(frame.held ? "held" : frame.glides ? "glides" : "rests") the page at the top went by " + around.map { one in "\(one.0 == index ? "HERE " : "")\(one.1.moved.map { String(($0 * 10).rounded() / 10) } ?? "gone")/\(one.0 == 0 ? 0 : Int(one.1.at - frames[one.0 - 1].at))" }.joined(separator: ", "))
      YearProbe.say("CAME \(walk) \(frame.held ? "held" : "glides") at frame \(index), the page at the top \(stays ? "stays" : "becomes another") in it: " + around.map { "\($0 == index ? "HERE " : "")\($1.page.suffix(5)) \(($1.y * 10).rounded() / 10)" }.joined(separator: ", "))
    }
  }
}
// THROWAWAY: what the canvas asked for since the probe last said it.
nonisolated enum Asked {
  static let held = Mutex<[(what: String, width: Double, count: Int, ms: Double)]>([])
  static func tell(_ what: String, _ width: CGFloat, _ count: Int, _ ms: Double) {
    held.withLock { held in
      if let at = held.firstIndex(where: { $0.what == what && $0.width == Double(width) }) { held[at].count += count; held[at].ms += ms }
      else {
        held.append((what, Double(width), count, ms))
        // Which way each width comes: the frames of SwiftUI and UIKit above the first page that is measured at it.
        guard !YearProbe.wrong.isEmpty, what.hasPrefix("words") else { return }
        let way = Thread.callStackSymbols.compactMap { line -> String? in
          let words = line.split(separator: " ", omittingEmptySubsequences: true)
          return words.count > 3 ? String(words[1].prefix(9)) + ":" + String(words[3].prefix(150)) : nil
        }.filter { !$0.contains("AttributeGraph") && !$0.hasPrefix("AttributeG") }
        print("WAY to", width.description, "of", what, "is", way.dropFirst(3).prefix(46).joined(separator: " < "))
      }
    }
  }
  static func take() -> String {
    held.withLock { held in
      defer { held = [] }
      return held.isEmpty ? "nothing" : held.map { [String($0.count), $0.what, "at", $0.width.formatted(.number.precision(.fractionLength(0...4))), "in", String(Int($0.ms.rounded())), "ms"].joined(separator: " ") }.joined(separator: ", ")
    }
  }
}

// Echoes opened again and again by the app itself, the main thread held at one of the places where a slow phone holds it: where the passage
// stands at last, under which cover each step was made and by whom, and what the foot is made of.
@MainActor enum Passages {
  static var stall = "", armed = false, events: [String] = [], from = 0.0, last: CGFloat = 0, foot = "", way = "", watched: [NSKeyValueObservation] = []
  static var glide = 0.35, steps = 0, ours = 0, makers: [String: String] = [:], bars = ""
  static var detent: ((PresentationDetent) -> Void)?
  static weak var scroll: UIScrollView?

  static func note(_ what: @autoclosure () -> String) { if from > 0, events.count < 160 { through(); events.append("\(Int(YearProbe.now() - from)): \(what())") } }
  // Steps of one maker in a row are one line.
  // Where the canvas stood in each frame, and how far it went against the way it took in the end.
  static var frames: [CGFloat] = [], asked = 0
  static func back(_ frames: ArraySlice<CGFloat>) -> Int {
    guard let first = self.frames.first, let last = self.frames.last else { return 0 }
    let way: CGFloat = last < first ? -1 : 1
    var furthest = -CGFloat.infinity, back: CGFloat = 0
    for frame in frames { furthest = max(furthest, way * frame); back = max(back, furthest - way * frame) }
    return Int(back)
  }
  // The longest way the canvas went from one frame to the next.
  static func leap() -> Int { Int(zip(frames, frames.dropFirst()).map { abs($1 - $0) }.max() ?? 0) }
  static var run: (maker: String, begins: Int, ends: Int, from: CGFloat, to: CGFloat, steps: Int)?
  static func through() {
    guard let run else { return }
    Passages.run = nil
    events.append("\(run.begins) to \(run.ends): to \(Int(run.to)), \(Int(run.to - run.from)) on in \(run.steps) steps, by \(run.maker)")
  }

  static var glides = "idle", limit = 60
  static var phases: [(at: ContinuousClock.Instant, phase: ScrollPhase)] = []
  static func phase(_ phase: ScrollPhase) { phases.append((.now, phase)); glides = "\(phase)"; note("SwiftUI's phase is \(phase)") }
  static func over() { note("the way is over, SwiftUI's phase \(glides)\(scroll?.isScrollAnimating == true ? ", the scroll view animates" : "")") }
  static func asksAnew(_ goesOn: Bool) { note("the sheet sinks, the way is \(goesOn ? "asked for again" : "left where it is")") }
  static func lay(_ frames: Int) { note("the canvas lies over its foot, \(frames) frames waited for") }
  static func stoodSixty() { note("sixty still frames") }
  static func waits(_ already: Bool) { if !already { note("stands at its place and waits for the sheet to sink") } }

  // For a second, once in each opening.
  static func holds(_ place: String) {
    guard armed, stall == place else { return }
    armed = false; note("held as \(place)"); usleep(1_000_000); note("goes on")
  }
  static func asks() {
    if asked == 0, from > 0, let scroll { asked = frames.count; frames.append(scroll.contentOffset.y) }
    note("the way is asked for, \(tells())"); holds("asked")
    if stall == "commit" { afterThisCommit { holds("commit") } }
  }
  static func sheet(_ height: CGFloat) { note(String(format: "the sheet is %.2f", height)); holds("sheet") }
  static func wayIs(_ end: CGFloat, _ ends: [CGFloat], _ stands: CGFloat, _ phase: ScrollPhase) {
    let now = "the way ends at \(Int(end)), noted \(ends.map { String(Int($0)) }.joined(separator: " ")), \(phase)"
    if from > 0, now != way { way = now; note("\(now), the canvas at \(Int(stands))") }
  }

  static func tells() -> String {
    guard let scroll else { return "no canvas" }
    return String(format: "foot %.1f = %.1f + %.1f", scroll.adjustedContentInset.bottom, scroll.contentInset.bottom, scroll.adjustedContentInset.bottom - scroll.contentInset.bottom)
  }

  // Who moves the canvas, by the names on the stack: this canvas's ground, or whoever else.
  static func moved(_ scroll: UIScrollView) {
    guard from > 0 else { return }
    let covered = tells()
    if covered != foot { foot = covered; note(isBar ? "\(covered), \(rooms())" : covered) }
    guard abs(scroll.contentOffset.y - last) >= 0.5 else { return }
    let by = scroll.contentOffset.y - last
    last = scroll.contentOffset.y; steps += 1
    guard steps <= 900 else { return }
    let stack = Thread.callStackSymbols.dropFirst(3).map { $0.split(separator: " ", omittingEmptySubsequences: true).dropFirst(3).first.map(String.init) ?? "" }
    let isOurs = stack.contains { $0.contains("CanvasGround") || $0.contains("CanvasStand") }
    let names = stack.filter { !$0.contains("KeyValue") && !$0.contains("KVO") && !$0.contains("Passages") && !$0.contains("changeValue") }.prefix(14).map { String($0.prefix(70)) }.joined(separator: " < ")
    if isOurs { ours += 1 }
    let maker = makers[names] ?? "m\(makers.count + 1)"
    if makers[names] == nil { makers[names] = maker; YearProbe.say("AIM maker \(maker)\(isOurs ? ", ours" : ""): \(names)") }
    let who = "\(maker)\(isOurs ? " ours" : "")\(YearProbe.how(scroll))\(scroll.isScrollAnimating ? "A" : "")", at = Int(YearProbe.now() - from)
    if run?.maker != who { through(); run = (who, at, at, last - by, last, 0) }
    run?.ends = at; run?.to = last; run?.steps += 1
  }

  static func watch() {
    guard let window = YearProbe.window, let canvas = YearProbe.all(in: window, { $0 is UIScrollView && !($0 is UITextView) }).compactMap({ $0 as? UIScrollView }).max(by: { $0.contentSize.height < $1.contentSize.height }) else { return }
    scroll = canvas
    watched = [canvas.observe(\.contentOffset) { scroll, _ in MainActor.assumeIsolated { moved(scroll) } },
               canvas.observe(\.bounds) { scroll, _ in MainActor.assumeIsolated { moved(scroll) } },
               canvas.observe(\.contentInset) { scroll, _ in MainActor.assumeIsolated { moved(scroll) } }]
  }

  static func line(_ aim: (day: String, text: String)) -> CGRect? {
    guard let window = YearProbe.window, let page = YearProbe.all(in: window, { $0 is UITextView && $0.accessibilityIdentifier == "journal-body-\(aim.day)" }).first as? UITextView else { return nil }
    let words = (page.text as NSString).range(of: aim.text)
    guard words.location != NSNotFound, let start = page.position(from: page.beginningOfDocument, offset: words.location), let end = page.position(from: start, offset: 1),
          let one = page.textRange(from: start, to: end) else { return nil }
    return page.convert(page.firstRect(for: one), to: window)
  }
  // Every view around the canvas whose bottom safe area is another than that of the one inside it, and what each controller adds.
  static var isBar = false
  static func rooms() -> String {
    var above: UIView? = scroll, last = CGFloat.nan, said: [String] = []
    while let view = above {
      if view.safeAreaInsets.bottom != last {
        last = view.safeAreaInsets.bottom
        said.append("\(String(describing: type(of: view)).prefix(36)) \(Int(view.convert(view.bounds, to: nil).minY)) to \(Int(view.convert(view.bounds, to: nil).maxY)) \(String(format: "%.1f", last))")
      }
      above = view.superview
    }
    var next: UIResponder? = scroll
    while let one = next { if let controller = one as? UIViewController, controller.additionalSafeAreaInsets.bottom != 0 { said.append("\(String(describing: type(of: controller)).prefix(36)) adds \(controller.additionalSafeAreaInsets.bottom)") }; next = one.next }
    return said.joined(separator: " < ")
  }
  // The passage at rest over the lowered sheet: whether the bar's room is there, comes back under a finger, with the sheet gone, and at the
  // canvas's end that a hand has scrolled to.
  static func bar(_ name: String, _ echoes: JournalEchoes, swiped: Bool) async {
    guard let scroll else { return }
    func says(_ what: String) { YearProbe.say("AIM \(name): BAR \(what): \(tells()); \(home()); \(rooms())") }
    says("at rest")
    YearProbe.say("TAKE scroll"); try? await Task.sleep(for: .milliseconds(2_500)); says("after a finger")
    if swiped { YearProbe.say("TAKE swipe \(Int(sheetTop()))") } else { echoes.stand(on: echoes.access.today) }
    try? await Task.sleep(for: .milliseconds(4_000)); says(swiped ? "the sheet swiped away" : "back at tonight")
    for _ in 0..<25 where scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y > 1 { YearProbe.say("TAKE fling"); try? await Task.sleep(for: .milliseconds(1_500)) }
    says("scrolled to the end by hand")
  }
  static func sheetTop() -> CGFloat {
    guard let window = YearProbe.window else { return 0 }
    var above = window.rootViewController
    while let next = above?.presentedViewController { above = next }
    return above === window.rootViewController ? window.bounds.height : above?.view.map { $0.convert($0.bounds, to: window).minY } ?? 0
  }
  // Where the passage's line stands in what is free between the title and the sheet.
  static func stands(_ aim: (day: String, text: String)) -> String {
    guard let window = YearProbe.window, let scroll, let line = line(aim) else { return "NO LINE" }
    let top = scroll.adjustedContentInset.top, free = min(sheetTop(), window.bounds.height - scroll.adjustedContentInset.bottom), middle = (top + free) / 2
    return String(format: "off by %.1f of %.1f to %.1f, %@", line.midY - middle, top, free, line.minY >= top && line.maxY <= free ? "whole" : "NOT WHOLE")
  }
  // The bar's own buttons: whatever can be tapped within the lowest 110 points.
  static func foot(_ window: UIWindow) -> [UIView] {
    YearProbe.all(in: window) { $0 is UIControl && !$0.isHidden && $0.bounds.height > 20 && $0.convert($0.bounds, to: window).minY > window.bounds.height - 110 }
  }
  // What the foot is made of: the scroll view's own inset, the safe area of each view around it, and the system's bars.
  static func made() -> String {
    guard let window = YearProbe.window, let scroll else { return "no canvas" }
    var above: UIView? = scroll, areas: [String] = []
    while let view = above { let area = String(Int(view.safeAreaInsets.bottom)); if areas.last != area { areas.append(area) }; above = view.superview }
    let bars = foot(window).map { "\(type(of: $0)) \(Int($0.convert($0.bounds, to: window).minY)) to \(Int($0.convert($0.bounds, to: window).maxY))" }
    return "\(tells()), safe areas outwards \(areas.joined(separator: " ")), bars \(bars.isEmpty ? "none" : bars.joined(separator: " and "))"
  }
  // How far above its end the canvas stands, and where today's words end over the foot.
  static func home() -> String {
    guard let window = YearProbe.window, let scroll else { return "no canvas" }
    let short = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y
    let today = YearProbe.all(in: window) { $0.accessibilityIdentifier == "journal-editor" }.last as? UITextView
    let words = today.map { $0.convert($0.caretRect(for: $0.endOfDocument), to: window).maxY } ?? -1
    let bar = foot(window).map { $0.convert($0.bounds, to: window).minY }.min() ?? window.bounds.height
    return String(format: "%.1f short of the end, today's words end at %.1f, the bar begins at %.1f, the free room ends at %.1f, %@", short, words, bar, window.bounds.height - scroll.adjustedContentInset.bottom, words <= bar ? "clear of the bar" : "BEHIND THE BAR")
  }

  static func run(_ asked: String) {
    guard let app = YearProbe.app else { return }
    let side = YearProbe.before ? "1.0" : YearProbe.draft ? "draft" : "ours", echoes = app.journal.echoes, trigger = app.journal.today.adding(days: -14).text, today = app.journal.today.text
    Task {
      for _ in 0..<100 where echoes.pages[trigger] == nil { try? await Task.sleep(for: .milliseconds(100)) }
      watch()
      YearProbe.say("AIM \(side) at the start: \(made()); \(home())")
      isBar = asked.contains("swiped")
      let takers = asked.hasPrefix("taker"), named = asked.split(separator: ",").map(String.init)
      let cases = takers ? ["nobody mid", "nobody rest", "finger mid", "finger rest", "clock mid", "clock rest", "tap low", "voice mid", "voice rest"] : named
      for one in cases { await opens(one, side, echoes, one.hasSuffix("today") ? today : trigger, takers) }
      YearProbe.say("AIMS END")
    }
  }

  // One opening: `how-size-page`, as `asked-large-16`, or for a taker what takes the canvas, by a second of the way's own time or as it has
  // come to rest, the sheet sinking three seconds after the way was asked for.
  static func opens(_ one: String, _ side: String, _ echoes: JournalEchoes, _ trigger: String, _ takers: Bool) async {
    let parts = one.split(separator: takers ? " " : "-").map(String.init), page = takers ? 16 : Int(parts[2]) ?? 16
    guard let scroll, let match = echoes.pages[trigger]?.matches.first(where: { $0.text.contains("page \(page).") }) else { return YearProbe.say("AIM \(side) \(one): NO MATCH") }
    let aim = (day: match.day, text: match.text), is14 = LocalDay(trigger)
    from = 0
    if one.hasSuffix("today") { YearProbe.bring?(nil, .bottom, nil) } else { YearProbe.bring?(is14, .center, nil) }
    try? await Task.sleep(for: .milliseconds(1_500))
    detent?(.medium); echoes.open(trigger); try? await Task.sleep(for: .milliseconds(1_800))
    if parts[1] == "large" { detent?(.large); try? await Task.sleep(for: .milliseconds(1_500)) }
    // The canvas above the passage, as somebody leaves it who has read on over the sheet: the way leads down.
    if parts.last == "below" { YearProbe.bring?(LocalDay(aim.day)?.adding(days: -1), .center, nil); try? await Task.sleep(for: .milliseconds(1_000)) }

    (events, steps, ours, way, last) = ([], 0, 0, "", scroll.contentOffset.y)
    (stall, armed, foot, from) = (takers ? "" : parts[0], true, tells(), YearProbe.now())
    note("Open, \(foot), the canvas at \(Int(last)), \(stands(aim))")
    (frames, asked) = ([scroll.contentOffset.y], 0)
    // Every standstill of the main thread from 100 ms on, by the ticks that the display's link gets no turn for.
    var ticked = YearProbe.now()
    Task { await Ticks.run {
      let now = YearProbe.now()
      if from > 0, now - ticked >= 100 { note("the main thread stood for \(Int(now - ticked)) ms") }
      ticked = now
      frames.append(scroll.contentOffset.y)
      return from > 0
    } }
    let isLow = parts[1] == "low", late = takers ? isLow || !YearProbe.before ? 0 : 5_000 : parts[0] == "late" ? 700 : 0
    glide = takers && parts[1] != "rest" ? 3 : 0.35; limit = takers ? 900 : 60
    if echoes.walk(from: trigger, to: match) {
      if late == 0 { detent?(JournalEchoSheet.lowered) }
      holds("tapped")
    }
    if takers {
      let takes = parts[1] == "rest" ? 1_200 : 500
      try? await Task.sleep(for: .milliseconds(takes))
      let before = ours, stood = scroll.contentOffset.y
      note("\(parts[0]) is asked for, \(stands(aim))"); YearProbe.say("TAKE \(parts[0])")
      if parts[0] == "voice" { scroll.setContentOffset(CGPoint(x: 0, y: scroll.contentOffset.y - 400), animated: false) }
      if parts[0] == "clock" { scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true) }
      try? await Task.sleep(for: .milliseconds(5_000 - takes))
      let sank = scroll.contentOffset.y
      note("the sheet is told to sink"); detent?(JournalEchoSheet.lowered)
      try? await Task.sleep(for: .milliseconds(2_500))
      YearProbe.say("AIM \(side) \(one): TAKER, the canvas stood at \(Int(stood)) as it was taken, at \(Int(sank)) as the sheet sank, at \(Int(scroll.contentOffset.y)) at last, ours \(ours - before) times since")
    } else if late > 0 {
      try? await Task.sleep(for: .milliseconds(late))
      note("the sheet is told to sink"); detent?(JournalEchoSheet.lowered)
    }
    try? await Task.sleep(for: .milliseconds(3_000))
    let rest = scroll.contentOffset.y
    YearProbe.say("AIM \(side) \(one): \(stands(aim)); at rest \(made()); the sheet from \(Int(sheetTop())); turned back \(back(frames[asked...])) since the asking and \(back(frames[...asked])) before it with \(foot) at Open, at most \(leap()) in a frame; led from \(Int(frames.first ?? 0)) to \(Int(rest))")
    through(); glide = 0.35; limit = 60
    for event in events { YearProbe.say("AIM| \(side) \(one) | \(event)") }
    from = 0

    if isBar { await bar("\(side) \(one)", echoes, swiped: parts.last == "swiped"); echoes.stand(on: echoes.access.today); return YearProbe.say("AIM DONE \(side) \(one)") }

    // A finger draws the lowered sheet up: what the foot does while the sheet's top is on its way.
    let swipes = !takers && (YearProbe.value("swipes") != nil || parts[0] == "none" && page != 15)
    if parts[0] == "none", !takers, !swipes {
      let stood = scroll.contentOffset.y, until = YearProbe.now() + 3_500, began = YearProbe.now()
      var tops: [Int] = [], foots: [String] = [], foot = -1
      Task { await Ticks.run {
        let top = Int(sheetTop()), covers = Int(scroll.contentInset.bottom)
        if tops.last != top { tops.append(top) }
        if covers != foot { foot = covers; foots.append("\(covers) at \(Int(YearProbe.now() - began)) ms, the top at \(top), the canvas moved \(Int(scroll.contentOffset.y - stood))") }
        return YearProbe.now() < until
      } }
      YearProbe.say("TAKE raise \(Int(sheetTop()))"); try? await Task.sleep(for: .milliseconds(4_000))
      YearProbe.say("AIM \(side) \(one): RAISED by a finger, the sheet's top at \(tops.count) heights from \(tops.first ?? 0) to \(tops.last ?? 0); the foot \(foots.joined(separator: "; "))")
    } else if swipes {
      let stood = scroll.contentOffset.y
      YearProbe.say("TAKE swipe \(Int(sheetTop()))"); try? await Task.sleep(for: .milliseconds(4_000))
      YearProbe.say("AIM \(side) \(one): SWIPED away the sheet, \(echoes.sheetDay == nil ? "gone" : "STILL THERE"), the canvas moves \(Int(scroll.contentOffset.y - stood)), then \(stands(aim)); \(made())")
    }
    echoes.stand(on: echoes.access.today); if echoes.sheetDay == nil, swipes || parts[0] == "none" { YearProbe.bring?(nil, .bottom, nil) }
    try? await Task.sleep(for: .milliseconds(2_500))
    YearProbe.say("AIM \(side) \(one): HOME \(home()); \(made())")
    YearProbe.say("AIM DONE \(side) \(one)")
  }
}
#endif
