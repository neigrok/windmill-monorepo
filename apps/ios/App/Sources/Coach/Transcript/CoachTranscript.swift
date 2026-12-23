import SwiftUI
import UIKit

// A row of a conversation: its words are drawn here, one way in both rooms, and a piece, such as a card, by the room.
nonisolated enum TranscriptRow<Piece: Equatable & Identifiable & Sendable>: Equatable, Identifiable where Piece.ID == String {
  case question(id: String, text: String)
  case answer(id: String, text: String, growing: Bool, links: AnswerLinks)
  case footer(id: String, AnswerFooter.State)
  // What came with the question under it: its time, its photo.
  case lead(Piece)
  case piece(Piece)

  var id: String {
    switch self {
    case .question(let id, _), .answer(let id, _, _, _), .footer(let id, _): id
    case .lead(let piece), .piece(let piece): piece.id
    }
  }

  // The words of an answer still coming, whose next ones may wait for the batch.
  var isGrowingAnswer: Bool {
    switch self {
    case .answer(_, _, let growing, _): growing
    case .question, .footer, .lead, .piece: false
    }
  }

  // The row as drawn: a growing answer takes the words that came ahead of its record, and one with no words is no row.
  func drawn(_ live: LiveAnswer?) -> TranscriptRow? {
    guard case .answer(let id, let recorded, let growing, let links) = self else { return self }
    let text = growing && live?.row == id ? live?.text ?? recorded : recorded
    return text.isEmpty ? nil : .answer(id: id, text: text, growing: growing, links: links)
  }

  func gap(below previous: TranscriptRow?) -> CGFloat {
    switch (previous, self) {
    case (nil, _), (.answer, .footer): 0
    case (.lead, .question), (.lead, .lead), (.question, .question): RoomSpace.small
    case (.question, _), (.lead, _), (_, .question), (_, .lead): TranscriptSpace.band
    case (.answer, _), (.footer, _), (.piece, _): TranscriptSpace.paragraph
    }
  }
}

// What a room has on screen. It says which conversation this is and which question just left, so the list guesses neither.
nonisolated struct TranscriptContent<Piece: Equatable & Identifiable & Sendable>: Equatable where Piece.ID == String {
  let conversation: String
  // The row of the question on its way or being answered: new, it flies from the composer to its place.
  let asked: String?
  let rows: [TranscriptRow<Piece>]

  func drawn(_ live: LiveAnswer?) -> TranscriptContent {
    TranscriptContent(conversation: conversation, asked: asked, rows: rows.compactMap { $0.drawn(live) })
  }

  // Whether only the words of answers still coming differ.
  func differsInWords(from other: TranscriptContent) -> Bool {
    conversation == other.conversation && asked == other.asked && rows.map(\.id) == other.rows.map(\.id)
      && zip(rows, other.rows).allSatisfy { $0 == $1 || $0.isGrowingAnswer && $1.isGrowingAnswer }
  }
}

// The words of the running answer as they come, and the row they belong to.
nonisolated struct LiveAnswer: Equatable, Sendable {
  let row: String
  let text: String
}

// What the room asks of its transcript, whether the reader left the end, and what they opened in its rows.
@Observable final class TranscriptReader {
  fileprivate(set) var showsJump = false
  // Kept here since a row's cell, and any state in it, goes as the row leaves the screen.
  var opened: Set<String> = []
  @ObservationIgnored fileprivate weak var list: (any TranscriptJumping)?
  // A row to show from its head, once the conversation holds it.
  @ObservationIgnored fileprivate var revealing: String?

  func jumpToLatest() { list?.jumpToLatest() }

  func reveal(_ row: String) {
    revealing = row
    list?.revealAsked()
  }
}

protocol TranscriptJumping: AnyObject {
  func jumpToLatest()
  func revealAsked()
}

// All a row takes from its room: the rest of its environment is its cell's own, since a copied one hides it from VoiceOver.
struct TranscriptSetting: Equatable {
  let typeSize: DynamicTypeSize
  let appearance: ColorScheme
  let phase: ScenePhase
  let locale: Locale
  let scale: CGFloat

  func keepsHeights(from other: TranscriptSetting) -> Bool { typeSize == other.typeSize && locale == other.locale }
}

// A conversation: its rows, and Jump to latest while the reader is away from the end.
struct CoachTranscript<Piece: Equatable & Identifiable & Sendable, PieceView: View>: View where Piece.ID == String {
  let content: TranscriptContent<Piece>
  let style: TranscriptStyle
  let reader: TranscriptReader
  // Read here and not in the room, so each word that comes draws the transcript again and nothing around it.
  let live: () -> LiveAnswer?
  // Opens what the answer over this footer read.
  let openReceipt: (_ footer: String) -> Void
  // Opens a link in an answer; the system does without one.
  var openLink: (URL) -> OpenURLAction.Result = { _ in .systemAction }
  @ViewBuilder let piece: (Piece) -> PieceView
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.colorScheme) private var appearance
  @Environment(\.scenePhase) private var phase
  @Environment(\.locale) private var locale
  @Environment(\.displayScale) private var scale

  var body: some View {
    let content = content.drawn(live())
    let setting = TranscriptSetting(typeSize: typeSize, appearance: appearance, phase: phase, locale: locale, scale: scale)
    let doors = TranscriptDoors(openReceipt: openReceipt, openLink: openLink)
    GeometryReader { room in
      TranscriptList(content: content, style: style, reader: reader, setting: setting, reducesMotion: reduceMotion, foot: room.safeAreaInsets.bottom, doors: doors) {
        AnyView(piece($0))
      }.ignoresSafeArea()
    }
      .overlay(alignment: .bottomTrailing) {
        if reader.showsJump {
          Button("Jump to latest", systemImage: "arrow.down") { reader.jumpToLatest() }.labelStyle(.iconOnly).font(.subheadline.weight(.semibold))
            .foregroundStyle(style.room.ink).buttonStyle(RoomSeatStyle(diameter: 34)).padding(.trailing, RoomSpace.inset).padding(.bottom, RoomSpace.related)
            .transition(reduceMotion ? .opacity : .scale(scale: 0.5).combined(with: .opacity)).accessibilityIdentifier("\(style.identifier)-jump-to-latest")
        }
      }.roomMotion(reader.showsJump)
  }
}

// What a row's own controls open, as the room answers now.
struct TranscriptDoors {
  let openReceipt: (_ footer: String) -> Void
  let openLink: (URL) -> OpenURLAction.Result
}

struct TranscriptList<Piece: Equatable & Identifiable & Sendable>: UIViewControllerRepresentable where Piece.ID == String {
  let content: TranscriptContent<Piece>
  let style: TranscriptStyle
  let reader: TranscriptReader
  let setting: TranscriptSetting
  let reducesMotion: Bool
  // What stands over the list's end: the composer, and the keyboard under it.
  let foot: CGFloat
  let doors: TranscriptDoors
  let piece: (Piece) -> AnyView

  func makeUIViewController(context: Context) -> TranscriptController<Piece> {
    TranscriptController(style: style, reader: reader, setting: setting, doors: doors, piece: piece)
  }

  func updateUIViewController(_ controller: TranscriptController<Piece>, context: Context) {
    controller.doors = doors
    controller.piece = piece
    controller.reducesMotion = reducesMotion
    controller.show(content, in: setting)
    if controller.foot != foot { context.animate { controller.foot = foot } }
  }
}

// VoiceOver turns a page with no finger on the list, so the list says when it does.
final class PagedList: UICollectionView {
  var pageTurning: () -> Void = {}

  override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
    pageTurning()
    return super.accessibilityScroll(direction)
  }
}

// Shows the list down to the composer and fades it out beneath. It keeps its size and only moves, so it moves as the composer does.
final class FootMask: UIView {
  static let reach: CGFloat = 56

  override class var layerClass: AnyClass { CAGradientLayer.self }

  func cover(_ size: CGSize, foot: CGFloat) {
    guard size.height > 0, let fade = layer as? CAGradientLayer else { return }
    frame = CGRect(x: 0, y: -max(0, foot - Self.reach), width: size.width, height: size.height)
    fade.colors = MaskPalette.softEdge
    fade.locations = [0, NSNumber(value: Double(1 - Self.reach / size.height)), 1]
  }
}

// The list draws words in batches, eases each row open, and keeps a reader at the end there and any other where they read.
final class TranscriptController<Piece: Equatable & Identifiable & Sendable>: UIViewController, UICollectionViewDelegate, TranscriptJumping
where Piece.ID == String {
  static var batch: TimeInterval { 0.075 }

  private let style: TranscriptStyle
  private let reader: TranscriptReader
  var doors: TranscriptDoors
  var reducesMotion = false
  var piece: (Piece) -> AnyView

  private let layout: TranscriptLayout
  private lazy var list = PagedList(frame: .zero, collectionViewLayout: layout)
  private lazy var source = UICollectionViewDiffableDataSource<Int, String>(collectionView: list) { [weak self] list, path, id in
    let cell = list.dequeueReusableCell(withReuseIdentifier: "row", for: path)
    if let self, let cell = cell as? TranscriptCell { seat(id, in: cell) }
    return cell
  }
  private let sizer = TranscriptCell()
  private let footMask = FootMask()

  private var content = TranscriptContent<Piece>(conversation: "", asked: nil, rows: [])
  private var rows: [TranscriptRow<Piece>] { content.rows }
  private var answers: [String: StreamedAnswer] = [:]
  private var setting: TranscriptSetting
  private var waiting: TranscriptContent<Piece>?
  private var shownAt: TimeInterval = 0

  private var place = ReaderPlace()
  private var glide: JumpGlide?
  private var flight: SendFlight?
  private var link: CADisplayLink?
  private var width: CGFloat = 0
  var foot: CGFloat = 0 {
    didSet { fitFoot() }
  }
  // How much of the list's end the composer and the keyboard, or the screen's own edge, cover now.
  private var covered: CGFloat = 0
  private var heldRoom = HeldRoom()
  // Text came while a finger held a following reader, who is glided to the end once it lifts.
  private var fellBehind = false

  init(style: TranscriptStyle, reader: TranscriptReader, setting: TranscriptSetting, doors: TranscriptDoors, piece: @escaping (Piece) -> AnyView) {
    self.style = style
    self.reader = reader
    self.setting = setting
    self.doors = doors
    self.piece = piece
    layout = TranscriptLayout(stack: RowStack(margin: 12, scale: setting.scale))
    super.init(nibName: nil, bundle: nil)
    reader.list = self
    showJump()
  }

  @available(*, unavailable) required init?(coder: NSCoder) { fatalError("A transcript is made in code") }

  override func viewDidLoad() {
    super.viewDidLoad()
    list.register(TranscriptCell.self, forCellWithReuseIdentifier: "row")
    list.accessibilityIdentifier = "\(style.identifier)-transcript"
    list.backgroundColor = .clear
    list.alwaysBounceVertical = true
    list.keyboardDismissMode = .onDrag
    list.selfSizingInvalidation = .disabled
    list.allowsSelection = false
    list.delegate = self
    list.pageTurning = { [weak self] in self?.leaveEnd() }
    list.frame = view.bounds
    list.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    view.addSubview(list)
    view.mask = footMask

    // A tap on the conversation puts the keyboard away, and still reaches what it landed on.
    let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
    tap.cancelsTouchesInView = false
    list.addGestureRecognizer(tap)

    NotificationCenter.default.addObserver(self, selector: #selector(focused), name: UIAccessibility.elementFocusedNotification, object: nil)
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    footMask.cover(view.bounds.size, foot: foot)

    if list.bounds.width != width {
      width = list.bounds.width
      remeasure()
      revealAsked()
    }

    settleOnEnd()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    fitFoot()
  }

  override func viewDidDisappear(_ animated: Bool) {
    super.viewDidDisappear(animated)
    land()
  }

  // MARK: Rows

  // Words alone wait for the batch; anything else is shown at once, with the words that waited.
  func show(_ content: TranscriptContent<Piece>, in setting: TranscriptSetting) {
    let before = self.setting
    self.setting = setting

    let wait = shownAt + Self.batch - CACurrentMediaTime()
    guard content.differsInWords(from: self.content), setting == before, wait > 0 else {
      commit(content)
      if !setting.keepsHeights(from: before) { remeasure() } else if setting != before { redraw() }
      return
    }

    let isScheduled = waiting != nil
    waiting = content
    guard !isScheduled else { return }

    Task { [weak self] in
      try? await Task.sleep(for: .seconds(wait))
      guard let self, let waiting else { return }
      commit(waiting)
    }
  }

  private func commit(_ content: TranscriptContent<Piece>) {
    waiting = nil
    guard content != self.content else { return }

    let known = Dictionary(uniqueKeysWithValues: self.rows.enumerated().map { ($0.element.id, $0.element.gap(below: $0.offset == 0 ? nil : self.rows[$0.offset - 1])) })
    let before = Dictionary(uniqueKeysWithValues: self.rows.map { ($0.id, $0) })

    // A conversation opened is shown at its end at once; what comes to the one on screen, or a first question to an empty one, is eased.
    let sent = content.asked == self.content.asked ? nil : content.asked
    let isOpened = rows.isEmpty ? sent == nil : content.conversation != self.content.conversation
    let eased = eases && !isOpened
    if isOpened { place.returned() }

    self.content = content
    shownAt = CACurrentMediaTime()
    readAnswers(unlessIn: before)

    let changed = rows.indices.filter { before[rows[$0].id] != rows[$0] || known[rows[$0].id] != gap(at: $0) }.map { rows[$0].id }
    let ids = rows.map(\.id)
    let isNew = ids != layout.stack.rows.map(\.id)

    move { stack in
      if isNew { stack.arrange(ids, eased: eased) }
    }

    if isNew {
      var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
      snapshot.appendSections([0])
      snapshot.appendItems(ids)
      source.apply(snapshot, animatingDifferences: false)
    }

    measure(changed, eased: eased)
    if let sent, !isOpened { ask(sent) }
    showJump()
    settleOnEnd()
    revealAsked()
    run()
  }

  // Only an answer whose words changed is read again, however long the conversation.
  private func readAnswers(unlessIn before: [String: TranscriptRow<Piece>]) {
    var read: [String: StreamedAnswer] = [:]
    for row in rows {
      guard case .answer(let id, let text, let growing, let links) = row else { continue }

      var answer = answers[id] ?? StreamedAnswer()
      guard before[id] != row || answers[id] == nil else {
        read[id] = answer
        continue
      }

      answer.update(text, growing: growing, links: links, at: shownAt)
      read[id] = answer
    }
    answers = read
  }

  private func gap(at index: Int) -> CGFloat { rows[index].gap(below: index == 0 ? nil : rows[index - 1]) }

  // Draws a row into the cell it is about to be seen in, at the height it is known to take.
  private func seat(_ id: String, in cell: TranscriptCell) {
    draw(id, in: cell)
    let row = layout.stack.rowIndex(id).map { layout.stack.rows[$0] }
    if let row, row.isMeasured { cell.takeHeight(row.content) } else { _ = cell.measuredHeight(width: list.bounds.width) }
  }

  // Draws a row into a cell, and answers the height it takes.
  private func fill(_ cell: TranscriptCell, with id: String) -> CGFloat {
    draw(id, in: cell)
    return cell.measuredHeight(width: list.bounds.width)
  }

  private func draw(_ id: String, in cell: TranscriptCell) {
    guard let index = rows.firstIndex(where: { $0.id == id }) else { return }
    let gap = gap(at: index)

    // A cell takes another row's place with none of its state, and content keeps its whole height while its row grows.
    let content = rowView(rows[index]).id(id).fixedSize(horizontal: false, vertical: true)
      .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { [weak self] height in self?.resized(id, to: height + gap) }
      .tint(style.room.accent).environment(\.openURL, OpenURLAction { [weak self] in self?.doors.openLink($0) ?? .discarded })
      .environment(\.dynamicTypeSize, setting.typeSize).environment(\.colorScheme, setting.appearance).environment(\.scenePhase, setting.phase)
      .environment(\.locale, setting.locale).environment(\.calendar, setting.locale.calendar).environment(reader)
    cell.show(content, gap: gap)
  }

  @ViewBuilder private func rowView(_ row: TranscriptRow<Piece>) -> some View {
    switch row {
    case .question(_, let text): QuestionBubble(text: text, style: style)
    case .answer(let id, _, _, _): AnswerProse(answer: answers[id] ?? StreamedAnswer(), style: style)
    case .footer(let id, let state): AnswerFooter(state: state, style: style) { [weak self] in self?.doors.openReceipt(id) }
    case .lead(let piece), .piece(let piece): self.piece(piece)
    }
  }

  // MARK: Heights

  private var eases: Bool { view.window != nil && !reducesMotion }

  private func measure(_ ids: [String], eased: Bool) {
    guard list.bounds.width > 0 else { return }
    let heights = ids.compactMap { id -> (id: String, height: CGFloat)? in
      guard let cell = preparedCell(id) else { return isNear(id) ? (id, fill(sizer, with: id)) : nil }
      return (id, fill(cell, with: id))
    }

    let measured = Set(heights.map(\.id))

    move { stack in
      for id in ids where !measured.contains(id) { stack.outdate(id) }
      for row in heights { stack.measured(row.id, height: row.height, eased: eased) }
    }
    measureNearby()
  }

  // Rows a screen either side of the reader take their real height before they are seen.
  private func measureNearby() {
    guard list.bounds.width > 0 else { return }

    while let row = layout.stack.rows.last(where: { !$0.isMeasured && isNear($0.id) }) {
      let height = fill(sizer, with: row.id)
      move { $0.measured(row.id, height: height, eased: false) }
    }
  }

  private func isNear(_ id: String) -> Bool {
    guard let index = layout.stack.rowIndex(id) else { return false }
    let place = layout.stack.places[index]
    let screen = list.bounds.height
    return place.y < list.contentOffset.y + 2 * screen && place.y + place.height > list.contentOffset.y - screen
  }

  // Every row takes its height again, at a new width or text size; a browsing reader stays as far into the row they read.
  private func remeasure() {
    guard list.bounds.width > 0 else { return }

    let edge = list.contentOffset.y + list.adjustedContentInset.top
    let read = layout.stack.places.firstIndex { $0.y + $0.height > edge }
    let share = read.map { (edge - layout.stack.places[$0].y) / max(1, layout.stack.places[$0].height) }

    move { stack in
      for row in stack.rows { stack.outdate(row.id) }
    }
    measureNearby()
    redraw()

    if place.mode == .browsing, let read, let share {
      let place = layout.stack.places[read]
      list.contentOffset.y = min(end, max(top, place.y + share * place.height - list.adjustedContentInset.top))
      measureNearby()
    }
    settleOnEnd()
  }

  private func redraw() {
    for row in rows {
      if let cell = preparedCell(row.id) { _ = fill(cell, with: row.id) }
    }
  }

  // A row that changed height by itself: a card's disclosure.
  private func resized(_ id: String, to height: CGFloat) {
    guard let index = layout.stack.rowIndex(id), layout.stack.rows[index].isMeasured, abs(layout.stack.rows[index].content - height) > 0.5,
          let cell = preparedCell(id) else { return }
    let height = cell.measuredHeight(width: list.bounds.width)
    move { $0.measured(id, height: height, eased: self.eases) }
    run()
  }

  // The row's cell on screen, or made ready just off it.
  private func preparedCell(_ id: String) -> TranscriptCell? {
    source.indexPath(for: id).flatMap(list.cellForItem(at:)) as? TranscriptCell
  }

  // MARK: The reader

  private var top: CGFloat { -list.adjustedContentInset.top }
  private var end: CGFloat { max(top, layout.stack.height + covered - list.bounds.height) }
  private var isHeld: Bool { list.isTracking || list.isDragging || list.isDecelerating }

  // Changes the rows' places while the row a browsing or scrolling reader reads stays where it is on screen.
  private func move(_ change: (inout RowStack) -> Void) {
    let before = layout.stack
    let holds = place.mode == .browsing || isHeld
    let read = holds ? before.places.firstIndex { $0.y + $0.height > list.contentOffset.y + list.adjustedContentInset.top } : nil

    var stack = before
    change(&stack)

    let after = read.flatMap { stack.rowIndex(before.rows[$0].id) }
    let shift = if let read, let after { stack.places[after].y - before.places[read].y } else { CGFloat(0) }
    place.carried(by: shift)
    layout.show(stack, shift: shift)
  }

  // A foot that falls under a finger, as the keyboard leaves, leaves its room there: the system would drop the words at once.
  private func fitFoot() {
    let fell = covered - max(foot, view.safeAreaInsets.bottom)
    covered -= fell
    if isHeld { heldRoom.footFell(by: fell, standing: list.contentOffset.y - end) }

    fitInset()
    footMask.cover(view.bounds.size, foot: foot)
    settleOnEnd()
    run()
  }

  // The system insets the list by the screen's own edges; the room's foot adds what stands above them.
  private func fitInset() {
    let above = covered - view.safeAreaInsets.bottom
    list.contentInset.bottom = above + heldRoom.height
    list.verticalScrollIndicatorInsets.bottom = above
  }

  // The words ride down after the composer, under the finger or after it lifts.
  private func drainRoom(by frame: TimeInterval) {
    let ride = heldRoom.advance(by: frame, standing: list.contentOffset.y - end)
    place.carried(by: -ride)
    layout.show(layout.stack, shift: -ride)
    fitInset()
  }

  private func settleOnEnd() {
    guard place.mode == .following, glide == nil, heldRoom.height == 0 else { return }

    let isBehind = end - list.contentOffset.y > ReaderPlace.restDistance
    guard !isHeld else {
      fellBehind = isBehind
      return
    }

    if fellBehind, isBehind { jumpToLatest() } else { moveToEnd() }
    fellBehind = false
  }

  // The rows there take their real heights first, which say where the end is.
  private func moveToEnd() {
    list.contentOffset.y = end
    measureNearby()
    list.contentOffset.y = end
  }

  // A question sent from the end flies from the composer to its place; one sent while reading back takes the reader there.
  private func ask(_ question: String) {
    guard place.mode == .following else { return jumpToLatest() }
    guard eases, glide == nil else { return }
    flight = SendFlight(row: question, from: list.bounds.height - covered)
  }

  // The flight ends where the row will stand once every row has its height, wherever that is by now.
  private func fly(_ flight: SendFlight) {
    guard let index = layout.stack.rowIndex(flight.row), let cell = preparedCell(flight.row) else { return }
    var landed = layout.stack
    landed.land()

    let landedEnd = max(top, landed.height + covered - list.bounds.height)
    let place = landed.places[index].y - (isHeld ? list.contentOffset.y : landedEnd)
    let drawn = layout.stack.places[index].y - list.contentOffset.y
    cell.fly(by: flight.position(toward: place) - drawn, opacity: flight.opacity)
  }

  // A coasting list stops first, since its stop counts as the reader coming to rest and the jump has the last word.
  func jumpToLatest() {
    list.setContentOffset(list.contentOffset, animated: false)
    place.returned()
    heldRoom = HeldRoom()
    fitInset()
    showJump()

    let start = list.contentOffset.y
    moveToEnd()
    guard !reducesMotion else { return }

    let screen = list.bounds.height
    let isFar = end - start > JumpGlide.reach * screen
    list.contentOffset.y = isFar ? end - JumpGlide.lead * screen : start

    glide = JumpGlide(curve: isFar ? .fromCut : .fromRest, from: list.contentOffset.y)
    measureNearby()
    run()
  }

  func revealAsked() {
    guard list.bounds.width > 0, let row = reader.revealing, let index = layout.stack.rowIndex(row) else { return }
    reader.revealing = nil
    glide = nil

    place.left()
    list.contentOffset.y = min(end, layout.stack.places[index].y - list.adjustedContentInset.top)
    measureNearby()
    place.settled(at: list.contentOffset.y, end: end)
    showJump()
  }

  // MARK: Motion

  private var isMoving: Bool {
    layout.stack.isMoving || glide != nil || flight != nil || heldRoom.height > 0 || fellBehind && place.mode == .following
  }

  private func run() {
    guard link == nil, isMoving else { return }
    let link = CADisplayLink(target: self, selector: #selector(step))
    link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
    link.add(to: .main, forMode: .common)
    self.link = link
  }

  // One frame. A hitch is not caught up in one leap.
  @objc private func step(_ link: CADisplayLink) {
    let frame = min(link.targetTimestamp - link.timestamp, 1 / 30)

    UIView.performWithoutAnimation {
      if layout.stack.isMoving { move { $0.advance(by: frame) } }
      if heldRoom.height > 0 { drainRoom(by: frame) }

      if var glide {
        glide.advance(by: frame, toward: end)
        list.contentOffset.y = glide.position
        self.glide = glide.isFinished ? nil : glide
        measureNearby()
      }

      settleOnEnd()
      list.layoutIfNeeded()

      if var flight {
        flight.advance(by: frame)
        if flight.isFinished { preparedCell(flight.row)?.settled() } else { fly(flight) }
        self.flight = flight.isFinished ? nil : flight
      }
    }

    guard !isMoving else { return }
    link.invalidate()
    self.link = nil
  }

  private func land() {
    link?.invalidate()
    link = nil
    glide = nil
    if let flight { preparedCell(flight.row)?.settled() }
    flight = nil
    heldRoom = HeldRoom()
    fitInset()
    move { $0.land() }
    settleOnEnd()
  }

  // MARK: The reader's hand

  @objc private func tapped() { view.window?.endEditing(true) }

  func scrollViewDidChangeAdjustedContentInset(_ scroll: UIScrollView) { settleOnEnd() }

  func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
    glide = nil
    place.beganDrag(at: scroll.contentOffset.y)
  }

  func scrollViewDidScroll(_ scroll: UIScrollView) {
    guard isHeld, glide == nil else { return }
    place.dragged(to: scroll.contentOffset.y, end: end)
    showJump()
    measureNearby()
  }

  // A coast that ends by the end lands right on it, in the one motion the hand began.
  func scrollViewWillEndDragging(_ scroll: UIScrollView, withVelocity velocity: CGPoint, targetContentOffset target: UnsafeMutablePointer<CGPoint>) {
    target.pointee.y = place.released(toward: target.pointee.y, end: end)
  }

  func scrollViewDidEndDragging(_ scroll: UIScrollView, willDecelerate decelerates: Bool) {
    if !decelerates { settle() }
  }

  func scrollViewDidEndDecelerating(_ scroll: UIScrollView) { settle() }

  // VoiceOver reading a row above the last holds the list there while more comes; the last one follows again.
  @objc private func focused(_ notice: Notification) {
    guard let element = notice.userInfo?[UIAccessibility.focusedElementUserInfoKey] as? NSObject, let screen = view.window?.screen,
          let last = layout.stack.places.last else { return }
    let read = list.convert(element.accessibilityFrame, from: screen.coordinateSpace)
    let shown = list.bounds.inset(by: list.adjustedContentInset)
    guard shown.contains(CGPoint(x: read.midX, y: read.midY)) else { return }
    if read.midY < last.y { leaveEnd() } else { settle() }
  }

  // The reader is somewhere of their own, with no finger on the list.
  private func leaveEnd() {
    glide = nil
    place.left()
    showJump()
  }

  func scrollViewShouldScrollToTop(_ scroll: UIScrollView) -> Bool {
    guard scroll.contentOffset.y > top + ReaderPlace.restDistance else { return false }

    leaveEnd()
    return true
  }

  func scrollViewDidScrollToTop(_ scroll: UIScrollView) {
    measureNearby()
    settle()
  }

  // Told once the update that brought the rows is over, since SwiftUI takes no change of state within it.
  private func showJump() {
    guard reader.showsJump != place.showsJump else { return }

    Task { [weak self] in
      guard let self, reader.list === self else { return }
      reader.showsJump = place.showsJump
    }
  }

  private func settle() {
    place.settled(at: list.contentOffset.y, end: end)
    showJump()
    // What came while the finger held the text is glided to.
    if place.mode == .following, end - list.contentOffset.y > ReaderPlace.restDistance { jumpToLatest() }
  }
}
