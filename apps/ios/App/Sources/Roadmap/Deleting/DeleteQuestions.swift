import SwiftUI
import RoadmapDomain

// The question each delete asks (Roadmap · iOS F.9, F.27, F.31, 01.10, 06.5, FI.9): what goes by its name or its count,
// what goes with it, that it is final, and the one red answer; a folder's asks which of two deletes is meant. It stands
// on the view that stays on screen once the swipe or the menu that asked has closed. Closed any other way, it deletes
// nothing.

// A step's, on its Board row or its page's … button.
struct DeleteQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (name: String, message: String)?

  // The question is read as the screen draws, so the screen draws again once it is asked: a Board row the system slid
  // away with its destructive action is back under the question. So are the steps elsewhere that open the subtree the step
  // owns, so their sentence joins the question once the phone has read every roadmap of the person's. `doors` are the
  // gestures this view asks by.
  init(roadmap: RoadmapModel, step: String, by doors: [RoadmapModel.Door]) {
    self.roadmap = roadmap
    guard case .step(let row, let door) = roadmap.question, row.id == step, doors.contains(door) else {
      asked = nil
      return
    }
    let now = roadmap.asItStands(row)
    let subtree = now.opening.flatMap { $0.owned ? $0.tree : nil }
    asked = (now.name, Self.message(roadmap.belongings(of: now), openers: subtree.flatMap { roadmap.openers(of: $0) }))
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step, the kind or the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button("Delete Step", role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text(asked?.message ?? "")
    }
  }

  // What goes with the step, the words typed and not saved after it, then the steps elsewhere that open its subtree, which
  // stay and show Not found, then that the delete is final.
  static func message(_ belongings: RoadmapModel.Belongings, openers: RoadmapModel.Openers?) -> String {
    let left = openers.flatMap { $0.steps > 0 ? notFound($0) : nil }
    return [goes(belongings), belongings.words ? unsaved : nil, left, String(localized: "You can’t undo this.")].compactMap { $0 }.joined(separator: " ")
  }

  static var unsaved: String {
    String(localized: "Your unsaved words go too.", comment: "A delete's question, of a step, of several or of a roadmap: what the person typed there and has not saved goes too")
  }

  static func goes(_ belongings: RoadmapModel.Belongings) -> String? { listed(belongings).map { goes($0.things, count: $0.count) } }

  // The step's belongings in one list: its subtree's steps first, then its note, its subtasks and its links; none where it
  // has none of them.
  static func listed(_ belongings: RoadmapModel.Belongings) -> (things: String, count: Int)? {
    var things: [String] = []
    var count = 0
    switch belongings.subtree {
    case .none, .steps(0): break
    case .unread:
      things.append(String(localized: "subtree", comment: "Inside a step's delete question, after Its: the subtree the step owns, whose steps this phone has not read"))
      count += 1
    case .steps(let steps):
      things.append(String(localized: "\(steps) steps", locale: .app, comment: "How many steps: beside Opens on a step's page, and Activity's row of the steps added within one minute"))
      count += steps
    }
    if belongings.note {
      things.append(String(localized: "note", comment: "Inside a step's delete question, after Its: the person's note of the step"))
      count += 1
    }
    if belongings.subtasks > 0 {
      things.append(String(localized: "\(belongings.subtasks) subtasks", locale: .app, comment: "Inside a step's delete question, after Its: how many subtasks the step has"))
      count += belongings.subtasks
    }
    if belongings.links > 0 {
      things.append(String(localized: "\(belongings.links) links", locale: .app, comment: "Inside a step's delete question, after Its: how many links the person keeps beside the step"))
      count += belongings.links
    }

    return count > 0 ? (things.formatted(.list(type: .and).locale(.app)), count) : nil
  }

  // What goes with the thing a question deletes, listed, as one sentence.
  static func goes(_ listed: String, count: Int) -> String {
    if count == 1 {
      return String(localized: "Its \(listed) goes with it.", comment: "A delete question: the one thing that goes with the step or the conversation, as its note, or 1 suggested change")
    }
    return String(localized: "Its \(listed) go with it.", comment: "A delete question: what goes with the step or the conversation, as its note and 2 subtasks, or 3 suggested changes")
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

// Several steps', on the selection's Delete N Steps.
struct DeleteStepsQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (steps: Int, message: String)?

  init(roadmap: RoadmapModel) {
    self.roadmap = roadmap
    guard case .steps(let rows) = roadmap.question else {
      asked = nil
      return
    }
    asked = (rows.count, Self.message(rows, in: roadmap))
  }

  func body(content: Content) -> some View {
    let steps = asked?.steps ?? 0
    return content.confirmationDialog(String(localized: "Delete \(steps) steps?", locale: .app, comment: "The question a delete of several steps asks: how many"),
                                      isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button(Self.delete(steps), role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text(asked?.message ?? "")
    }
  }

  // The selection's button and the question's answer: Delete N Steps.
  static func delete(_ steps: Int) -> String {
    String(localized: "Delete \(steps) Steps", locale: .app, comment: "The button that deletes the steps chosen, and the answer of its question: how many")
  }

  // The roadmaps the steps own, which go with them, the only one by its name; one step alone says what its own delete does.
  static func message(_ rows: [RoadmapModel.Row], in roadmap: RoadmapModel) -> String {
    let owned = rows.compactMap { (row: RoadmapModel.Row) -> RoadmapModel.Opened? in roadmap.asItStands(row).opening.flatMap { $0.owned ? $0 : nil } }
    if rows.count == 1 {
      return DeleteQuestion.message(roadmap.belongings(of: rows[0]), openers: owned.first.flatMap { roadmap.openers(of: $0.tree) })
    }
    let words = rows.contains { roadmap.belongings(of: $0).words } ? DeleteQuestion.unsaved : nil
    let final = [words, String(localized: "You can’t undo this.")].compactMap { $0 }.joined(separator: " ")
    guard let first = owned.first else { return final }
    if owned.count == 1 {
      let goes = String(localized: "The roadmap \(first.name) goes with them.", comment: "The delete question of several steps: the one roadmap one of them owns, by its name")
      return "\(goes) \(final)"
    }
    let go = String(localized: "\(owned.count) roadmaps go with them.", locale: .app, comment: "The delete question of several steps: how many roadmaps they own")
    return "\(go) \(final)"
  }
}

// A kind's, on its row in Kinds. Only a kind no step wears is asked of, so nothing else goes with it.
struct DeleteKindQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: RoadmapLegend.Entry?

  init(roadmap: RoadmapModel, kind: RoadmapLegend.Subject) {
    self.roadmap = roadmap
    guard case .kind(let entry, _) = roadmap.question, entry.id == kind else {
      asked = nil
      return
    }
    asked = entry
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step, the kind or the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button("Delete Kind", role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text("You can’t undo this.")
    }
  }
}

// A roadmap's, on Roadmap Details' Delete Roadmap or the roadmap's row in All Roadmaps or on its folder's page: what else
// goes. The words typed in it and not saved do, and the steps elsewhere that open it, once the phone has read every
// roadmap of the person's, as a count from fewer would say less than goes.
struct DeleteRoadmapQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (name: String, message: String)?

  // `place` is where it stands: the list or the folder's page whose `row` this is, or Roadmap Details, which has none and
  // asks of the open roadmap.
  init(roadmap: RoadmapModel, from place: RoadmapModel.Place, row: String? = nil) {
    self.roadmap = roadmap
    guard case .roadmap(let listed, place) = roadmap.question, row == nil || row == listed.id else {
      asked = nil
      return
    }
    asked = (listed.name, Self.message(openers: roadmap.openers(of: listed.id), words: roadmap.keepsWords(in: listed.id)))
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step, the kind or the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      Button("Delete Roadmap", role: .destructive) { roadmap.answer(delete: true) }
    } message: {
      Text(asked?.message ?? "")
    }
  }

  static func message(openers: RoadmapModel.Openers?, words: Bool) -> String {
    let final = [words ? DeleteQuestion.unsaved : nil, String(localized: "You can’t undo this.")].compactMap { $0 }.joined(separator: " ")
    guard let openers, openers.steps > 0 else { return final }
    return String(localized: "\(cost(openers)). \(final)", comment: "A roadmap's delete question: what else goes, then that the delete is final")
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

// A folder's, on its row in All Roadmaps or on its page's … button (FI.9): whether its roadmaps stay, in no folder, or go
// with it. A folder that holds none has its guide alone to lose, and one answer.
struct DeleteFolderQuestion: ViewModifier {
  let roadmap: RoadmapModel
  let asked: (name: String, roadmaps: Int, message: String)?

  init(roadmap: RoadmapModel, folder id: String, from place: RoadmapModel.Place) {
    self.roadmap = roadmap
    guard case .folder(let folder, place) = roadmap.question, folder.id == id else {
      asked = nil
      return
    }
    let filed = roadmap.folders.roadmaps(in: folder)
    asked = (folder.name, filed.count, Self.message(roadmaps: filed.count, openers: roadmap.folders.openers(of: filed) ?? 0,
                                                    words: filed.contains { roadmap.keepsWords(in: $0.id) }))
  }

  func body(content: Content) -> some View {
    content.confirmationDialog(String(localized: "Delete \(asked?.name ?? "")?", comment: "The question a delete asks, with the name of the step, the kind or the roadmap"),
                               isPresented: Binding(get: { asked != nil }, set: { if !$0 { roadmap.answer(delete: false) } }), titleVisibility: .visible) {
      if let asked, asked.roadmaps > 0 {
        Button("Delete Folder Only") { roadmap.answerUngroup() }
        Button(String(localized: "Delete \(asked.roadmaps) Roadmaps Too", locale: .app,
                      comment: "A folder's delete question: the answer that deletes the folder and every roadmap in it, how many"),
               role: .destructive) { roadmap.answer(delete: true) }
      } else {
        Button("Delete Folder", role: .destructive) { roadmap.answer(delete: true) }
      }
    } message: {
      Text(asked?.message ?? "")
    }
  }

  // What the two answers do to its roadmaps, then what else goes with them: the steps elsewhere that open them, and words
  // typed in them and not saved.
  static func message(roadmaps: Int, openers: Int, words: Bool) -> String {
    let final = String(localized: "You can’t undo this.")
    guard roadmaps > 0 else {
      let guide = String(localized: "guide", comment: "Inside a folder's delete question, after Its: the folder's guide")
      return [DeleteQuestion.goes(guide, count: 1), final].joined(separator: " ")
    }
    let choice = String(localized: "Keep its \(roadmaps) roadmaps, or delete them too.", locale: .app,
                        comment: "A folder's delete question: how many roadmaps it holds, which stay in no folder or go with it")
    let left = openers > 0
      ? String(localized: "That also removes \(openers) steps elsewhere that lead there.", locale: .app,
               comment: "A folder's delete question, after the choice to delete its roadmaps too: how many steps of other roadmaps open them")
      : nil
    return [choice, left, words ? DeleteQuestion.unsaved : nil, final].compactMap { $0 }.joined(separator: " ")
  }
}
