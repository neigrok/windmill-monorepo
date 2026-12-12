import SwiftUI
import UIKit
import RoadmapDomain

// The room's foot (Roadmap · iOS 01.8b, 01.11, 02.2, 02.16b, 02.16c, 02.18, 03.4, 03.6b, 03.9, 05.7, 05.10, 09.4, 10.2,
// 10.4): the one band, a receipt with its Undo, a limit that refused a gesture, or what the room tells once, a change that
// met one made elsewhere with Show, over the control the screen keeps there. Every screen of the room stands on the same
// band, the step form too, whose foot is away while one of its fields has the keyboard. The band is drawn only where the
// person can see it (`RoadmapModel.drawsBand`), and a landing line is told as its band is drawn. Every screen of a reader's
// cover stands on Fork.
struct RoadmapFoot<Control: View>: ViewModifier {
  let roadmap: RoadmapModel
  let away: Bool
  // The foot stands in a sheet the room raised, in front of the room's own screens.
  let inSheet: Bool
  // The foot holds Coach's composer, a field whose focus opens Coach.
  let holdsComposer: Bool
  let control: Control
  @Environment(\.openURL) private var openURL
  // The cover the screen stands on, for a reader; none in the person's own room.
  @Environment(RoadmapCover.self) private var cover: RoadmapCover?

  func body(content: Content) -> some View {
    content.reachBand(holdsField: holdsComposer) {
      VStack(spacing: 0) {
        if roadmap.drawsBand(away: away, inSheet: inSheet), let band = roadmap.band {
          switch band.says {
          case .pasteRefused:
            // 02.16c: a paste not allowed leads to Windmill's page in Settings, where that choice lives.
            RoomTransient(message: band.says.words, room: .roadmap, actionTitle: String(localized: "Settings"), actionIdentifier: "roadmap-settings",
                          action: {
                            roadmap.openedSettings()
                            if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
                          }, dismiss: { roadmap.endBand() }, type: .subheadline, actionWeight: .semibold)
              .accessibilityIdentifier("roadmap-band")
          case .landed(let line):
            // 10.2, 10.4: a line is told as its band is drawn, announced once, and opens its step's page.
            RoomTransient(message: band.says.words, room: .roadmap, actionTitle: String(localized: "Show"), actionIdentifier: "roadmap-show",
                          action: { roadmap.showLanded(line) }, dismiss: { roadmap.endBand() }, type: .subheadline, actionWeight: .semibold)
              .accessibilityIdentifier("roadmap-band")
              .onAppear { if roadmap.seen(line) { UIAccessibility.post(notification: .announcement, argument: band.says.words) } }
          default:
            RoomTransient(message: band.says.words, room: .roadmap, actionTitle: String(localized: "Undo"), actionIdentifier: "roadmap-undo",
                          action: band.offersUndo ? { roadmap.undo() } : nil, dismiss: { roadmap.endBand() },
                          type: .subheadline, actionWeight: .semibold)
              .accessibilityIdentifier("roadmap-band")
          }
        }
        if !away { control }
        if !away, let cover { ForkFoot(cover: cover) }
      }.roomMotion(roadmap.band)
    }
  }
}

// What the band says, in the boards' words over what the model tells of the act. A step completed on its own page is
// named by the page, so its band says what opened.
extension RoadmapModel.Band.Says {
  var words: String {
    switch self {
    case .completed(let step, let upNext, let inPlace):
      let done = RoadmapModel.Row.name(of: step)
      if upNext.isEmpty { return String(localized: "\(done) done", comment: "The band after a step is completed: the step's name") }
      let first = RoadmapModel.Row.name(of: upNext[0])
      if inPlace && upNext.count == 1 {
        return String(localized: "\(first) is up next", comment: "The band after a step is completed on its page: the one step it brought up next")
      }
      if inPlace {
        return String(localized: "\(upNext.count) steps up next", locale: .app,
                      comment: "The band after a step is completed on its page: how many steps it brought up next")
      }
      if upNext.count == 1 {
        return String(localized: "\(done) done · \(first) up next", locale: .app,
                      comment: "The band after a step is completed: the step's name, and the one step it brought up next")
      }
      return String(localized: "\(done) done · \(upNext.count) up next", locale: .app,
                    comment: "The band after a step is completed: the step's name, and how many steps it brought up next")
    case .reset(let step, let locked):
      if locked == 0 { return String(localized: "\(RoadmapModel.Row.name(of: step)) reset", comment: "The band after a step is reset: the step's name") }
      return String(localized: "\(locked) steps locked again", locale: .app,
                    comment: "The band after a step is reset: how many steps it returned to Locked")
    case .deleted(let step):
      return String(localized: "\(RoadmapModel.Row.name(of: step)) deleted", comment: "The band while a delete is held: the name of the step or of the roadmap, a subtask's words or a link's title")
    case .deletedSteps(let count):
      return String(localized: "\(count) steps deleted", locale: .app, comment: "The band while a delete of several steps is held: how many")
    case .recolored(let count):
      return String(localized: "\(count) steps recolored", locale: .app, comment: "The band after several steps are moved to one kind: how many")
    case .removedKind(let name):
      return String(localized: "\(name) removed", comment: "The band after a kind no step wears is removed: the kind's name")
    case .created(let step, let group):
      return String(localized: "\(RoadmapModel.Row.name(of: step)) added · \(group.title)",
                    comment: "The band after a step is made: the step's name, and the group it landed in")
    case .saved(let step):
      return String(localized: "\(RoadmapModel.Row.name(of: step)) saved", comment: "The band after a step's changes are saved: the step's name")
    case .savedGuide(let cleared):
      return cleared ? String(localized: "Guide removed", comment: "The band after a roadmap's guide is saved blank")
        : String(localized: "Guide saved", comment: "The band after a roadmap's guide is saved")
    case .deletedRoadmap(let title):
      return String(localized: "\(ListedRoadmap.name(of: title)) deleted", comment: "The band while a delete is held: the name of the step or of the roadmap, a subtask's words or a link's title")
    case .forked(let steps):
      return String(localized: "Forked · \(steps) steps planted", locale: .app, comment: "The band once a fork's copy opens: how many steps it planted")
    case .unforked(let offline):
      return offline ? String(localized: "Forking needs a connection.") : String(localized: "Couldn’t fork this roadmap. Try again.")
    case .checked(_, let label):
      return String(localized: "\(label) checked", comment: "The band after a subtask is checked: the subtask's words")
    case .deletedFromWorkspace(let name):
      return String(localized: "\(name) deleted", comment: "The band while a delete is held: the name of the step or of the roadmap, a subtask's words or a link's title")
    case .deletedConversation: return String(localized: "Conversation deleted", comment: "The band while History's delete of a Coach conversation is held")
    case .applied(let changes): return ProposalWords.applied(changes)
    case .planted(let steps, let done):
      if done == 0 { return String(localized: "Roadmap planted · \(steps) steps", locale: .app, comment: "The band once a roadmap is planted from a plan: how many steps it holds") }
      return String(localized: "Roadmap planted · \(steps) steps · \(done) already done", locale: .app,
                    comment: "The band once a roadmap is planted from a plan: how many steps it holds, and how many of them the plan brought done")
    case .added(let steps):
      return String(localized: "Added \(steps) steps", locale: .app, comment: "The band once steps pasted into a roadmap are added: how many")
    case .noText: return String(localized: "No text to paste", comment: "The band when Paste Steps finds no text on the clipboard")
    case .pasteRefused: return String(localized: "Paste not allowed", comment: "The band when the system was not allowed to hand Paste Steps the copied text")
    case .attached: return String(localized: "Roadmap attached")
    case .detached(let markBack):
      return markBack ? String(localized: "Roadmap detached · your mark is back") : String(localized: "Roadmap detached")
    case .refused(.keepsStartingStep): return String(localized: "A roadmap keeps one starting step")
    case .refused(.full): return String(localized: "This roadmap is at its limit.")
    case .landed(let line): return line.band
    case .coachWrote(let receipt): return CoachReceiptLine.words(receipt)
    case .coachUndone, .draftUndone: return CoachReceiptLine.undone
    case .draftUpdated: return String(localized: "Draft updated", comment: "The band once Coach filled the New step form's draft, with its Undo")
    // An Undo that brought nothing back (02.10d, 06.5c): a delete names what could not come back, one thing by its name
    // and several steps by their count, and any other act could not be undone.
    case .unrestored(.deletedSteps(let count)):
      return String(localized: "Couldn’t bring back \(count) steps", locale: .app, comment: "The band after an Undo of a delete of several steps brought none back: how many")
    case .unrestored(let receipt):
      let lost: String? = switch receipt {
      case .deleted(let step): RoadmapModel.Row.name(of: step)
      case .deletedRoadmap(let title): ListedRoadmap.name(of: title)
      case .removedKind(let name), .deletedFromWorkspace(let name): name
      default: nil
      }
      guard let lost else { return String(localized: "Couldn’t undo", comment: "The band after an Undo that brought nothing back of an act that is not a delete") }
      return String(localized: "Couldn’t bring back \(lost)",
                    comment: "The band after an Undo of a delete brought nothing back: the name of the step, the roadmap or the kind, or a subtask's words or a link's title")
    }
  }
}

// A step's delete question (Roadmap · iOS 03.8, 14.12), on the view that stays on screen once the swipe or the menu that
// asked has closed, a step's Board row, its page's … button or its form's Delete Step: the step's name, what the delete
// costs, and Delete Step. Closed any other way, it deletes nothing.
struct DeleteQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (name: String, cost: String)?

  // The question is read as the screen draws, so the screen draws again once it is asked: a Board row the system slid
  // away with its destructive action is back under the question. So are the steps elsewhere that open the subtree the step
  // owns, so their sentence joins the question once the phone has read every roadmap of the person's. `doors` are the
  // gestures this view asks by.
  init(roadmap: RoadmapModel, step: String, by doors: [RoadmapModel.Door]) {
    self.roadmap = roadmap
    guard case .step(let row, let door, let followers) = roadmap.question, row.id == step, doors.contains(door) else {
      asked = nil
      return
    }
    let subtree = row.opening.flatMap { $0.owned ? $0.tree : nil }
    asked = (row.name, Self.cost(followers: followers, subtree: subtree != nil, openers: subtree.flatMap { roadmap.openers(of: $0) }))
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step or of the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button("Delete Step", role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text(asked?.cost ?? "")
    }
  }

  // What a delete takes with it: the step, with the subtree it owns every time it owns one, and each step that follows it
  // is read through it; and after it, the steps elsewhere that open that subtree, which stay and show Not found.
  static func cost(followers: Int, subtree: Bool, openers: RoadmapModel.Openers?) -> String {
    let cost = switch (subtree, followers) {
    case (false, 0): String(localized: "Removes this step")
    case (false, _): String(localized: "Removes this step · \(followers) branches resplice", locale: .app,
                            comment: "A step's delete question: how many steps that follow the step are linked past it")
    case (true, 0): String(localized: "Removes this step and its subtree")
    case (true, _): String(localized: "Removes this step and its subtree · \(followers) branches resplice", locale: .app,
                           comment: "The delete question of a step that owns a subtree: how many steps that follow the step are linked past it")
    }
    guard let openers, openers.steps > 0 else { return cost }
    return String(localized: "\(cost). \(notFound(openers))",
                  comment: "A step's delete question: what the delete takes, then the steps elsewhere that will show Not found once it goes")
  }

  // The steps elsewhere that open a step's subtree, which show Not found once it goes, the roadmaps that hold them named
  // as a roadmap's delete names them.
  static func notFound(_ openers: RoadmapModel.Openers) -> String {
    let (steps, subtrees) = (openers.steps, openers.subtrees)
    switch DeleteRoadmapQuestion.Holders(openers.roadmaps) {
    case .one(let name) where steps == 1:
      if subtrees {
        return String(localized: "The step that opens one of its subtrees, in \(name), will show Not found.",
                      comment: "A step's delete question: the one step that opens a roadmap under its subtree, and the roadmap that holds it")
      }
      return String(localized: "The step that opens it, in \(name), will show Not found.",
                    comment: "A step's delete question: the one step that opens its subtree, and the roadmap that holds it")
    case .one(let name):
      if subtrees {
        return String(localized: "\(steps) steps that open it or its subtrees, in \(name), will show Not found.", locale: .app,
                      comment: "A step's delete question: how many steps open its subtree or one under it, and the one roadmap that holds them")
      }
      return String(localized: "\(steps) steps that open it, in \(name), will show Not found.", locale: .app,
                    comment: "A step's delete question: how many steps open its subtree, and the one roadmap that holds them")
    case .two(let first, let second):
      if subtrees {
        return String(localized: "\(steps) steps that open it or its subtrees, in \(first) and \(second), will show Not found.", locale: .app,
                      comment: "A step's delete question: how many steps open its subtree or one under it, and the two roadmaps that hold them")
      }
      return String(localized: "\(steps) steps that open it, in \(first) and \(second), will show Not found.", locale: .app,
                    comment: "A step's delete question: how many steps open its subtree, and the two roadmaps that hold them")
    case .more(let first, let second, let more):
      if subtrees {
        return String(localized: "\(steps) steps that open it or its subtrees, in \(first), \(second) and \(more) more roadmaps, will show Not found.", locale: .app,
                      comment: "A step's delete question: how many steps open its subtree or one under it, the first two roadmaps that hold them, and how many more do")
      }
      return String(localized: "\(steps) steps that open it, in \(first), \(second) and \(more) more roadmaps, will show Not found.", locale: .app,
                    comment: "A step's delete question: how many steps open its subtree, the first two roadmaps that hold them, and how many more do")
    case .another where steps == 1:
      if subtrees {
        return String(localized: "The step that opens one of its subtrees, in another of your roadmaps, will show Not found.",
                      comment: "A step's delete question: the one step that opens a roadmap under its subtree, in one of the person's roadmaps that is hidden")
      }
      return String(localized: "The step that opens it, in another of your roadmaps, will show Not found.",
                    comment: "A step's delete question: the one step that opens its subtree, in one of the person's roadmaps that is hidden")
    case .another:
      if subtrees {
        return String(localized: "\(steps) steps that open it or its subtrees, in another of your roadmaps, will show Not found.", locale: .app,
                      comment: "A step's delete question: how many steps open its subtree or one under it, in one of the person's roadmaps that is hidden")
      }
      return String(localized: "\(steps) steps that open it, in another of your roadmaps, will show Not found.", locale: .app,
                    comment: "A step's delete question: how many steps open its subtree, in one of the person's roadmaps that is hidden")
    case .unnamed(let roadmaps):
      if subtrees {
        return String(localized: "\(steps) steps that open it or its subtrees, in \(roadmaps) of your other roadmaps, will show Not found.", locale: .app,
                      comment: "A step's delete question: how many steps open its subtree or one under it, and how many of the person's roadmaps hold them")
      }
      return String(localized: "\(steps) steps that open it, in \(roadmaps) of your other roadmaps, will show Not found.", locale: .app,
                    comment: "A step's delete question: how many steps open its subtree, and how many of the person's roadmaps hold them")
    }
  }
}

// The delete question of several steps (Roadmap · iOS 02.10b), on the bottom toolbar's Delete N Steps, which stays on
// screen: how many steps, what the delete costs, and Delete N Steps. Closed any other way, it deletes nothing.
struct DeleteStepsQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (steps: Int, followers: Int)?

  init(roadmap: RoadmapModel) {
    self.roadmap = roadmap
    guard case .steps(let rows, let followers) = roadmap.question else {
      asked = nil
      return
    }
    asked = (rows.count, followers)
  }

  func body(content: Content) -> some View {
    let steps = asked?.steps ?? 0
    return content.confirmationDialog(String(localized: "Delete \(steps) steps?", locale: .app, comment: "The question a delete of several steps asks: how many"),
                                      isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button(Self.delete(steps), role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text(Self.cost(steps: steps, followers: asked?.followers ?? 0))
    }
  }

  // The bottom toolbar's button and the question's answer: Delete N Steps.
  static func delete(_ steps: Int) -> String {
    String(localized: "Delete \(steps) Steps", locale: .app, comment: "The button that deletes the steps chosen, and the answer of its question: how many")
  }

  // What the delete takes with it: the steps, and each step outside them that follows one is read past it.
  static func cost(steps: Int, followers: Int) -> String {
    if followers == 0 { return String(localized: "Removes \(steps) steps", locale: .app, comment: "A delete of several steps: how many it removes") }
    return String(localized: "Removes \(steps) steps · \(followers) branches resplice", locale: .app,
                  comment: "A delete of several steps: how many it removes, and how many steps that follow them are linked past them")
  }
}

// A roadmap's delete question (Roadmap · iOS 01.10, 14.11), on the view that stays on screen once the title menu or the
// swipe that asked has closed, the Board or the roadmap's row in All Roadmaps: the roadmap's name, what else goes, and
// Delete Roadmap. Closed any other way, it deletes nothing; and until the phone has read every roadmap of the person's, it
// says nothing of what else goes, as a count from fewer would say less than goes, and says it as those reads land.
struct DeleteRoadmapQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (name: String, openers: RoadmapModel.Openers?)?

  // `row` is the roadmap whose row in All Roadmaps this is; none on the Board, whose title menu asks of the open roadmap.
  init(roadmap: RoadmapModel, row: String?) {
    self.roadmap = roadmap
    guard case .roadmap(let listed, let place) = roadmap.question, row.map({ place == .list && $0 == listed.id }) ?? (place == .menu) else {
      asked = nil
      return
    }
    asked = (listed.name, roadmap.openers(of: listed.id))
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step or of the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button("Delete Roadmap", role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      if let openers = asked?.openers, openers.steps > 0 { Text(Self.cost(openers)) }
    }
  }

  // The roadmaps that hold the steps a delete counts, as its sentence names them: the only one, both, the first two and how
  // many more, the only one where it is hidden, as another of the person's, or, where too few of them can be named, how
  // many there are.
  enum Holders {
    case one(String), two(String, String), more(String, String, Int), another, unnamed(Int)

    init(_ roadmaps: [String?]) {
      let named = roadmaps.compactMap { $0 }
      switch (roadmaps.count, named.count) {
      case (1, 1): self = .one(named[0])
      case (1, 0): self = .another
      case (2, 2): self = .two(named[0], named[1])
      case (let all, 2...) where all > 2: self = .more(named[0], named[1], all - 2)
      default: self = .unnamed(roadmaps.count)
      }
    }
  }

  // What else goes, in the web's sentences with roadmap for its tree: the steps of the person's other roadmaps that open
  // this one, or one under it, and the roadmaps that hold them, the first two by name.
  static func cost(_ openers: RoadmapModel.Openers) -> String {
    let (steps, subtrees) = (openers.steps, openers.subtrees)
    switch Holders(openers.roadmaps) {
    case .one(let name) where steps == 1:
      if subtrees {
        return String(localized: "Also removes the step that opens one of its subtrees in \(name)",
                      comment: "A roadmap's delete question: the one roadmap whose one step opens a roadmap under it")
      }
      return String(localized: "Also removes the step that opens it in \(name)", comment: "A roadmap's delete question: the one roadmap whose one step opens it")
    case .one(let name):
      if subtrees {
        return String(localized: "Also removes \(steps) steps that open it or its subtrees in \(name)", locale: .app,
                      comment: "A roadmap's delete question: how many steps open it or a roadmap under it, and the one roadmap that holds them")
      }
      return String(localized: "Also removes \(steps) steps that open it in \(name)", locale: .app,
                    comment: "A roadmap's delete question: how many steps open it, and the one roadmap that holds them")
    case .two(let first, let second):
      if subtrees {
        return String(localized: "Also removes \(steps) steps that open it or its subtrees, in \(first) and \(second)", locale: .app,
                      comment: "A roadmap's delete question: how many steps open it or a roadmap under it, and the two roadmaps that hold them")
      }
      return String(localized: "Also removes \(steps) steps that open it, in \(first) and \(second)", locale: .app,
                    comment: "A roadmap's delete question: how many steps open it, and the two roadmaps that hold them")
    case .more(let first, let second, let more):
      if subtrees {
        return String(localized: "Also removes \(steps) steps that open it or its subtrees, in \(first), \(second) and \(more) more roadmaps", locale: .app,
                      comment: "A roadmap's delete question: how many steps open it or a roadmap under it, the first two roadmaps that hold them, and how many more roadmaps do")
      }
      return String(localized: "Also removes \(steps) steps that open it, in \(first), \(second) and \(more) more roadmaps", locale: .app,
                    comment: "A roadmap's delete question: how many steps open it, the first two roadmaps that hold them, and how many more roadmaps do")
    case .another where steps == 1:
      if subtrees {
        return String(localized: "Also removes the step that opens one of its subtrees in another of your roadmaps",
                      comment: "A roadmap's delete question: the one step that opens a roadmap under it, in one of the person's roadmaps that is hidden")
      }
      return String(localized: "Also removes the step that opens it in another of your roadmaps",
                    comment: "A roadmap's delete question: the one step that opens it, in one of the person's roadmaps that is hidden")
    case .another:
      if subtrees {
        return String(localized: "Also removes \(steps) steps that open it or its subtrees in another of your roadmaps", locale: .app,
                      comment: "A roadmap's delete question: how many steps open it or a roadmap under it, in one of the person's roadmaps that is hidden")
      }
      return String(localized: "Also removes \(steps) steps that open it in another of your roadmaps", locale: .app,
                    comment: "A roadmap's delete question: how many steps open it, in one of the person's roadmaps that is hidden")
    case .unnamed(let roadmaps):
      if subtrees {
        return String(localized: "Also removes \(steps) steps that open it or its subtrees in \(roadmaps) of your other roadmaps", locale: .app,
                      comment: "A roadmap's delete question: how many steps open it or a roadmap under it, and how many of the person's roadmaps hold them")
      }
      return String(localized: "Also removes \(steps) steps that open it in \(roadmaps) of your other roadmaps", locale: .app,
                    comment: "A roadmap's delete question: how many steps open it, and how many of the person's roadmaps hold them")
    }
  }
}

// A sheet's close (Roadmap · iOS 12.10): the system's close button on iOS 26, and before it the sheet's word, Done, or
// Close on Coach's sheets.
struct SheetClose: View {
  let word: LocalizedStringResource
  let action: () -> Void

  var body: some View {
    if #available(iOS 26.0, *) { Button(role: .close, action: action) }
    else { Button(action: action) { Text(word) } }
  }
}

extension View {
  func roadmapFoot(_ roadmap: RoadmapModel, away: Bool = false, inSheet: Bool = false, holdsComposer: Bool = false,
                   @ViewBuilder _ control: () -> some View) -> some View {
    modifier(RoadmapFoot(roadmap: roadmap, away: away, inSheet: inSheet, holdsComposer: holdsComposer, control: control()))
  }
}
