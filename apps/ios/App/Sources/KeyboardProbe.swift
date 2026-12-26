#if DEBUG && targetEnvironment(simulator)
import DomainKit
import Foundation
import GymDomain
import JournalDomain
import RoadmapDomain
import SwiftUI
import SyncCore
import Synchronization
import UIKit

// THROWAWAY. What a field's first and later keyboards cost the main thread, from the finger's lift to the turn that brings the
// keyboard, with a motion of ours beside it (`-probe-motion on`), with none of ours (`off`), and with none of UIKit's either (`none`).
@MainActor enum KeyboardProbe {
  nonisolated static func value(_ name: String) -> String? {
    let arguments = ProcessInfo.processInfo.arguments
    guard let at = arguments.firstIndex(of: "-probe-" + name), at + 1 < arguments.count else { return nil }
    return arguments[at + 1]
  }
  nonisolated static let place = value("place")
  nonisolated static let motion = value("motion") ?? "on"
  nonisolated static let log = value("log")
  // today, promise (the focus set in the update that swaps the pages), handover (the old page leaves after), one (one field for all).
  nonisolated(unsafe) static var shape = value("shape") ?? "product"
  nonisolated static let ours = motion == "on"
  // The fades that main took away already, put back.
  nonisolated static let fades = motion == "on" && ["email", "code", "page"].contains(place ?? "")
  // Whether what answers a field's focus is a change of ours at all, on a step's page and in its sheets.
  nonisolated static let swaps = ours || !["step"].contains(place ?? "")

  nonisolated static func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
  nonisolated static func say(_ line: String) {
    guard let log, let out = fopen(log, "a") else { return }
    fputs(line + "\n", out); fclose(out)
  }

  // MARK: The meter

  static var lifted = 0.0, handled = 0.0, focused = 0.0, announced = 0.0, first = 0.0, stood = 0.0
  static var woke = 0.0, keyboards = 0, leaving = false
  // The main thread's own work, without its waits for other processes: at the finger's lift and at the first frame.
  static var worked = 0.0, spent = 0.0
  static func work() -> Double { Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6 }
  static var turns: [(from: Double, to: Double)] = [], ticks: [Double] = []
  static var observers: [CFRunLoopObserver] = []
  static var link: CADisplayLink?
  static let ticker = Ticker()
  nonisolated static let beat = Atomic<UInt64>(0)

  final class Ticker: NSObject {
    @objc func tick(_ link: CADisplayLink) { if KeyboardProbe.lifted > 0 { KeyboardProbe.ticks.append(KeyboardProbe.now()) } }
  }

  // It watches every finger on the window and takes none.
  final class Finger: UIGestureRecognizer, UIGestureRecognizerDelegate {
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {}
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
      KeyboardProbe.up(at: (touches.first?.timestamp ?? 0) * 1_000)
      state = .failed
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { state = .failed }
    func gestureRecognizer(_ one: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
  }

  static func up(at time: Double) {
    (lifted, handled, focused, announced, first, stood) = (time, now(), 0, 0, 0, 0)
    turns = []; ticks = []; worked = work()
  }

  static func meter() {
    let wakes = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue, true, .min) { _, _ in
      MainActor.assumeIsolated { woke = now() }
    }
    let sleeps = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, .max) { _, _ in
      MainActor.assumeIsolated {
        let at = now()
        if lifted > 0, at - woke > 3, turns.count < 4_000 { turns.append((woke, at)) }
        if announced > 0, first == 0 { first = at; spent = work() - worked }
        woke = at
      }
    }
    observers = [wakes!, sleeps!]
    for observer in observers { CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes) }
    link = CADisplayLink(target: ticker, selector: #selector(Ticker.tick)); link?.add(to: .main, forMode: .common)

    let center = NotificationCenter.default
    for name in [UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification] {
      center.addObserver(forName: name, object: nil, queue: nil) { _ in MainActor.assumeIsolated { if focused == 0 { focused = now() }; if motion == "none" { UIView.setAnimationsEnabled(true) } } }
    }
    center.addObserver(forName: UIResponder.keyboardWillShowNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated { if lifted > 0, announced == 0 { announced = now() } }
    }
    center.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated {
        guard lifted > 0, stood == 0 else { return }
        stood = now()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { told() }
      }
    }
    center.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated { if leaving { leaving = false; left() } }
    }
  }

  static func told() {
    guard lifted > 0 else { return }
    let zero = lifted, came = first, stands = stood
    let before = turns.filter { $0.to > zero && $0.from < came }.map { (max($0.from, zero), $0.to) }
    let rising = turns.filter { $0.from >= came && $0.from < came + 600 }
    let gaps = zip(ticks, ticks.dropFirst()).filter { $0.0 >= zero && $0.0 < came + 600 }.map { $1 - $0 }
    let at = { (time: Double) in time == 0 ? "none" : String(Int((time - zero).rounded())) }
    keyboards += 1
    let holds = before.map { $0.1 - $0.0 }
    var fields = ["KEY \(keyboards) place \(place ?? "?") motion \(motion)", "handled \(at(handled))", "focus \(at(focused))", "will \(at(announced))"]
    fields += ["first \(at(came))", "stood \(at(stands))", "longest \(Int((holds.max() ?? 0).rounded()))", "busy \(Int(holds.reduce(0, +).rounded()))", "cpu \(Int(spent.rounded()))"]
    fields += ["rising \(Int((rising.map { $0.to - $0.from }.max() ?? 0).rounded()))", "gap \(Int((gaps.max() ?? 0).rounded()))"]
    let long = turns.filter { $0.to - $0.from > 15 && $0.to > zero && $0.from < came + 900 }.map { "\(at($0.from))-\(at($0.to))" }
    say(fields.joined(separator: " ") + " | turns " + long.joined(separator: " "))
    lifted = 0
    leaving = true
    if !["code", "ways", "behind"].contains(place) { UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil) }
  }

  static func left() {
    if place == "find" { model?.roadmap?.reading.finds = false }
    if motion == "none" { UIView.setAnimationsEnabled(false) }
    say("GONE \(keyboards)")
  }

  // The main thread that has not answered for `-probe-patience` seconds, 8 where nothing is said, is stopped for good.
  static func watch() {
    let patience = UInt64(value("patience") ?? "") ?? 8
    beat.store(UInt64(now()), ordering: .relaxed)
    let flag = (log ?? "") + ".go"
    Thread.detachNewThread {
      var set = false, spoken: UInt64 = 0
      while true {
        usleep(100_000)
        if !set, FileManager.default.fileExists(atPath: flag) {
          set = true
          DispatchQueue.main.async { MainActor.assumeIsolated { UIView.setAnimationsEnabled(motion != "none"); say("GO") } }
        }
        let time = UInt64(now())
        if time % 500 < 100 { DispatchQueue.main.async { beat.store(UInt64(now()), ordering: .relaxed) } }
        let beaten = beat.load(ordering: .relaxed)
        if time > beaten + 1_500, time > spoken + 1_000 { spoken = time; say("SILENT for \(time - beaten)") }
        if time > beaten + patience * 1_000 { say("FROZEN"); _exit(0) }
      }
    }
  }

  // MARK: Who holds the keyboard

  // Each change of the field that writes and of the keyboard, with its time from the finger's lift, in the log and on the
  // screen's top line, so a film holds them too.
  static var top: UIWindow?
  static var hooked: Set<String> = []
  static func mark(_ what: String, _ more: String = "") {
    let at = Int((now() - lifted).rounded()), holder = window.flatMap(holder(in:)).map { $0.accessibilityIdentifier ?? "a view" } ?? "nobody"
    say("MARK \(at) \(what), held by \(holder)\(more.isEmpty ? "" : "\n" + more)")
    guard let label = top?.rootViewController?.view as? UILabel else { return }
    label.text = "\(at) \(what)\n" + (label.text ?? "").split(separator: "\n").prefix(5).joined(separator: "\n")
  }

  static func holder(in view: UIView) -> UIView? {
    if view.isFirstResponder { return view }
    for part in view.subviews { if let found = holder(in: part) { return found } }
    return nil
  }

  static func trace() {
    guard value("trace") != nil, let scene = window?.windowScene else { return }
    let over = UIWindow(windowScene: scene), home = UIViewController(), label = UILabel()
    label.numberOfLines = 6; label.font = .monospacedSystemFont(ofSize: 13, weight: .bold); label.textAlignment = .center
    home.view = label; over.rootViewController = home; over.windowLevel = .statusBar + 1; over.isUserInteractionEnabled = false
    over.frame = CGRect(x: 0, y: 105, width: scene.screen.bounds.width, height: 110); over.isHidden = false; top = over
    let names: [(Notification.Name, String)] = [(UIResponder.keyboardWillHideNotification, "will HIDE"), (UIResponder.keyboardDidHideNotification, "did HIDE"),
      (UIResponder.keyboardWillShowNotification, "will show"), (UIResponder.keyboardDidShowNotification, "did show"),
      (UITextField.textDidEndEditingNotification, "ends"), (UITextField.textDidBeginEditingNotification, "begins")]
    for (name, word) in names {
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { told in
        nonisolated(unsafe) let note = told
        MainActor.assumeIsolated {
          let field = note.object as? UITextField, frame = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect).map { " to \(Int($0.minY)) in \(note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] ?? 0) s" }
          if let field { hook(type(of: field)) }
          mark((field?.accessibilityIdentifier.map { $0 + " " } ?? "") + word + (frame ?? ""))
        }
      }
    }
  }

  // The field's own steps, with who asks: its giving the keyboard up, and its leaving the window.
  static func hook(_ kind: UITextField.Type) {
    guard hooked.insert(NSStringFromClass(kind)).inserted else { return }
    let stack = { Thread.callStackSymbols.dropFirst(2).prefix(34).map { "    " + $0.split(separator: " ", omittingEmptySubsequences: true).dropFirst(3).joined(separator: " ").prefix(130) }.joined(separator: "\n") }
    for name in ["resignFirstResponder", "becomeFirstResponder"] {
      let selector = NSSelectorFromString(name)
      guard let method = class_getInstanceMethod(kind, selector) else { continue }
      typealias Ask = @convention(c) (UITextField, Selector) -> Bool
      let old = unsafeBitCast(method_getImplementation(method), to: Ask.self)
      let block: @convention(block) (UITextField) -> Bool = { field in
        mark("\(field.accessibilityIdentifier ?? "field") asked to \(name)", stack())
        return old(field, selector)
      }
      class_replaceMethod(kind, selector, imp_implementationWithBlock(block), method_getTypeEncoding(method))
    }
    let selector = NSSelectorFromString("willMoveToWindow:")
    guard let method = class_getInstanceMethod(kind, selector) else { return }
    typealias Move = @convention(c) (UITextField, Selector, UIWindow?) -> Void
    let old = unsafeBitCast(method_getImplementation(method), to: Move.self)
    let block: @convention(block) (UITextField, UIWindow?) -> Void = { field, to in
      mark("\(field.accessibilityIdentifier ?? "field") \(to == nil ? "leaves" : "enters") the window", to == nil ? stack() : "")
      old(field, selector, to)
    }
    class_replaceMethod(kind, selector, imp_implementationWithBlock(block), method_getTypeEncoding(method))
  }

  static func focus(_ old: AppModel.Sheet?, _ new: AppModel.Sheet?, at step: AppModel.Sheet?) {
    say("FOCUS \(old?.rawValue ?? "none") to \(new?.rawValue ?? "none") at step \(step?.rawValue ?? "none") after \(Int(now() - lifted))")
  }
  static func asks(_ step: AppModel.Sheet) { say("ASKS \(step.rawValue) after \(Int(now() - lifted))") }

  // Where the page with the field stands, each time it has moved.
  static var page = "", keys = CGRect.zero
  static func pages() {
    NotificationCenter.default.addObserver(forName: UIResponder.keyboardWillChangeFrameNotification, object: nil, queue: nil) { told in
      let frame = told.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
      MainActor.assumeIsolated { keys = frame ?? .zero }
    }
    Task {
      while true {
        try? await Task.sleep(for: .milliseconds(16))
        guard let field = window.flatMap(holder(in:)), let scroll = sequence(first: field, next: \.superview).lazy.compactMap({ $0 as? UIScrollView }).first(where: { !($0 is UITextView) && $0.bounds.height > 100 }) else { continue }
        let top = { (view: UIView) in Int(view.convert(CGPoint.zero, to: nil).y) }
        let now = "PAGE \(field.accessibilityIdentifier ?? "field") at \(top(field)) offset \(Int(scroll.contentOffset.y)) of \(Int(scroll.contentSize.height)) in \(Int(scroll.bounds.height)) insets \(Int(scroll.adjustedContentInset.top)) \(Int(scroll.adjustedContentInset.bottom)) keyboard from \(Int(keys.minY))"
        if now != page { page = now; say(now + " after \(Int(KeyboardProbe.now() - lifted))") }
      }
    }
  }

  // MARK: The launch

  static weak var model: AppModel?

  static func prepare(_ model: AppModel, restored: Bool) async {
    guard let place else { return }
    self.model = model
    if !restored {
      let from = now()
      do { try await fill(model) } catch { say("FAILED \(error)") }
      say("FILLED in \(Int(now() - from)) ms")
    }
    meter(); watch()
    if ["ways", "behind"].contains(place) { pages() }
    Task {
      while window == nil { try? await Task.sleep(for: .milliseconds(20)) }
      let finger = Finger()
      finger.cancelsTouchesInView = false; finger.delaysTouchesBegan = false; finger.delaysTouchesEnded = false; finger.delegate = finger
      window?.addGestureRecognizer(finger)
      if place == "bare" { bare() }
      trace()
    }
    switch place {
    case "gym", "bare", "load": model.openRoom(.gym)
    case "roadmap", "ask", "step", "new", "details", "find": model.openRoom(.roadmap); follow(model, place)
    default:
      model.openRoom(.journal)
      if place == "band" { band(model) }
      if ["email", "code", "ways", "behind"].contains(place) { Task { try? await Task.sleep(for: .seconds(1)); model.keep() } }
    }
  }

  static var window: UIWindow? { UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first }

  // A field of UIKit's own over the room: nothing of ours answers its focus.
  static func bare() {
    guard let window else { return }
    let field = UITextField(frame: CGRect(x: 60, y: 300, width: 220, height: 44))
    field.borderStyle = .roundedRect; field.accessibilityIdentifier = "probe-bare"
    window.addSubview(field)
  }

  // Coach's chat about the roadmap holds the long conversation, and stands open to be read where its own field is measured.
  static func follow(_ model: AppModel, _ place: String) {
    guard ["roadmap", "ask"].contains(place) else { return }
    Task {
      while model.roadmap?.shown == nil || model.roadmap?.coach == nil { try? await Task.sleep(for: .milliseconds(50)) }
      guard let room = model.roadmap, let coach = room.coach, let tree = room.shown?.id.description, let runner = model.runtime?.roadmapRunner else { return }
      let about = RoadmapCoach.About(treeId: tree), chat = coach.chat(about: about)
      chat.thread = (try? runner.read(RoadmapDomain.CoachThread.scope) { try $0.repository(RoadmapDomain.CoachThread.self).all(in: .drawn).first?.id }) ?? nil
      say("THREAD \(chat.thread?.description ?? "none")")
      if place == "roadmap" { try? await Task.sleep(for: .milliseconds(500)); chat.opened = .read; room.go(to: .coach(about, on: nil)) }
    }
  }

  static func band(_ model: AppModel) {
    guard let runtime = model.runtime, let take = try? PlayedTake(PlayedTake.Script(board: "journal-talk-offline"), model: model, runtime: runtime) else { return say("no take") }
    model.journal.talk = take.driver
    Task { await take.play() }
  }

  // MARK: A full account, made up

  static func fill(_ model: AppModel) async throws {
    guard let runtime = model.runtime, let server = runtime.auth.fake else { throw AppFailure(message: "no model server") }
    if place != "fill-probe-out" { try await model.signIn(server.identity(email: "john.doe@example.com")) }
    model.journal.markInkShown(); model.keepDismissed = true; model.preferences.set(true, forKey: "keepDismissed")
    // Sent in small parts: the record of what was answered costs by the length of what waits.
    let send = { if model.account != nil { try await runtime.sendAll() } }
    let lines = ["I walked along the river in the morning and wrote down what I saw. ", "The baker had run out of rye, so I took the white loaf. ",
                 "John Doe called about the big task and we moved it to Friday. ", "It rained for an hour and then the light came back. ",
                 "I read two chapters before sleep. "]
    let prose = { (index: Int, parts: Int) in
      (0..<parts).map { part in (0..<3).map { lines[(index * 3 + part * 2 + $0) % lines.count] }.joined() }.joined(separator: "\n\n")
    }

    let few = value("fill") == "small"
    for offset in 0..<(few ? 3 : 365) {
      let day = model.journal.today.adding(days: -offset)
      let saved = try runtime.journalRunner(daysAgo: offset).run(SavePage(day: day, document: PageDocument(body: prose(offset, 3)), typedOver: PageDocument()))
      guard saved.refusal == nil else { throw AppFailure(message: "page \(offset) refused") }
      if offset % 50 == 49 { try await send() }
    }
    try await send()
    say("journal filled")
    if few { return model.refresh() }

    let gym = model.gym, exercises = SeedExercises.all.prefix(5), moment = try gym.runner.moment().now
    let day: Int64 = 86_400_000
    for (index, name) in ["Push A", "Pull A", "Legs", "Push B", "Pull B", "Full body"].enumerated() {
      var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: name,
                                     entries: exercises.map { RoutineEntry(exerciseId: $0.id, sets: Array(repeating: SetTarget(reps: 8, weightKg: 40 + Double(index) * 5), count: 3)) }))
      guard case .saved = gym.runner.save(&draft, SaveDraft<Routine, GymRefusal>.self) else { throw AppFailure(message: "routine refused") }
    }
    for index in 0..<300 {
      let start = Instant(ms: moment.ms - Int64(300 - index) * day)
      let sets = (0..<15).map { set in
        ImportedSet(id: gym.runner.mint(TrainingSet.self), exerciseId: exercises[exercises.startIndex + set / 3].id, weightKg: 40 + Double(index / 10) * 2.5, reps: 8,
                    completedAt: Instant(ms: start.ms + Int64(set + 1) * 180_000))
      }
      let saved = try gym.runner.run(ImportSession(id: gym.runner.mint(Session.self), startedAt: start, finishedAt: Instant(ms: start.ms + 3_000_000), sets: sets))
      guard saved.refusal == nil else { throw AppFailure(message: "workout \(index) refused") }
      if index % 10 == 9 { try await send() }
    }
    for offset in 0..<120 {
      var draft = Draft(new: WeighIn(day: try gym.runner.moment().today.adding(days: -offset), kg: 80 + Double(offset % 10) / 10))
      guard case .saved = gym.runner.save(&draft, SaveDraft<WeighIn, GymRefusal>.self) else { throw AppFailure(message: "weigh-in refused") }
    }
    let answer = { (turn: Int) in "**Answer \(turn).** " + prose(turn, 2) + "\n\n- First, the big task\n- Then, the small task\n\n" + prose(turn + 1, 1) }
    var talk: ID<GymDomain.CoachThread>?
    for turn in 1...20 {
      guard case .committed(let opened, _) = try gym.runner.run(GymDomain.OpenTurn(thread: talk, question: "Question \(turn) about the big task")),
            case .committed = try gym.runner.run(GymDomain.EndTurn(opened.coach, state: .completed, text: answer(turn))) else { throw AppFailure(message: "gym's turn refused") }
      talk = opened.thread
    }
    if let talk, let account = gym.account {
      var saved = CoachSaved(); saved.conversation = talk.description; saved.threadId = talk.description; saved.acceptedFirstMessage = true
      try gym.coachArchives.write(saved, account: account)
    }
    try await send()
    say("gym filled")

    let runner = runtime.roadmapRunner
    func roadmap(_ title: String, _ count: Int) throws -> CreateRoadmap.Result {
      let kinds = ["olive", "sky", "terracotta"]
      let steps = (0..<count).map { ImportedStep(key: "s\($0)", RoadmapStep.Changes(label: "Task \($0 + 1)", color: kinds[($0 / 7) % 3], description: prose($0, 2))) }
      let links = (0..<count).filter { $0 % 10 != 0 }.map { (from: "s\($0 - 1)", to: "s\($0)") }
      guard case .committed(let made, _) = try runner.runAct(CreateRoadmap(title: title, steps: ImportedSteps(steps: steps, links: links))) else { throw AppFailure(message: "\(title) refused") }
      return made
    }
    for index in 1...7 { _ = try roadmap("Small plan \(index)", 40); try await send() }
    let big = try roadmap("Big plan", 600)
    try await send()
    let marks = big.steps.enumerated().filter { $0.offset % 10 < 2 }.map { AnyActAction<RoadmapRefusal>(MarkStep.complete(tree: big.tree, step: $0.element.id)) }
    guard case .committed = try runner.runComposed(marks) else { throw AppFailure(message: "marks refused") }
    model.preferences.set(big.tree.description, forKey: RoadmapModel.lastOpen)
    var chat: ID<RoadmapDomain.CoachThread>?
    for turn in 1...20 {
      let question = "Question \(turn) about the big task"
      let open = chat.map { RoadmapDomain.OpenTurn(thread: $0, question: question) } ?? RoadmapDomain.OpenTurn(about: .init(treeId: big.tree.description), question: question)
      guard case .committed(let opened, _) = try runner.runAct(open),
            case .committed = try runner.runAct(RoadmapDomain.EndTurn(opened.coach, state: .completed, text: answer(turn))) else { throw AppFailure(message: "roadmap's turn refused") }
      chat = opened.thread
    }
    say("roadmap filled")
    try await send()
    model.refresh()
  }
}
#endif
