import SwiftUI
import JournalDomain

// Stop in the bar's capsule while a take runs (03.13P, 03.14P, 03.19P): alone while connecting, then with the take's time,
// which ticks in its own timeline so nothing else redraws each second. The bottom bar draws a Label's icon alone whatever
// its style, so the timed Stop is the symbol and the time side by side. VoiceOver reads the time when Stop takes focus.
struct TakeStop: View {
  let talk: TalkDriver
  let phase: TakePhase
  let stop: () -> Void
  @AccessibilityFocusState private var focused: Bool
  @State private var spoken = ""

  var body: some View {
    TimelineView(.periodic(from: .now, by: 0.25)) { _ in
      if let time = phase == .connecting ? nil : time() {
        Button(action: stop) {
          HStack(spacing: RoomSpace.related) {
            Image(systemName: "stop.fill")
            Text(time.shown).monospacedDigit()
          }
        }
        .modifier(StopAccessibility(spoken: spoken, focused: $focused))
        .sensoryFeedback(trigger: time.left) { before, now in !before && now ? .impact(weight: .light) : nil }
      } else {
        Button(action: stop) { Label("Stop", systemImage: "stop.fill") }
          .labelStyle(.iconOnly)
          .modifier(StopAccessibility(spoken: spoken, focused: $focused))
      }
    }
    .onChange(of: focused, initial: true) { _, focused in if focused { spoken = time()?.spoken ?? "" } }
  }

  func time() -> TakeTime? {
    guard let pressedAt = talk.pressedAt, let mustEndBy = talk.mustEndBy else { return nil }
    return TakeTime(now: talk.now(), pressedAt: pressedAt, mustEndBy: mustEndBy)
  }

  // Stop to VoiceOver and the Large Content Viewer, the time it read when Stop took focus as its value.
  struct StopAccessibility: ViewModifier {
    let spoken: String
    let focused: AccessibilityFocusState<Bool>.Binding

    func body(content: Content) -> some View {
      content.accessibilityLabel(Text("Stop")).accessibilityValue(Text(spoken)).accessibilityFocused(focused)
        .accessibilityShowsLargeContentViewer().accessibilityIdentifier("talk-stop")
    }
  }
}

// The Talk line (03.13P–03.17P, 03.23P), one stock Label under today's words while a take runs: its icon is the state, the
// spinner while connecting and finishing and the level while listening, in a column of one width so the title stands at
// one place whichever is drawn; its title the state word over the disclosure.
struct TalkLine: View {
  let talk: TalkDriver
  let phase: TakePhase
  let still: Bool
  @ScaledMetric(relativeTo: .subheadline) private var iconWidth: CGFloat = 20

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
      }.frame(width: iconWidth).accessibilityHidden(true)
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
      .accessibilityAction(.magicTap) { if model.takeUnderStop != nil { model.stopTalk() } else { model.pressTalk() } }
  }
}
