import Foundation
import DomainKit
import RoadmapDomain
import SyncCore

// A step that opens a roadmap (Roadmap on iOS §6; Roadmap · iOS 04.6, 07.1 to 07.12b): the roadmap its pointer opens or the
// subtree it owns, as the room shows it wherever the step stands, and a roadmap attached to a step, changed and detached.
// Going into a roadmap and back is the room stack's (`RoomStack.swift`).
extension RoadmapModel {
  // The roadmap a step opens as the room shows it: which roadmap, whether the step owns it as its subtree, the one of the
  // web's faces (`Opening.face`) the domain's read of it comes to, its name, where a subtree a pointer opens lives, and how
  // many of its steps are done.
  struct Opened: Equatable {
    // A roadmap on its way, done, with no step, leading back to the roadmap it is opened from, one that cannot be found
    // (deleted, never on this phone, or not the person's), or one this phone has not read yet.
    enum Face: String {
      case open, complete, empty, loop, missing, unread
    }

    let tree: String
    let owned: Bool
    let face: Face
    // A subtree is named by its step; a roadmap by its title, none where it is not read or cannot be found.
    let title: String?
    // The name of the roadmap a subtree a pointer opens stands in, its home (14.5, 14.6); none for a root, or for the
    // subtree a step owns, which stands in the roadmap the step does.
    let home: String?
    // Another of the person's roadmaps carries its name, so the Board's row names its home too (14.5, 14.8).
    let namesake: Bool
    let done: Int
    let total: Int

    // What the domain reads the step's opening to come to. A roadmap counted, read or told, shows how far it is; a subtree
    // nothing is known of yet is unread, and so is a roadmap the phone has yet to read, or holds under a roadmap it has yet
    // to read; one hidden, or one the phone holds no copy of, is missing. `shared` are the names two or more of the
    // person's roadmaps carry.
    init(_ read: OpeningRead, in account: RoadmapAccount, of step: RoadmapDomain.Step, shared: Set<String>) {
      tree = read.opening.tree
      owned = read.opening.kind == .subtree
      let located = account.location(of: read.opening.tree)
      title = owned ? step.label : located.title
      home = owned ? nil : located.place.flatMap { $0.parent == nil ? nil : ListedRoadmap.name(of: $0.path.last?.title) }
      namesake = !owned && shared.contains(located.title ?? "")
      (done, total) = (read.counts?.done ?? 0, read.counts?.total ?? 0)
      let held = account.trees.contains { $0.id.utf8.elementsEqual(read.opening.tree.utf8) }
      face = if read.opening.status == .dangling { .missing }
        else if read.counts == nil { owned || held ? .unread : .missing }
        else if read.complete { .complete }
        else if read.loop { .loop }
        else if total == 0 { .empty }
        else { .open }
    }

    // The room's words for a roadmap a step opens that cannot be found: deleted, never on this phone, or not the person's.
    static var notFound: String { String(localized: "Not found", comment: "A roadmap a step opens that cannot be found") }

    // Whether the step leads into the roadmap: not into one that cannot be found.
    var leads: Bool { face != .missing }
    var toGo: Int { total - done }

    // The roadmap's name where the room says it: the words for one that cannot be found, nothing for one unread.
    var name: String {
      if face == .missing { return Self.notFound }
      return owned ? RoadmapModel.Row.name(of: title ?? "") : title.map { ListedRoadmap.name(of: $0) } ?? ""
    }

    // The Board row's second line (F.27, 07.1, 07.5d, 14.5): how far the subtree the step owns is, which the row already
    // names; for a roadmap its pointer opens, that roadmap's name and its count, after its home where another of the
    // person's roadmaps carries its name; or the one thing in its way.
    var boardLine: String? {
      switch face {
      case .open where owned, .complete where owned, .empty where owned: Counts(done: done, total: total).progress
      case .open, .complete:
        if namesake, let home {
          String(localized: "\(home) › \(name) · \(done) of \(total)", locale: .app,
                 comment: "A Board row's second line: the roadmap a subtree stands in, the subtree a step opens, and how many of its steps are done, of how many")
        } else {
          String(localized: "\(name) · \(done) of \(total)", locale: .app, comment: "A Board row's second line: the roadmap a step opens, and how many of its steps are done, of how many")
        }
      case .empty: String(localized: "\(name) · No steps", comment: "A Board row's second line: the roadmap a step opens, which has no steps")
      case .loop: String(localized: "Loops back", comment: "The roadmap a step opens leads back to the roadmap the step stands in")
      case .missing: name
      case .unread: title.map { RoadmapModel.Row.name(of: $0) }
      }
    }

    // The Graph's line under the step's caption (04.6).
    var line: String? {
      switch face {
      case .open, .complete:
        String(localized: "\(done) of \(total)", locale: .app, comment: "How many of a roadmap's steps are done, of how many, under its name in the title menu")
      case .empty: String(localized: "No steps", comment: "The roadmap a step opens has no steps")
      case .loop: String(localized: "Loops back", comment: "The roadmap a step opens leads back to the roadmap the step stands in")
      case .missing: name
      case .unread: nil
      }
    }

    // The foot's one filled control on an Up next step (07.2, 07.5c, 07.11): into the roadmap, or to choose another.
    var primary: String {
      if owned { return String(localized: "Open Subtree") }
      return face == .missing ? String(localized: "Choose Roadmap") : String(localized: "Open Roadmap")
    }

    // What stands in the way of the step's completing by itself, said on its page (S.6): a loop, a roadmap with no steps or
    // one not found, with the way out where the person can change it, and a Done mark of theirs it sets aside. Nothing where
    // the roadmap's own steps are all there is to do.
    func notes(on row: Row, in open: OpenRoadmap, detaches: Bool) -> String? {
      let way: String? = switch face {
      case .open, .complete, .unread: nil
      case .missing:
        detaches ? String(localized: "This roadmap can’t be found. Choose another, or detach it.") : String(localized: "This roadmap can’t be found.")
      case .loop:
        detaches
          ? String(localized: "A loop with \(open.listed.name): this never completes. Detach one side.",
                   comment: "A step's page: the roadmap the step stands in, which the roadmap it opens leads back to")
          : String(localized: "A loop with \(open.listed.name): this never completes.",
                   comment: "A step's page: the roadmap the step stands in, which the roadmap it opens leads back to")
      case .empty: String(localized: "A roadmap with no steps isn’t done. Add its first.")
      }
      return [way, open.setAside(of: row).map { Self.markAside(relocks: $0.count) }].compactMap { $0 }.joined(separator: " ").nilIfEmpty
    }

    // What the page says where the step holds a Done mark its roadmap sets aside (07.8b): the mark is kept, and the steps
    // it opened alone lock again.
    static func markAside(relocks: Int) -> String {
      if relocks == 0 { return String(localized: "Your Done mark is set aside while it opens a roadmap.") }
      return String(localized: "Your Done mark is set aside while it opens a roadmap, so \(relocks) steps lock again.", locale: .app,
                    comment: "The page of a step marked Done by hand: how many steps lock again while it opens a roadmap")
    }
  }

  // A roadmap a step may open, by its name as the person's list or the room's copy holds it; none for one that cannot be
  // found, which the room says as it says a step's (`Opened.notFound`).
  func name(of roadmap: String) -> String? {
    if let listed = root.roadmaps.first(where: { $0.id == roadmap }) { return listed.name }
    let location = account.location(of: roadmap)
    guard location.standing == .standing else { return nil }
    return ListedRoadmap.name(of: location.title)
  }

  // The root of the person's own roadmap a link names: a roadmap of their list, or a subtree that stands under one. None
  // for a roadmap that is someone else's, or that the phone does not hold.
  func ownRoot(of tree: String) -> String? {
    guard account.trees.contains(where: { $0.own && $0.id.utf8.elementsEqual(tree.utf8) }),
          let root = account.location(of: tree).place?.root else { return nil }
    return roadmaps.contains { $0.id.utf8.elementsEqual(root.utf8) } ? root : nil
  }

  // What a roadmap a step is pointed at is, as `roadmap_tree_attach` tells it (C-9): a top-level one, or a subtree.
  func target(of roadmap: String) -> String {
    account.location(of: roadmap).place?.parent == nil ? "root" : "subtree"
  }

  // Attach a Roadmap or Change Roadmap (07.6, 07.6c, 07.8): the step opens the roadmap chosen, in the person's overlay. A
  // Done mark on the step is set aside, not lost. Answers what the write came to.
  @discardableResult
  func attach(_ roadmap: String, to row: Row) -> Written<Void> {
    guard case .open(let open) = phase else { return .unchanged }
    let changing = row.opening != nil
    let written = write(PointStep.set(tree: open.id, step: ID(RecordID(row.id)), opens: ID(RecordID(roadmap))), as: "pointer")
    guard written.committed != nil else { return written }
    let marked = open.tree.mark(on: row.id)?.isComplete == true
    telemetry.event("roadmap_tree_attach", properties: ["step": changing ? "change" : "attach", "mark": marked ? "kept" : "none",
                                                        "target": target(of: roadmap)])
    return written
  }

  // Detach Roadmap, or None in the attach list (07.9, 07.10): the step opens no roadmap and is ordinary again, a Done mark
  // set aside back in force. It asks nothing, as attaching the roadmap again puts it back.
  func detach(_ row: Row) {
    guard case .open(let open) = phase, row.opening?.owned == false else { return }
    guard write(PointStep.clear(tree: open.id, step: ID(RecordID(row.id))), as: "pointer").committed != nil else { return }
    let marked = open.tree.mark(on: row.id)?.isComplete == true
    telemetry.event("roadmap_tree_attach", properties: ["step": "detach", "mark": marked ? "kept" : "none"])
  }
}
