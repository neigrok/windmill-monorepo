import SwiftUI
import JournalDomain

// Stop in the bar's capsule while a take runs (03.13P, 03.14P, 03.19P): alone while connecting, then with the take's time,
// which ticks in its own timeline so nothing else redraws each second. VoiceOver reads the time when Stop takes focus.
struct TakeStop: View {
  let talk: TalkDriver
  let phase: TakePhase
  let stop: () -> Void
  @AccessibilityFocusState private var focused: Bool
  @State private var spoken = ""

  var body: some View {
    Button(action: stop) {
      if phase == .connecting {
        Label("Stop", systemImage: "stop.fill").labelStyle(.iconOnly)
      } else {
        TimelineView(.periodic(from: .now, by: 0.25)) { _ in
          let time = time()
          Label { Text(time?.shown ?? "").monospacedDigit() } icon: { Image(systemName: "stop.fill") }
            .labelStyle(.titleAndIcon)
            .sensoryFeedback(trigger: time?.left ?? false) { before, now in !before && now ? .impact(weight: .light) : nil }
        }
      }
    }
    .accessibilityLabel(Text("Stop"))
    .accessibilityValue(Text(spoken))
    .accessibilityFocused($focused)
    .accessibilityShowsLargeContentViewer()
    .accessibilityIdentifier("talk-stop")
    .onChange(of: focused, initial: true) { _, focused in if focused { spoken = time()?.spoken ?? "" } }
  }

  func time() -> TakeTime? {
    guard let pressedAt = talk.pressedAt, let mustEndBy = talk.mustEndBy else { return nil }
    return TakeTime(now: talk.now(), pressedAt: pressedAt, mustEndBy: mustEndBy)
  }
}

// The Talk line (03.13P–03.17P, 03.23P), one stock Label under today's words while a take runs: its icon is the state, the
// spinner while connecting and finishing and the level while listening; its title the state word over the disclosure.
struct TalkLine: View {
  let talk: TalkDriver
  let phase: TakePhase
  let still: Bool

  var body: some View {
    Label {
      VStack(alignment: .leading, spacing: 2) {
        Group {
          switch phase {
          case .connecting: Text("Connecting…")
          case .ending: Text("Finishing…")
          default: Text("Listening")
          }
        }.font(ShellType.subheadline).foregroundStyle(JournalPalette.ink)
        Text("Windmill keeps no audio. The service that writes it down keeps it for 30 days.")
          .font(ShellType.meta).foregroundStyle(JournalPalette.inkDim).fixedSize(horizontal: false, vertical: true)
      }
    } icon: {
      Group {
        if phase == .listening || phase == .bridging {
          TalkLevel(talk: talk, bridging: phase == .bridging, still: still)
        } else {
          ProgressView().controlSize(.small)
        }
      }.accessibilityHidden(true)
    }
    .accessibilityElement(children: .combine)
    .accessibilityIdentifier("talk-line")
  }
}

// The microphone's level as the stock waveform symbol's own variable value (03.14P): in the lamp while listening, ink-dim
// while a lost connection is bridged (03.23P), and held whole under Reduce Motion (03.16P). It alone redraws with each frame.
struct TalkLevel: View {
  let talk: TalkDriver
  let bridging: Bool
  let still: Bool

  var body: some View {
    Image(systemName: "waveform", variableValue: still ? nil : talk.level.map(Self.value))
      .foregroundStyle(bridging ? JournalPalette.inkDim : JournalPalette.lamp)
  }

  // A frame's energy as a share of the symbol: −60 dBFS draws none of it, −10 dBFS and louder all of it.
  static func value(_ energy: Int) -> Double {
    let decibels = 10 * log10(max(Double(energy), 1) / (32_767 * 32_767))
    return min(1, max(0, (decibels + 60) / 50))
  }
}

// How the room answers Talk beyond what it draws: the take's haptics, the microphone opening, its end by the person or by
// itself, and a refusal at the press, the check's or the door's before the microphone opened; the band's sentence said once
// it stands, which is only once the microphone has closed; Magic Tap; and a press again once Talk's sign-in door closes.
struct TalkAnswers: ViewModifier {
  let model: JournalModel
  let signInClosed: Bool

  func body(content: Content) -> some View {
    content
      .sensoryFeedback(trigger: model.talk?.phase) { before, now in before == .connecting && now == .listening ? .start : nil }
      .sensoryFeedback(trigger: model.talk?.ended) { _, ended in
        guard let ended else { return nil }
        if ended.end.cause == .person { return .stop }
        return ended.opened ? .warning : .error
      }
      .sensoryFeedback(trigger: model.talkAnswers) { _, _ in
        guard let refusal = model.talk?.refusal, refusal != .signedOut else { return nil }
        return .error
      }
      .onChange(of: model.talkBand) { _, band in
        guard let band else { return }
        AccessibilityNotification.Announcement(band.sentence).post()
      }
      .onChange(of: signInClosed) { _, closed in if closed { model.talkSignInEnded() } }
      .accessibilityAction(.magicTap) {
        guard let talk = model.talk else { return }
        if [.connecting, .listening, .bridging].contains(talk.phase) { model.stopTalk() } else { model.pressTalk() }
      }
  }
}
