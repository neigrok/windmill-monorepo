import SwiftUI
import UIKit
import DomainKit
import JournalDomain
import WindmillPlatform

nonisolated struct JournalWritingLayout: Equatable { let body: String; let contentHeight: CGFloat }

// The journal room (Journal · iOS, Lighter): earlier pages above, today at the foot, Write in the bottom bar, echoes in their
// sheet. The room menu leaves while the person writes or a take runs, so only the words and their way out stand.
struct JournalScreen: View {
  @Bindable var model: JournalModel
  let app: AppModel
  // The empty page's caret on screen while the first run's note is mounted, which its arrow points at.
  @State var inkCaret: CGRect?
  @State var focused = false
  @State var writeRequest = 0
  @State var appendRequest = 0
  @State var editedBodyAtEnd: String?
  @State var inkMounted = false
  // Whether today's page is on the screen, where the empty canvas writes.
  @State var todayOnScreen = false
  @State var selection = PageSelection()
  @State var echoHighlight: JournalEchoDestination?
  @State var echoDestination: JournalEchoDestination?
  @State var echoReadyDestination: JournalEchoDestination?
  @State var echoNavigationAccount: String?
  @State var echoDetent = PresentationDetent.medium
  @State var echoSheetHeight: CGFloat = 0
  // The day the sheet last showed, so a closing sheet keeps its passages until it has gone.
  @State var echoSheetDay: String?
  // Where Talk stands on screen, which the lock rises above.
  @State var talkKey: CGRect = .zero
  @AccessibilityFocusState var echoFocus: String?
  @Environment(\.dynamicTypeSize) var typeSize
  @Environment(\.scenePhase) var scenePhase
  @Environment(\.accessibilityReduceMotion) var systemReduceMotion
  @Environment(\.accessibilityDifferentiateWithoutColor) var systemDifferentiates
  @Environment(\.openURL) var openURL
  @ScaledMetric(relativeTo: .body) var bodySize = JournalType.bodySize
  var reduceMotion: Bool { systemReduceMotion || model.runtime?.settings.board?.hasSuffix("-RM") == true }
  var differentiatesWithoutColor: Bool { systemDifferentiates || model.runtime?.settings.board?.contains("-DWC") == true }
  // What a compact account sheet covers at the foot of the canvas; today stands above it.
  static let compactSheetClearance: CGFloat = 406
  // While the first run's note stands, today stands this far above the bar, clear of Write (J.7).
  static let inkClearance: CGFloat = 120

  var body: some View {
    NavigationStack {
      journal
        .toolbar(model.compactAccountSheet ? .hidden : .visible, for: .navigationBar)
        .toolbar {
          if !wordsGoIn {
            ToolbarItem(placement: .topBarLeading) { RoomMenu(app: app) }
          }
        }.roomBar(.journal)
        .animation(reduceMotion ? .easeOut(duration: 0.2) : .default, value: wordsGoIn)
    }
    // The lock rises 10 pt above the bar's capsule over Talk while a hold is down (03T.21).
    .overlay {
      GeometryReader { screen in
        if let finger = model.finger, finger.press != .tap, talkKey != .zero {
          let origin = screen.frame(in: .global).origin
          TalkLock(finger: finger, still: reduceMotion)
            .position(x: talkKey.midX - origin.x, y: talkKey.minY - origin.y - 14 - TalkLock.height / 2)
            .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
        }
      }
      .animation(reduceMotion ? nil : .snappy(duration: 0.25), value: model.finger?.press)
    }
  }

  // The room menu steps aside for the keyboard and for a take, and comes back after each (J.2, J.3). The bar itself
  // stays, empty: hiding it would shorten the canvas's top inset, and the page would jump up by its height.
  var wordsGoIn: Bool { focused || model.talkLine != nil }

  var journal: some View {
    // Today is a read of the store's clock: the canvas takes it once per render, never once per page.
    let currentDay = model.today
    let echoAccess = JournalEchoAccess(account: app.account, today: currentDay.text,
      available: scenePhase == .active && model.runtime?.journalEngine.status.online == true &&
        !model.authPaused && !model.editorReadOnly && !model.readFailed)
    let echoesVisible = echoAccess.available && model.echoes.access == echoAccess
    return ScrollViewReader { scroll in
      let renderedBody = model.document.body
      ScrollView {
        VStack(alignment: .leading, spacing: 40) {
          ForEach(model.room?.days.filter { $0.day < currentDay } ?? [], id: \.day) { day in
            pastDay(day, today: currentDay, echoesVisible: echoesVisible)
          }
          today(echoesVisible: echoesVisible)
            .padding(.horizontal, 24).padding(.bottom, inkMounted ? Self.inkClearance : 24)
            .contentShape(Rectangle())
            .gesture(TapGesture().onEnded { if model.writable { appendRequest += 1 } }, including: focused ? .all : .subviews)
            .onScrollVisibilityChange(threshold: 0.01) { todayOnScreen = $0 }
            .id("journal-today")
        }.padding(.top, 50)
      }.accessibilityIdentifier("journal-canvas")
        .defaultScrollAnchor(model.compactAccountSheet ? .top : .bottom)
        .defaultScrollAnchor(.bottom, for: .alignment)
        .contentMargins(.bottom, model.compactAccountSheet ? Self.compactSheetClearance : echoesVisible && model.echoes.sheetDay != nil ? echoSheetHeight : 0, for: .scrollContent)
        .scrollDismissesKeyboard(.interactively)
        .onScrollGeometryChange(for: JournalWritingLayout.self) {
          JournalWritingLayout(body: renderedBody, contentHeight: $0.contentSize.height)
        } action: { _, layout in
          guard focused, editedBodyAtEnd == layout.body else { return }
          scroll.scrollTo("journal-today", anchor: .bottom)
          editedBodyAtEnd = nil
        }
        .background { JournalPalette.canvas.ignoresSafeArea() }
        .overlay { GeometryReader { geo in inkNotes(origin: geo.frame(in: .global).origin) } }
        .gesture(TapGesture().onEnded { writeOnTheCanvas() }, including: focused ? .subviews : .all)
        .simultaneousGesture(TapGesture().onEnded { withAnimation(.easeOut(duration: 0.2)) { model.canvasTapped() } })
        .task(id: echoDestination) {
          echoReadyDestination = nil
          guard let destination = echoDestination, validEchoDestination(destination) else { echoHighlight = nil; return }
          focused = false
          echoHighlight = destination
          if destination.text == nil { echoReadyDestination = destination }
        }.task(id: echoReadyDestination) {
          guard let destination = echoReadyDestination, validEchoDestination(destination) else { return }
          let anchor = destination.day == model.today.text ? "journal-today" : destination.text == nil ? "journal-day-\(destination.day)" : "journal-echo-passage"
          withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.35)) {
            scroll.scrollTo(anchor, anchor: destination.day == model.today.text ? .bottom : .center)
          } completion: {
            if echoDestination == destination && validEchoDestination(destination) { echoFocus = destination.day }
          }
          do { try await Task.sleep(for: .milliseconds(2600)) } catch { return }
          echoHighlight = nil
        }
        .modifier(JournalBar(model: model, talkKey: $talkKey, still: reduceMotion, tapOnly: typeSize.isAccessibilitySize,
                             write: { write(scroll) }))
        // The room's band above the bar (02.2P): a page that could not be deleted, or what Talk says when no take runs, with at
        // most one control (03T.32).
        // At accessibility sizes the bar's items keep their size, so the Talk line stands here at the text's size (03T.42).
        .reachBand {
          VStack(spacing: 0) {
            if typeSize.isAccessibilitySize, let talk = model.talk, let line = model.talkLine {
              TakeState(talk: talk, phase: line, still: reduceMotion, large: true)
                .padding(.horizontal, 20).padding(.vertical, 14).modifier(TalkLock.GlassPill())
            } else if model.deleteFailed {
              RoomTransient(message: Self.deleteFailure, room: .journal, actionTitle: String(localized: "Dismiss"), actionSymbol: "xmark",
                            actionIdentifier: "delete-failure-dismiss", action: model.dismissDeleteFailure, dismiss: model.dismissDeleteFailure,
                            type: .subheadline)
                .accessibilityIdentifier("delete-failure").modifier(BoundedBand(limit: Self.bandLimit))
            } else if let band = model.talkBand {
              RoomTransient(message: band.sentence, room: .journal, actionTitle: band.control.title,
                            actionSymbol: band.control == .dismiss ? "xmark" : nil, actionIdentifier: "talk-band-action",
                            action: { act(on: band.control) }, dismiss: model.dismissTalkBand, type: .subheadline, actionWeight: .semibold)
                .accessibilityIdentifier("talk-band").modifier(BoundedBand(limit: Self.bandLimit))
            }
          }.roomMotion(model.talkBand).roomMotion(model.deleteFailed)
        }
        .defaultScrollAnchor(model.talkHolds ? .bottom : nil, for: .sizeChanges)
        // The page whose count opened the sheet rises to stand above it, unless a passage holds the canvas.
        .onChange(of: echoSheetHeight) { _, height in
          guard height > 0, let day = model.echoes.sheetDay, model.echoes.hops.isEmpty else { return }
          withAnimation(reduceMotion ? nil : .easeOut(duration: 0.3)) {
            scroll.scrollTo(day == model.editorDay.text ? "journal-today" : "journal-day-\(day)", anchor: .bottom)
          }
        }
    }
      .onAppear { model.screenViewed("journal"); focused = model.editing; model.recordInvitations() }
      .onChange(of: focused) { _, value in
        if value { model.echoes.close(); selection.clear() }
        writeRequest += 1
        model.editing = value
        model.choose(value ? "write" : "done_writing", screen: "journal")
        if value { model.liftInk() } else { model.done() }
      }
      .onChange(of: model.editing) { _, value in if focused != value { focused = value } }
      // An account sheet takes the screen: the echo sheet steps aside first, since one presenter holds one sheet.
      .onChange(of: model.sheet) { _, sheet in writeRequest += 1; if sheet != nil { model.echoes.close(recorded: false) } }
      .onChange(of: model.editorReadOnly) { _, _ in writeRequest += 1 }
      .onDisappear { writeRequest += 1; model.echoes.suspend() }
      .onChange(of: model.echoBodies, initial: true) { _, bodies in model.echoes.updateBodies(bodies) }
      .onChange(of: model.echoes.destination) { _, destination in
        guard let destination else { return }
        echoNavigationAccount = app.account
        echoDestination = destination
      }
      .task(id: echoAccess) {
        model.echoes.activate(echoAccess)
        model.echoes.updateBodies(model.echoBodies)
        await model.echoes.poll()
      }
      .onChange(of: model.echoes.sheetDay) { _, day in if let day { echoSheetDay = day } }
      .sheet(isPresented: Binding(get: { echoesVisible && model.sheet == nil && model.echoes.sheetDay != nil }, set: { if !$0 { model.echoes.close() } })) {
        if let day = model.echoes.sheetDay ?? echoSheetDay {
          JournalEchoSheet(echoes: model.echoes, day: day, detent: $echoDetent).environment(\.dynamicTypeSize, typeSize)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { echoSheetHeight = $0 }
            .onAppear { app.roomSheetUp = true }.onDisappear { app.roomSheetUp = false }
        }
      }
      .task(id: model.inkVisible) {
        if model.inkVisible { inkMounted = true; return }
        try? await Task.sleep(for: .milliseconds(360))
        guard !Task.isCancelled else { return }
        inkMounted = false
      }
      .sensoryFeedback(.success, trigger: model.firstKept)
      .onChange(of: model.deleteFailed) { _, failed in if failed { AccessibilityNotification.Announcement(Self.deleteFailure).post() } }
      .modifier(TalkAnswers(model: model, signInClosed: app.sheet == nil))
      // Talk's ask once its press has lifted, or the journal's own about Echoes, blocking, as it opens (36b, 36c).
      .aiServicesAsk(model.aiAsk, services: model.aiServices) { ask, _ in model.aiAskAnswered(ask) }
  }

  static let deleteFailure = String(localized: "Couldn’t delete the page. Try again.")

  // The band's cap at accessibility sizes. What passes it still shows under iOS 26's bar; the bar before it covers that, the
  // band's one control first, so there the cap is higher by the bar.
  static var bandLimit: CGFloat {
    if #available(iOS 26.0, *) { return BoundedBand.limit }
    return BoundedBand.limit + 84
  }

  // A tap on the canvas outside the earlier pages (J.11): it lets go of words selected, or else writes on today while today
  // is on the screen, so a stray tap never throws a reader of earlier pages to the end.
  func writeOnTheCanvas() {
    if selection.clear() { return }
    if todayOnScreen && model.writable { focused = true }
  }

  // The band's one control: the dismiss, the App Store's page for an update, or Windmill's page in Settings.
  func act(on control: TalkBand.Control) {
    switch control {
    case .dismiss: model.dismissTalkBand()
    case .update:
      model.followTalkBand("update")
      openURL(AppSettings.updateDestination)
    case .openSettings:
      model.followTalkBand("settings")
      if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
    }
  }

  // The room's Write brings today into view, then opens the keyboard on it, unless something took the page meanwhile.
  func write(_ scroll: ScrollViewProxy) {
    guard model.writable else { return }
    model.dismissTalkBand()
    model.liftInk()
    writeRequest += 1
    let request = writeRequest
    if reduceMotion {
      scroll.scrollTo("journal-today", anchor: .bottom)
      focused = true
      return
    }
    withAnimation(.easeOut(duration: 0.48)) {
      scroll.scrollTo("journal-today", anchor: .bottom)
    } completion: {
      if writeRequest == request && model.writable { focused = true }
    }
  }

  // A day's date, with its echo count trailing while echoes stand and the day is not being written.
  func dateRow(_ day: LocalDay, echoesVisible: Bool, @ViewBuilder stamp: () -> some View) -> some View {
    HStack(spacing: 6) {
      stamp()
      if echoesVisible && !(focused && day == model.editorDay) {
        JournalEchoTab(echoes: model.echoes, day: day.text, writing: focused || model.sheet != nil) {
          focused = false; model.liftInk()
          if model.echoes.sheetDay != day.text { echoDetent = typeSize.isAccessibilitySize ? .large : .medium }
          model.echoes.toggle(day.text, expanded: typeSize.isAccessibilitySize)
        }.padding(.vertical, -11)
      }
    }.frame(minHeight: 22)
  }

  // A read-only earlier page: its date, which holds the page's menu, its echo count, and its words. A tap on it writes
  // nothing and lets go of words selected on another page.
  func pastDay(_ day: JournalRoom.Day, today: LocalDay, echoesVisible: Bool) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      dateRow(day.day, echoesVisible: echoesVisible) {
        JournalDateStamp(day: day.day).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading)
          .contentShape(Rectangle())
          .modifier(JournalPageMenu(model: model, page: day, today: today, still: reduceMotion))
          .accessibilityIdentifier("journal-date-\(day.day.text)")
          .padding(.vertical, -11)
      }
      pastBody(day.document.body, day: day.day.text, echoesVisible: echoesVisible)
    }.padding(.horizontal, 24).id("journal-day-\(day.day.text)")
      .contentShape(Rectangle())
      .onTapGesture { selection.clear(besides: day.day.text) }
      .accessibilityElement(children: .contain).accessibilityIdentifier("journal-day-\(day.day.text)")
  }

  func pastBody(_ body: String, day: String, echoesVisible: Bool) -> some View {
    let destination = echoHighlight?.day == day && echoNavigationAccount == app.account ? echoHighlight : nil
    let range = destination.flatMap { destination in
      destination.text.flatMap { JournalEchoMatch(day: day, text: $0, occurrenceHint: destination.occurrenceHint).range(in: body) }
    }
    return JournalBodyText(text: body, focused: .constant(false), fontSize: bodySize, editable: false,
      highlightedRange: echoesVisible && !model.echoes.hops.isEmpty ? range : nil, day: day, selection: selection)
      .accessibilityFocused($echoFocus, equals: day)
      .overlay(alignment: .topLeading) {
        if let range {
          GeometryReader { geo in
            VStack(spacing: 0) {
              Color.clear.frame(height: JournalBodyText.passageOffset(in: body, range: range, width: geo.size.width, fontSize: bodySize))
              Color.clear.frame(height: 1).id("journal-echo-passage")
                .onGeometryChange(for: Bool.self) { $0.size.height > 0 } action: { ready in
                  if ready, let destination, echoDestination == destination, validEchoDestination(destination) {
                    echoReadyDestination = destination
                  }
                }
              Spacer(minLength: 0)
            }
          }.id(destination?.id).allowsHitTesting(false).accessibilityHidden(true)
        }
      }
  }

  func validEchoDestination(_ destination: JournalEchoDestination) -> Bool {
    guard app.account != nil, echoNavigationAccount == app.account else { return false }
    if destination.day == model.today.text { return true }
    guard let body = model.echoBodies[destination.day] else { return false }
    return destination.text.map {
      JournalEchoMatch(day: destination.day, text: $0, occurrenceHint: destination.occurrenceHint).range(in: body) != nil
    } ?? true
  }

  @ViewBuilder func inkNotes(origin: CGPoint) -> some View {
    if inkMounted, let inkCaret {
      InkNotes(caret: inkCaret.offsetBy(dx: -origin.x, dy: -origin.y), visible: model.inkVisible && !focused && model.sheet == nil)
    }
  }

  // Today's page as the room draws it (`JournalModel.drawnToday`), its unsettled words dim while a take runs (03T.12, 03T.13).
  // While the scene is not active nothing fades and a fade under way ends, so the words it hides are gone before the system's
  // snapshot.
  func today(echoesVisible: Bool) -> some View {
    let page = model.drawnToday
    return VStack(alignment: .leading, spacing: 0) {
      dateRow(model.editorDay, echoesVisible: echoesVisible) {
        JournalDateStamp(day: model.editorDay).accessibilityIdentifier("journal-date").frame(maxWidth: .infinity, alignment: .leading)
      }.padding(.bottom, 12)
      ZStack(alignment: .topLeading) {
        JournalBodyText(text: page.text, focused: $focused, fontSize: bodySize,
                        editable: model.editorEditable, appendRequest: appendRequest,
                        inkVisible: inkMounted && model.inkVisible && !focused && model.sheet == nil,
                        didType: { model.type($0, over: $1) }, didEditAtEnd: { editedBodyAtEnd = $0 }, didCompose: { model.composing = $0 },
                        minimumLines: model.talkHolds ? 0 : 3, writingBar: true, unsettled: page.unsettled, savedText: page.saved,
                        underlinesUnsettled: differentiatesWithoutColor, settlesWithFade: !reduceMotion && model.sceneActive, litPassage: page.lit,
                        talkHolds: model.talkHolds, selection: selection)
          .accessibilityFocused($echoFocus, equals: model.today.text)
          .allowsHitTesting(focused || model.editorReadOnly || model.talkHolds)
        if page.text.isEmpty && !focused && !model.talkHolds {
          HStack(alignment: .top, spacing: 3) {
            Rectangle().fill(JournalPalette.lamp).frame(width: 1.5, height: bodySize * 1.4)
            if model.showPlaceholder {
              Text(JournalBodyText.placeholder).font(JournalType.body).lineSpacing(JournalType.lineSpacing).foregroundStyle(JournalPalette.inkFaint)
            }
          }.accessibilityHidden(true).allowsHitTesting(false)
        }
      }.onGeometryChange(for: CGRect?.self) { [inkMounted] in inkMounted ? $0.frame(in: .global) : nil } action: { inkCaret = $0 }
      if !focused && model.keepDue {
        HStack {
          Image(systemName: "iphone").font(.system(size: 14)); Text("Only on this phone").font(ShellType.meta); Spacer()
          Button("Keep it") { model.keep() }.font(ShellType.secondaryAction).buttonStyle(RoomSecondaryStyle()).tint(JournalPalette.lamp)
        }.foregroundStyle(JournalPalette.inkDim).padding(.top, 18)
      }
      // A refusal speaks under the words it concerns, in ink; a failed save offers Try again (Journal · iOS 01.5P).
      if let error = model.error {
        VStack(alignment: .leading, spacing: 0) {
          Label { Text(error).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "exclamationmark.icloud") }
            .font(.footnote).foregroundStyle(JournalPalette.ink)
          if model.dirty {
            Button("Try again") { model.choose("retry", screen: "journal"); model.save() }.buttonStyle(.borderless).foregroundStyle(JournalPalette.lamp).font(ShellType.secondaryAction)
              .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("journal-try-again")
          }
        }.padding(.top, 12)
      }
    }.frame(maxWidth: .infinity, alignment: .leading).foregroundStyle(JournalPalette.ink)
  }
}

// The room's bottom bar (03T.01–03T.17): the Talk line in the bar's row from the press until the last words have settled,
// apart from the trailing capsule, which holds Talk and Write, or Stop alone once a take goes on without the finger. iOS 18
// draws the classic bar, which gives an item no more width than it asks for: there the line asks for what the buttons leave.
// At accessibility sizes the line stands in the band's place and Talk takes a tap.
struct JournalBar: ViewModifier {
  let model: JournalModel
  @Binding var talkKey: CGRect
  let still: Bool
  let tapOnly: Bool
  let write: () -> Void
  @State private var width: CGFloat = 0

  func body(content: Content) -> some View {
    if #available(iOS 26, *) {
      content.toolbar {
        if let talk = model.talk, let line = model.talkLine, !tapOnly {
          ToolbarItem(placement: .bottomBar) {
            TakeState(talk: talk, phase: line, still: still, large: false)
              .padding(.horizontal, 12).frame(minWidth: 0, idealWidth: 1000, maxWidth: .infinity)
          }
          ToolbarSpacer(.fixed, placement: .bottomBar)
        } else {
          ToolbarSpacer(.flexible, placement: .bottomBar)
        }
        if model.stopShown {
          ToolbarItem(placement: .bottomBar) { TakeStop(stop: model.stopTalk) }
        } else {
          ToolbarItemGroup(placement: .bottomBar) { trailing }
        }
      }
    } else {
      let buttons = (model.stopShown ? 1 : 2) * RoomSpace.minimumTarget
      content.onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }.toolbar {
        ToolbarItemGroup(placement: .bottomBar) {
          if let talk = model.talk, let line = model.talkLine, !tapOnly {
            TakeState(talk: talk, phase: line, still: still, large: false).frame(width: max(0, width - buttons - 3 * RoomSpace.inset))
          }
          Spacer()
          if model.stopShown { TakeStop(stop: model.stopTalk) } else { trailing }
        }
      }
    }
  }

  @ViewBuilder var trailing: some View {
    if model.talk != nil {
      TalkKey(model: model, tapOnly: tapOnly) { talkKey = $0 }
    }
    Button(action: write) { Label("Write", systemImage: "square.and.pencil") }
      .labelStyle(.iconOnly).imageScale(.medium).disabled(!model.writable)
      .accessibilityHint("Opens the keyboard on today's page").accessibilityIdentifier("write-today")
  }
}
