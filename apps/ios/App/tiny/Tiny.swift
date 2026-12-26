import SwiftUI
import UIKit

// The sheet's bones alone: which way of asking for the keyboard always gets it.
enum Step: String, Identifiable, CaseIterable { case address, code, link; var id: String { rawValue } }
enum Trial: String, CaseIterable { case today, outer, around, inside, own, one, again, letsGo, letsGoLast }
extension Trial { var owns: Bool { [.own, .letsGo, .letsGoLast].contains(self) } }

@MainActor @Observable final class Trials {
  var step = Step.address
  var fading = false
  var shown = false
  var trial = Trial.outer
  var refuses = false
  var code = ""
  var email = "john.doe@example.com"
  var link = ""
  var working = false
  @ObservationIgnored var told: [String] = []
  @ObservationIgnored var from = 0.0
  func tell(_ word: String) { told.append("\(Int((CACurrentMediaTime() - from) * 1_000)) \(word)") }
}

struct SheetView: View {
  @Bindable var state: Trials
  @FocusState private var focused: Step?
  var trial: Trial { state.trial }
  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          switch trial {
          case .today: Fields(state: state, focused: $focused).page(state.step)
          case .outer, .around, .again: Pages(state: state, focused: $focused)
          case .inside: Inside(state: state)
          case .own, .letsGo, .letsGoLast: Pages(state: state, focused: $focused)
          case .one: One(state: state)
          }
        }.padding(.horizontal, 24).padding(.top, 130)
      }.defaultScrollAnchor(.bottom)
        .navigationTitle(Text(verbatim: "Sign in")).navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Back") {} } }
    }
    .overlay { Color.red.frame(width: 1, height: 1).opacity(state.fading ? 0.01 : 0.02) }
    .onChange(of: state.step, initial: true) { _, step in if [.today, .outer].contains(trial) { state.tell("asks \(step.rawValue)"); focused = step } }
    .onChange(of: focused) { old, new in state.tell("focus \(old?.rawValue ?? "none") to \(new?.rawValue ?? "none")") }
  }
}

struct Inside: View {
  let state: Trials
  @FocusState private var focused: Step?
  var body: some View {
    Pages(state: state, focused: $focused)
      .onChange(of: focused) { old, new in state.tell("focus \(old?.rawValue ?? "none") to \(new?.rawValue ?? "none")") }
  }
}

struct Pages: View {
  @Bindable var state: Trials
  let focused: FocusState<Step?>.Binding
  @State private var holder: Step?
  @State private var asked = 0
  var step: Step { state.step }
  var pages: [Step] { holder == step ? [step] : (state.trial == .letsGoLast ? [step, holder] : [holder, step]).compactMap { $0 } }
  var body: some View {
    ZStack(alignment: .topLeading) {
      ForEach(pages) { stands in
        Fields(state: state, focused: focused).page(stands).frame(height: stands == step ? nil : 0, alignment: .top).opacity(stands == step ? 1 : 0)
          .allowsHitTesting(stands == step).accessibilityHidden(stands != step)
          .onChange(of: stands == step, initial: true) { _, isNow in if isNow, [.around, .inside, .again].contains(state.trial) { state.tell("asks \(stands.rawValue)"); focused.wrappedValue = stands; asked = 1 } }
      }
    }
    // It asks again with each layout for as long as the field that was left holds the keyboard, eight times at most.
    .onChange(of: asked) { _, times in if state.trial == .again, times > 0, times < 8, holder != nil, holder != step { state.tell("asks again"); focused.wrappedValue = nil; focused.wrappedValue = step; asked = times + 1 } else { asked = 0 } }
    .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidEndEditingNotification)) { _ in state.tell("ends"); holder = nil }
    .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidBeginEditingNotification)) { _ in state.tell("begins"); holder = step }
  }
}

@MainActor struct Fields {
  let state: Trials
  let focused: FocusState<Step?>.Binding
  func text(_ step: Step) -> Binding<String> {
    switch step {
    case .code: Binding(get: { state.code }, set: { if !state.working, state.step == .code { state.code = String($0.prefix(6)) } })
    case .link: Binding(get: { state.link }, set: { if !state.working, state.step == .link { state.link = $0 } })
    case .address: Binding(get: { state.email }, set: { if !state.working, state.step == .address { state.email = $0 } })
    }
  }
  @ViewBuilder func page(_ step: Step) -> some View {
    VStack(alignment: .leading, spacing: 18) {
      Image(systemName: "envelope").font(.system(size: 25))
      Text(verbatim: step.rawValue).font(.title)
      if state.trial.owns { Own(state: state, stands: step) { field(step) } } else { field(step).focused(focused, equals: step) }
      Button { } label: { Text(verbatim: "Go on").frame(maxWidth: .infinity) }.buttonStyle(.borderedProminent).disabled(state.working)
      if step == .code { TimelineView(.periodic(from: .now, by: 1)) { context in Text(verbatim: "\(Int(context.date.timeIntervalSince1970))") } }
    }
  }
  @ViewBuilder func field(_ step: Step) -> some View {
    switch step {
    case .code: TextField("code", text: text(step)).keyboardType(.numberPad).textContentType(.oneTimeCode).disabled(state.refuses).padding(18)
    case .link: TextField("link", text: text(step)).textInputAutocapitalization(.never).autocorrectionDisabled().padding(18)
    case .address: TextField("address", text: text(step)).keyboardType(.emailAddress).textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled().padding(18)
    }
  }
}

struct Own<Field: View>: View {
  let state: Trials, stands: Step
  @ViewBuilder let field: () -> Field
  @FocusState private var writes: Bool
  var body: some View {
    field().focused($writes)
      .onChange(of: state.step == stands, initial: true) { _, isNow in
        if isNow { state.tell("asks \(stands.rawValue)"); writes = true }
        else if state.trial != .own { state.tell("\(stands.rawValue) lets go"); writes = false }
      }
      .onChange(of: writes) { _, new in state.tell("\(stands.rawValue) writes \(new)") }
  }
}

struct One: View {
  let state: Trials
  @FocusState private var writes: Bool
  @FocusState private var none: Step?
  var body: some View {
    let step = state.step
    TextField(step.rawValue, text: Fields(state: state, focused: $none).text(step)).keyboardType(step == .code ? .numberPad : step == .link ? .default : .emailAddress)
      .textContentType(step == .code ? .oneTimeCode : step == .link ? nil : .username).textInputAutocapitalization(.never).autocorrectionDisabled()
      .focused($writes).onAppear { writes = true }
  }
}

@main struct Tiny: App {
  @State private var state = Trials()
  var body: some Scene {
    WindowGroup {
      Color.gray.sheet(isPresented: $state.shown) { SheetView(state: state) }.task { await Driver(state).run() }
    }
  }
}

@MainActor final class Driver {
  let state: Trials
  var gone = 0
  init(_ state: Trials) { self.state = state }
  func fields() -> [UITextField] {
    func inside(_ view: UIView) -> [UITextField] { view.subviews.flatMap { ($0 as? UITextField).map { [$0] } ?? inside($0) } }
    return UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.flatMap(inside)
  }
  func writing() -> String { fields().first(where: \.isFirstResponder)?.placeholder ?? "nobody" }

  func run() async {
    setvbuf(stdout, nil, _IOLBF, 0)
    NotificationCenter.default.addObserver(forName: UIResponder.keyboardWillHideNotification, object: nil, queue: nil) { _ in MainActor.assumeIsolated { self.gone += 1 } }
    let rounds = Int(ProcessInfo.processInfo.environment["ROUNDS"] ?? "") ?? 6
    let asked = ProcessInfo.processInfo.environment["TRIALS"].map { $0.split(separator: ",").compactMap { Trial(rawValue: String($0)) } } ?? Trial.allCases
    for refuses in [false, true] {
      for trial in asked where !refuses || trial != .today && trial != .one {
        state.trial = trial; state.refuses = refuses; state.step = .address; state.shown = true
        for _ in 0..<500 where writing() != "address" { try? await Task.sleep(for: .milliseconds(10)) }
        try? await Task.sleep(for: .seconds(1.5))
        gone = 0
        var failed: [String: Int] = [:], left: [String: Int] = [:], sample = "", good = "", waits: [Int] = []
        for _ in 0..<(refuses ? 1 : rounds) {
          for to in refuses ? [Step.code] : [.code, .address, .code, .link, .address] {
            let way = "\(state.step.rawValue)-\(to.rawValue)", before = gone
            state.told = []; state.from = CACurrentMediaTime()
            withAnimation(.easeOut(duration: 0.4)) { state.fading.toggle() }
            try? await Task.sleep(for: .milliseconds(40))
            if way == "address-code" { state.working = true; try? await Task.sleep(for: .milliseconds(30)); state.code = ""; state.step = to; state.working = false } else { state.step = to }
            for _ in 0..<150 where writing() != to.rawValue { try? await Task.sleep(for: .milliseconds(10)) }
            waits.append(Int((CACurrentMediaTime() - state.from) * 1_000))
            if gone != before { left[way, default: 0] += 1 }
            if writing() != to.rawValue {
              failed[way, default: 0] += 1
              if sample.isEmpty { sample = "\(way) held by \(writing()) fields \(fields().compactMap(\.placeholder)): " + state.told.joined(separator: ", ") }
              if !refuses { fields().last?.becomeFirstResponder() }
            } else if way == "code-address", good.isEmpty { good = state.told.joined(separator: ", ") }
            try? await Task.sleep(for: .milliseconds(700))
          }
        }
        let told = { (all: [String: Int]) in all.isEmpty ? "never" : all.sorted { $0.key < $1.key }.map { "\($0.key) \($0.value)" }.joined(separator: " ") }
        print("TRIAL \(trial.rawValue)\(refuses ? " with a refusal" : "") passed over \(told(failed)) | keyboard gone \(told(left)) | slowest \(waits.max() ?? 0) ms | bad \(sample) | good \(good)")
        state.shown = false
        try? await Task.sleep(for: .seconds(1.5))
      }
    }
    print("TRIALS DONE"); fflush(stdout); exit(0)
  }
}
