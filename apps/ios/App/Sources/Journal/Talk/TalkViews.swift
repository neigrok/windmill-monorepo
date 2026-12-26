import SwiftUI
import JournalDomain

// Talk in the bar (03T.01): the stock slot's look, pressed at the touch (D-6). The finger is the room's: its touch presses,
// a hold raises the lock, its rise locks and its lift ends a hold; a touch the system takes is told on the next turn, so a
// lift that ends with it is heard first, and a key that leaves under the finger lifts it. A finger beside the glyph is on Talk
// too, and the glyph's own frame on screen places the lock above it. VoiceOver, Switch Control, Voice Control and a keyboard
// activate it as a tap. At accessibility sizes the bar's long press is the Large Content Viewer's, so Talk is a stock button
// and takes a tap alone (03T.42).
struct TalkKey: View {
  let model: JournalModel
  let tapOnly: Bool
  let placed: (CGRect) -> Void
  @GestureState private var down = false

  // What takes the finger. From iOS 26 on it is the place this bar gives an icon's key, for a larger one stretches the glass. Below,
  // it is a finger's full target and grows away from Write, which begins where the glyph ends.
  private var place: (side: CGFloat, glyph: Alignment) {
    if #available(iOS 26, *) { (RoomSpace.barKey, .center) } else { (RoomSpace.minimumTarget, .trailing) }
  }

  var body: some View {
    Group {
      if tapOnly {
        Button { model.pressTalk() } label: { Label("Talk", systemImage: "mic") }
      } else {
        Label("Talk", systemImage: "mic").foregroundStyle(RoomColors.barKey(enabled: model.talkPressable))
          .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { placed($0) }
          .frame(minWidth: place.side, minHeight: place.side, alignment: place.glyph).contentShape(Rectangle())
          .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .global)
            .updating($down) { _, down, _ in down = true }
            .onChanged { value in
              model.touchTalk()
              model.moveTalkFinger(rising: -value.translation.height)
            }
            .onEnded { _ in model.liftTalkFinger() })
          .onChange(of: down) { _, down in
            guard !down else { return }
            Task { @MainActor in model.talkFingerTaken() }
          }
          // Stop takes Talk's place under a hold that locks: the key's gesture goes with it, so its finger is let go here.
          .onDisappear { model.liftTalkFinger() }
          .accessibilityAddTraits(.isButton)
          .accessibilityAction { model.pressTalk() }
      }
    }
    .labelStyle(.iconOnly).imageScale(.medium).disabled(!model.talkPressable)
    .accessibilityHint("Writes what you say on today’s page.").accessibilityShowsLargeContentViewer()
    .accessibilityIdentifier("talk")
  }
}

// Stop, the bar's stock circle, for a take that goes on once the finger has lifted or locked (03T.12, 03T.25).
struct TakeStop: View {
  let stop: () -> Void

  var body: some View {
    Button(action: stop) { Label("Stop", systemImage: "stop.fill") }
      .labelStyle(.iconOnly)
      .accessibilityShowsLargeContentViewer().accessibilityIdentifier("talk-stop")
  }
}

// The Talk line (03T.11–03T.17): the take's state, from the press until the last words have settled. While the microphone
// is open, the lit mic, the level and the time since it opened, which ticks in its own timeline so nothing else redraws
// each second; while it is closed, the spinner alone, centred, large at the largest text. No state word is drawn (R-19):
// the state is VoiceOver's label and the time its value, read when the line takes focus.
struct TakeState: View {
  let talk: TalkDriver
  let phase: TakePhase
  let still: Bool
  let large: Bool
  @AccessibilityFocusState private var focused: Bool
  @State private var spoken = ""

  var body: some View {
    Group {
      if talk.microphoneOpen {
        HStack(spacing: 10) {
          Image(systemName: "mic.fill").foregroundStyle(phase == .bridging ? JournalPalette.inkDim : JournalPalette.lamp)
          TakeLevel(trace: talk.trace, bridging: phase == .bridging, still: still)
          TimelineView(.periodic(from: .now, by: 0.25)) { _ in
            if let time = time() {
              Text(time.shown).font(.body).monospacedDigit().foregroundStyle(JournalPalette.ink)
                .sensoryFeedback(trigger: time.left) { before, now in !before && now ? .impact(weight: .light) : nil }
            }
          }
        }
      } else {
        ProgressView().controlSize(large ? .large : .regular).frame(maxWidth: .infinity)
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(state)
    .accessibilityValue(Text(spoken))
    .accessibilityFocused($focused)
    .accessibilityIdentifier("talk-line")
    .onChange(of: focused, initial: true) { _, focused in if focused { spoken = time()?.spoken ?? "" } }
  }

  var state: Text {
    if talk.microphoneOpen { return Text("Listening") }
    return phase == .ending ? Text("Finishing…") : Text("Connecting…")
  }

  func time() -> TakeTime? {
    guard let since = talk.listeningSince, let mustEndBy = talk.mustEndBy else { return nil }
    return TakeTime(now: talk.now(), since: since, mustEndBy: mustEndBy)
  }
}

// The level (03T.12): what the microphone has just heard, drawn only from real frames, newest at the trailing edge, so a
// moving level is the proof that Talk listens. Each frame scrolls in over the tenth of a second it lasts. A bridge lays it
// flat in ink-dim, dots in place of bars; Reduce Motion holds it still.
struct TakeLevel: View {
  static let bar: CGFloat = 3
  static let step: CGFloat = 5
  static let tallest: CGFloat = 28

  let trace: TalkDriver.LevelTrace
  let bridging: Bool
  let still: Bool
  @State private var heardAt = Date.now

  var body: some View {
    TimelineView(.animation(minimumInterval: nil, paused: still || bridging)) { timeline in
      Canvas { context, size in
        let scrolled = still || bridging ? 0 : Self.step * (1 - min(1, timeline.date.timeIntervalSince(heardAt) / 0.1))
        let shown = trace.energies.suffix(Int(size.width / Self.step))
        for (age, energy) in shown.reversed().enumerated() {
          let height = bridging ? Self.bar : still ? Self.tallest / 2 : max(Self.bar, Self.tallest * Self.share(energy))
          let x = size.width - CGFloat(age + 1) * Self.step + scrolled
          let bar = CGRect(x: x, y: (size.height - height) / 2, width: Self.bar, height: height)
          context.fill(Path(roundedRect: bar, cornerRadius: Self.bar / 2),
                       with: .color(bridging ? JournalPalette.inkDim : JournalPalette.lamp))
        }
      }
    }
    .frame(height: Self.tallest).frame(maxWidth: .infinity)
    .clipped()
    .accessibilityHidden(true)
    .onChange(of: trace.heard) { heardAt = .now }
  }

  // A frame's energy as a share of the tallest bar: −60 dBFS draws none of it, −10 dBFS and louder all of it.
  static func share(_ energy: Int) -> Double {
    let decibels = 10 * log10(max(Double(energy), 1) / (32_767 * 32_767))
    return min(1, max(0, (decibels + 60) / 50))
  }
}

// The lock (03T.21–03T.25): a glass pill above Talk while a hold is down, its ring filling in the lamp as the finger rises,
// closed in the lamp once it locks. It takes no touch of its own and is hidden from VoiceOver, which is offered no lock.
struct TalkLock: View {
  static let height: CGFloat = 76

  let finger: TalkFinger
  let still: Bool

  var body: some View {
    let locked = finger.press == .lock
    VStack(spacing: 6) {
      Image(systemName: locked ? "lock.fill" : "lock.open")
        .contentTransition(still ? .identity : .symbolEffect(.replace))
        .foregroundStyle(locked ? JournalPalette.lamp : JournalPalette.ink)
        .frame(width: 32, height: 32)
        .background {
          Circle().trim(from: 0, to: finger.rise / TalkFinger.lockTravel)
            .stroke(JournalPalette.lamp, lineWidth: 2).rotationEffect(.degrees(-90))
        }
      Image(systemName: "chevron.compact.up").foregroundStyle(JournalPalette.inkDim)
    }
    .frame(width: 44, height: Self.height)
    .modifier(GlassPill())
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }

  // The system's glass in a capsule; iOS 18 draws the bar's material.
  struct GlassPill: ViewModifier {
    func body(content: Content) -> some View {
      if #available(iOS 26, *) {
        content.glassEffect(.regular, in: .capsule)
      } else {
        content.background(.regularMaterial, in: .capsule)
      }
    }
  }
}

// How the room answers Talk beyond what it draws: what the driver says a person feels; the answer said once it stands,
// which is only once the microphone has closed; Magic Tap; and a press again once Talk's sign-in door closes.
struct TalkAnswers: ViewModifier {
  let model: JournalModel
  let signInClosed: Bool

  func body(content: Content) -> some View {
    content
      .sensoryFeedback(trigger: model.talk?.felt) { _, felt in felt?.feel.feedback }
      .onChange(of: model.talkAnswer) { _, answer in
        guard let answer else { return }
        AccessibilityNotification.Announcement(answer.spoken).post()
      }
      .onChange(of: signInClosed) { _, closed in if closed { model.talkSignInEnded() } }
      .accessibilityAction(.magicTap) {
        if let line = model.talkLine, line != .ending { model.stopTalk() } else { model.pressTalk() }
      }
  }
}
