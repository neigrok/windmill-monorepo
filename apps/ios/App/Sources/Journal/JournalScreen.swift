import SwiftUI
import UIKit
import DomainKit
import JournalDomain
import WindmillPlatform

// The journal room (Journal · iOS, Lighter): earlier pages above, today at the foot, Write in the bottom bar, echoes in their
// sheet. The room menu leaves while the person writes or a take runs, so only the words and their way out stand.
struct JournalScreen: View {
  @Bindable var model: JournalModel
  let app: AppModel
  // The empty page's caret on screen while the first run's note stands, which its arrow points at.
  @State var inkCaret: CGRect?
  @State var focused = false
  @State var writeRequest = 0
  @State var appendRequest = 0
  // Whether the first run's note stood on this page until the writing that goes on.
  @State var noteStood = false
  // Whether today's page is on the screen, where the empty canvas writes.
  @State var todayOnScreen = false
  @State var selection = PageSelection()
  @State var echoHighlight: JournalEchoDestination?
  @State var echoDestination: JournalEchoDestination?
  // The destination whose passage its page has laid out, or whose whole page is the place to go.
  @State var echoLaidOut: JournalEchoDestination?
  @State var mountedPages: Set<String> = []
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
  @Environment(\.openURL) var openURL
  var reduceMotion: Bool { systemReduceMotion || model.runtime?.settings.board?.hasSuffix("-RM") == true }
  // What a compact account sheet covers at the foot of the canvas; today stands above it.
  static let compactSheetClearance: CGFloat = 406
  // While the first run's note stands, today stands this far above the bar, clear of Write (J.7).
  static let inkClearance: CGFloat = 120
  static let pageSpacing: CGFloat = 40

  var body: some View {
    NavigationStack {
      journal
        .toolbar(model.compactAccountSheet ? .hidden : .visible, for: .navigationBar)
        .toolbar {
          if !wordsGoIn {
            ToolbarItem(placement: .topBarLeading) { RoomMenu(app: app) }
          }
        }.roomBar(.journal)
        // What the keyboard's coming takes away goes at once: a fade beside it can stop the app for good (`AccountSheet`).
        .animation(focused ? nil : reduceMotion ? .easeOut(duration: 0.2) : .default, value: wordsGoIn)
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
    // The canvas's day is the one being written, which the model turns: the store's clock is a read, and a render makes none.
    let currentDay = model.editorDay
    let echoAccess = JournalEchoAccess(account: app.account, today: currentDay.text,
      available: scenePhase == .active && model.runtime?.journalEngine.status.online == true &&
        !model.authPaused && !model.editorReadOnly && !model.readFailed)
    let echoesVisible = echoAccess.available && model.echoes.access == echoAccess
    return ScrollViewReader { scroll in
      ScrollView {
        VStack(alignment: .leading, spacing: Self.pageSpacing) {
          EarlierPages(model: model, echoesVisible: echoesVisible, destination: echoNavigationAccount == app.account ? echoHighlight : nil,
                       still: reduceMotion, selection: selection, mounted: $mountedPages, laidOut: $echoLaidOut, echoDetent: $echoDetent, echoFocus: $echoFocus)
          TodayPage(model: model, echoesVisible: echoesVisible, noteStands: noteStands, still: reduceMotion, selection: selection,
                    appendRequest: appendRequest, scroll: scroll, focused: $focused, inkCaret: $inkCaret, echoDetent: $echoDetent, echoFocus: $echoFocus)
            .padding(.horizontal, 24).padding(.bottom, noteRoom ? Self.inkClearance : 24)
            .contentShape(Rectangle())
            .gesture(TapGesture().onEnded { if model.writable { appendRequest += 1 } }, including: focused ? .all : .subviews)
            // Any of the page, and no share of its height: a page can grow to a hundred screens.
            .onGeometryChange(for: Bool.self) { page in
              page.bounds(of: .scrollView)?.intersects(CGRect(origin: .zero, size: page.size)) == true
            } action: { todayOnScreen = $0 }
            .id(Self.today)
        }.padding(.top, 50)
      }.accessibilityIdentifier("journal-canvas")
        .defaultScrollAnchor(model.compactAccountSheet ? .top : .bottom)
        .defaultScrollAnchor(.bottom, for: .alignment)
        .contentMargins(.bottom, model.compactAccountSheet ? Self.compactSheetClearance : echoesVisible && model.echoes.sheetDay != nil ? echoSheetHeight : 0, for: .scrollContent)
        .scrollDismissesKeyboard(.interactively)
        .background { JournalPalette.canvas.ignoresSafeArea() }
        .overlay { GeometryReader { geo in inkNotes(origin: geo.frame(in: .global).origin) } }
        .gesture(TapGesture().onEnded { writeOnTheCanvas() }, including: focused ? .subviews : .all)
        .simultaneousGesture(TapGesture().onEnded { model.canvasTapped(writes: tapWrites) })
        .task(id: echoDestination) {
          echoLaidOut = nil
          guard let destination = echoDestination, validEchoDestination(destination) else { echoHighlight = nil; return }
          focused = false
          echoHighlight = destination
          // A mounted page lays out its passage at once, and the way leads straight there; another is brought in first.
          if destination.text == nil {
            echoLaidOut = destination
          } else if !mountedPages.contains(destination.day) {
            bring(Self.place(of: destination.day), to: .center, by: scroll, .easeInOut(duration: 0.35))
          }
        }.task(id: echoLaidOut) {
          guard let destination = echoLaidOut, destination == echoDestination, validEchoDestination(destination) else { return }
          let isToday = destination.day == currentDay.text
          let place = isToday ? Self.today : destination.text == nil ? Self.place(of: destination.day) : EarlierPage.passagePlace
          bring(place, to: isToday ? .bottom : .center, by: scroll, .easeInOut(duration: 0.35)) {
            if echoDestination == destination && validEchoDestination(destination) { echoFocus = destination.day }
          }
          do { try await Task.sleep(for: .milliseconds(2600)) } catch { return }
          echoHighlight = nil
        }
        .modifier(JournalBar(model: model, talkKey: $talkKey, still: reduceMotion, tapOnly: typeSize.isAccessibilitySize, writing: focused,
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
          bring(day == model.editorDay.text ? Self.today : Self.place(of: day), to: .bottom, by: scroll, .easeOut(duration: 0.3))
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
      .onChange(of: model.echoes.destination) { _, destination in
        guard let destination else { return }
        echoNavigationAccount = app.account
        echoDestination = destination
      }
      .task(id: echoAccess) {
        model.echoes.activate(echoAccess)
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
      .onChange(of: noteStands, initial: true) { _, stands in if stands { noteStood = true } }
      .onChange(of: noteRoom) { _, keeps in if !keeps { noteStood = false } }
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
    if tapWrites { focused = true }
  }

  var tapWrites: Bool { todayOnScreen && model.writable }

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
    writeRequest += 1
    let request = writeRequest
    bring(Self.today, to: .bottom, by: scroll, .easeOut(duration: 0.48)) {
      if writeRequest == request && model.writable { focused = true }
    }
  }

  static let today = "journal-today"
  static func place(of day: String) -> String { "journal-day-\(day)" }

  // The one road to a place on the canvas. A page far from the screen is not mounted, but it has its place among the others, so
  // the way to it mounts it; what stands inside it, as a passage does, has a place only from then on.
  func bring(_ place: String, to edge: UnitPoint, by scroll: ScrollViewProxy, _ motion: Animation, then arrived: @escaping () -> Void = {}) {
    withAnimation(reduceMotion ? nil : motion) { scroll.scrollTo(place, anchor: edge) } completion: { arrived() }
  }

  func validEchoDestination(_ destination: JournalEchoDestination) -> Bool {
    guard app.account != nil, echoNavigationAccount == app.account else { return false }
    if destination.day == model.editorDay.text { return true }
    guard let body = model.echoBodies[destination.day] else { return false }
    return destination.text.map {
      JournalEchoMatch(day: destination.day, text: $0, occurrenceHint: destination.occurrenceHint).range(in: body) != nil
    } ?? true
  }

  var noteStands: Bool { model.inkVisible && !focused && model.sheet == nil }
  // The page keeps the note's room until the writing that lifted the note ends, so the keyboard alone moves it.
  var noteRoom: Bool { noteStood && (model.inkVisible || focused) }

  @ViewBuilder func inkNotes(origin: CGPoint) -> some View {
    if noteStands, let inkCaret { InkNotes(caret: inkCaret.offsetBy(dx: -origin.x, dy: -origin.y)) }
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
  let writing: Bool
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
          if model.talk != nil {
            ToolbarItem(placement: .bottomBar) { talkButton }
          }
          // The glass of a pressed button still settles as the keyboard comes, and a launch's first keyboard can stop the app
          // for good over it: Write goes as writing begins. Its place stays, so the bar and the page keep theirs, and Talk is
          // the same item, so a hold on it goes on as its take ends the writing.
          if writing {
            ToolbarItem(placement: .bottomBar) { writeButton.hidden() }.sharedBackgroundVisibility(.hidden)
          } else {
            ToolbarItem(placement: .bottomBar) { writeButton }
          }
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
          if model.stopShown {
            TakeStop(stop: model.stopTalk)
          } else {
            if model.talk != nil { talkButton }
            writeButton
          }
        }
      }
    }
  }

  var talkButton: some View { TalkKey(model: model, tapOnly: tapOnly) { talkKey = $0 } }

  var writeButton: some View {
    Button(action: write) { Label("Write", systemImage: "square.and.pencil") }
      .labelStyle(.iconOnly).imageScale(.medium).disabled(!model.writable)
      .accessibilityHint("Opens the keyboard on today's page").accessibilityIdentifier("write-today")
  }
}
