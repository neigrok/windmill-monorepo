import DomainKit
import SyncCore

// Roadmap Coach §7, the review: what a proposal's record would do to its roadmap as the copy stands now, as plain facts the
// review draws and words (packages/api-contract/roadmap/domain/proposal-review.json). The union of the roadmap as it stands
// and as the set leaves it, so a step or a link the set removes keeps its place in the picture: each step with its mark and
// the fields the set changes, and each link it follows with its own; the kinds the set adds or changes; one row for each step
// or kind the set touches, which is what a person counts as a change; each removal's cost; and the roadmap's counts after.
public struct ProposalReview: Sendable, Equatable {
  // What the set does to a step, a kind or a link.
  public enum Mark: String, Sendable {
    case kept, added, changed, removed
  }

  // A step of the union, with the fields the room's picture seats it by and each step it follows.
  public struct Step: Sendable, Equatable {
    public struct Follows: Sendable, Equatable {
      public let id: String
      public let mark: Mark
    }

    public let id: String
    public let label: String
    public let color: String
    public let ord: String
    public let mark: Mark
    public let fields: [String]
    public let done: Bool
    public let follows: [Follows]
  }

  public struct Kind: Sendable, Equatable {
    public let id: String
    public let label: String
    public let hue: String
    public let mark: Mark
    public let fields: [String]
  }

  // A step or a kind a row names beside its own, by its id and its label.
  public struct Named: Sendable, Equatable {
    public let id: String
    public let label: String
    // A step the set adds.
    public let added: Bool
  }

  // §7 11.11b: what removing a step costs: its done mark, and of each step that followed it what it follows once it has gone.
  public struct Cost: Sendable, Equatable {
    public struct Follower: Sendable, Equatable {
      public let id: String
      public let label: String
      public let follows: [Named]
    }

    public let done: Bool
    public let followers: [Follower]
  }

  // One step or kind the set touches, with what its changes do to it, in the order the changes first touch it.
  public struct Row: Sendable, Equatable {
    public enum Subject: String, Sendable {
      case step, kind
    }

    public let subject: Subject
    public let id: String
    public let label: String
    public var ops: [String] = []
    public var added = false
    public var removed = false
    // The label before the set renamed it.
    public var renamed: String?
    // The description before and after, where the set rewrote it.
    public var described: (from: String, to: String)?
    public var linksChanged = false
    // The kind a step comes to wear.
    public var kind: Named?
    // The steps it comes to follow, and those it no longer follows.
    public var requires: [Named] = []
    public var drops: [Named] = []
    public var status: String?
    public var merged: [Named] = []
    public var parts: [Named] = []
    // A kind's hue before and after.
    public var hue: (from: String?, to: String)?
    public var cost: Cost?
    // Where it no longer follows a step: how many steps finishing it alone opens after, as the room's Unlocks counts them.
    public var unlocks: Int?

    public static func == (a: Row, b: Row) -> Bool { a.json == b.json }
  }

  public let steps: [Step]
  public let kinds: [Kind]
  public let rows: [Row]
  // The roadmap's present steps after the set, and how many of them are done.
  public let after: (done: Int, total: Int)

  public static func == (a: ProposalReview, b: ProposalReview) -> Bool { a.json == b.json }

  // A record's changes reviewed over the standing roadmap as it is now, or the refusal of the first change that no longer folds.
  public static func over(_ standing: StandingRoadmaps, treeId: String, changes: [JSON]) -> Result<ProposalReview, CoachRefusal> {
    ProposalFold.over(standing, treeId: treeId, changes: changes).flatMap { fold in
      do throws(CoachRefusal) {
        return .success(ProposalReview(fold, before: try standing.open(treeId, about: treeId), changes: changes))
      } catch {
        return .failure(error)
      }
    }
  }

  // §7 How many changes a person counts in a record: one for each step or kind its changes touch, without folding them.
  public static func count(_ changes: [JSON]) -> Int {
    changes.compactMap { (try? $0.asObject()).map { ProposalChange(json: $0).touched } }.unique.count
  }

  // A record's rows read from the record and the copy as it stands, without folding: what the card says of a proposal the copy
  // no longer folds, applied among them, and what the review lists of one whose changes no longer fold or whose roadmap is
  // still arriving or gone. A row names a step by the label the changes give it or the copy holds of it, whole or not, and
  // states no cost.
  public static func recorded(_ standing: StandingRoadmaps, treeId: String, changes: [JSON]) -> [Row] {
    let tree = (try? standing.open(treeId, about: treeId).tree) ?? standing.account.byId[treeId]
      ?? (try? RoadmapTree(id: ID(RecordID(treeId)), listed: nil, tree: [], overlay: nil))
    guard let tree else { return [] }
    return rows(changes, tree: tree, folded: nil)
  }

  // An applied record (Roadmap · iOS F.34): its rows, over the earlier words the device kept, and their picture on the roadmap
  // as the copy holds it now, each step that stands, with those the changes made or changed by their marks, and each link they
  // made. What went with them, or has gone since, is in no picture, and a roadmap the device cannot open has none.
  public static func applied(_ changes: [JSON], to treeId: String, over words: ReplacedWords?, in standing: StandingRoadmaps) -> (rows: [Row], review: ProposalReview?) {
    let now = try? standing.open(treeId, about: treeId)
    let rows = recorded(standing, treeId: treeId, changes: changes).map { $0.applied(over: words, standing: now?.shown($0.id)) }
    return (rows, now.map { ProposalReview(rows, appliedTo: $0) })
  }

  // Board 11.11c: the steps a record's changes name that were deleted after it, those the copy holds a record of but no longer
  // shows, each once, in the order the changes first name them; a step the changes themselves add is none of them. Of a
  // roadmap the device cannot open, none.
  public static func deleted(_ standing: StandingRoadmaps, treeId: String, changes: [JSON]) -> [Named] {
    guard let before = try? standing.open(treeId, about: treeId) else { return [] }
    let recorded = changes.compactMap { (try? $0.asObject()).map(ProposalChange.init(json:)) }
    let given = Set(recorded.flatMap(\.given).map { Array($0.id.utf8) })
    let named = recorded.flatMap(\.stepsNamed).map { Array($0.utf8) }.unique.map { String(decoding: $0, as: UTF8.self) }
    return named.filter { !given.contains(Array($0.utf8)) && before.shown($0) == nil && before.tree.step($0) != nil }.map {
      Named(id: $0, label: before.tree.step($0)?.label ?? "", added: false)
    }
  }

  init(_ fold: ProposalFold, before: StandingRoadmap, changes: [JSON]) {
    let after = fold.roadmap
    let present = { (roadmap: StandingRoadmap, id: String) in roadmap.shown(id) != nil }
    let followed = { (roadmap: StandingRoadmap, id: String) -> [String] in present(roadmap, id) ? roadmap.graph.followed(id).map(\.id) : [] }
    let holds = { (ids: [String], id: String) in ids.contains { $0.utf8.elementsEqual(id.utf8) } }

    let kept = before.tree.nodes.filter(\.present).map(\.id)
    let came = after.tree.nodes.filter { $0.present && !present(before, $0.id) }.map(\.id)
    steps = (kept + came).map { id in
      let (was, now) = (before.shown(id), after.shown(id))
      let shown = now ?? was!
      let doneMoved = (before.state(id) == .complete) != (after.state(id) == .complete)
      let fields = was.flatMap { was in now.map { (Self.differing(was, $0) + (doneMoved ? ["status"] : [])).sorted() } } ?? []
      let mark: Mark = was == nil ? .added : now == nil ? .removed : fields.isEmpty ? .kept : .changed
      let (old, new) = (followed(before, id), followed(after, id))
      let follows = new.map { Step.Follows(id: $0, mark: holds(old, $0) ? .kept : .added) }
        + old.filter { !holds(new, $0) }.map { Step.Follows(id: $0, mark: .removed) }
      return Step(id: id, label: shown.label, color: shown.color, ord: shown.ord, mark: mark, fields: fields,
                  done: (now == nil ? before.state(id) : after.state(id)) == .complete, follows: follows)
    }

    let kindsBefore = ByText<RoadmapDomain.Kind>(before.tree.kinds.filter(\.present).map { (Array($0.id.utf8), $0) }) { _, last in last }
    kinds = after.tree.kinds.filter(\.present).compactMap { kind in
      guard let was = kindsBefore[kind.id] else { return Kind(id: kind.id, label: kind.label, hue: kind.hue, mark: .added, fields: []) }
      let fields = [("description", was.description != kind.description), ("hue", was.hue != kind.hue), ("label", was.label != kind.label)]
        .filter(\.1).map(\.0)
      return fields.isEmpty ? nil : Kind(id: kind.id, label: kind.label, hue: kind.hue, mark: .changed, fields: fields)
    }

    rows = Self.rows(changes, tree: before.tree, folded: (before, after))
    let shown = after.tree.nodes.filter(\.present).map(\.id)
    self.after = (shown.filter { after.state($0) == .complete }.count, shown.count)
  }

  init(_ rows: [Row], appliedTo roadmap: StandingRoadmap) {
    let holds = { (ids: [String], id: String) in ids.contains { $0.utf8.elementsEqual(id.utf8) } }
    let made = rows.filter { $0.subject == .step && $0.added }.map(\.id) + rows.flatMap(\.parts).map(\.id)
    let shown = roadmap.tree.nodes.filter(\.present)

    steps = shown.map { step in
      let row = rows.first { $0.subject == .step && $0.id.utf8.elementsEqual(step.id.utf8) }
      let isMade = holds(made, step.id)
      let follows = roadmap.graph.followed(step.id).map(\.id).map { id in
        Step.Follows(id: id, mark: isMade || holds(made, id) || holds(row?.requires.map(\.id) ?? [], id) ? .added : .kept)
      }
      return Step(id: step.id, label: step.label, color: step.color, ord: step.ord, mark: isMade ? .added : row == nil ? .kept : .changed,
                  fields: [], done: roadmap.state(step.id) == .complete, follows: follows)
    }
    kinds = []
    self.rows = rows
    after = (steps.filter(\.done).count, steps.count)
  }

  // One row for each step or kind the changes touch, in the order they first touch it, with what its changes do to it, read
  // over `tree`, the roadmap as the copy holds it, and, where the set folds, over the standing roadmap before and after it.
  // Unfolded, a step or kind is named by the label the changes give it or the copy holds, and no cost or count after is stated.
  static func rows(_ changes: [JSON], tree: RoadmapTree, folded: (before: StandingRoadmap, after: StandingRoadmap)?) -> [Row] {
    let after = folded?.after
    let present = { (roadmap: StandingRoadmap, id: String) in roadmap.shown(id) != nil }
    let holds = { (ids: [String], id: String) in ids.contains { $0.utf8.elementsEqual(id.utf8) } }
    let followed = { (roadmap: StandingRoadmap, id: String) -> [String] in present(roadmap, id) ? roadmap.graph.followed(id).map(\.id) : [] }
    var given = ByText<String>()
    var givenKinds = ByText<String>()
    for case .object(let object) in changes {
      let change = ProposalChange(json: object)
      if ["add_step", "rename", "merge"].contains(change.op), let label = change.text("label") { given[change.text("nodeId") ?? ""] = label }
      if change.op == "split" { for part in change.parts { given[part.text("nodeId") ?? ""] = part.text("label") ?? "" } }
      if ["add_kind", "rename_kind"].contains(change.op) { givenKinds[change.text("kind") ?? ""] = change.text("label") ?? "" }
    }
    let label = { (id: String) in after?.shown(id)?.label ?? given[id] ?? tree.step(id)?.label ?? "" }
    // A step is new where the changes give it, so a record read once applied still names its new step new.
    let made = Set(changes.compactMap { (try? $0.asObject()).map(ProposalChange.init(json:)) }.flatMap(\.given).filter { $0.type == .node }.map { Array($0.id.utf8) })
    let named = { (id: String) in Named(id: id, label: label(id), added: made.contains(Array(id.utf8))) }
    let kindOf = { (tree: RoadmapTree, id: String) in tree.kinds.first { $0.id.utf8.elementsEqual(id.utf8) } }
    let kindLabel = { (id: String) in after.flatMap { kindOf($0.tree, id) }?.label ?? givenKinds[id] ?? kindOf(tree, id)?.label ?? "" }
    let kept = tree.nodes.filter(\.present).map(\.id)
    let recorded = changes.compactMap { (try? $0.asObject()).map(ProposalChange.init(json:)) }
    // The steps that followed `id` as the proposal means them: those that did in the copy `before`, and those it adds after it.
    let followers = { (id: String, before: StandingRoadmap) -> [String] in
      let adds = recorded.filter {
        ($0.op == "add_step" && holds($0.texts("prerequisites"), id))
          || ($0.op == "connect" && $0.text("prerequisiteId").map { $0.utf8.elementsEqual(id.utf8) } == true && made.contains(Array(($0.text("nodeId") ?? "").utf8)))
      }.compactMap { $0.text("nodeId") }
      return (kept.filter { holds(followed(before, $0), id) } + adds).map { Array($0.utf8) }.unique.map { String(decoding: $0, as: UTF8.self) }
    }
    // §7 11.11b: what a step going costs, read after the whole proposal: its Done mark, and of each step that followed it and
    // stays, what it follows then. The step a merge folds `into` is none of them.
    let cost = { (id: String, into: String?, roadmaps: (before: StandingRoadmap, after: StandingRoadmap)) in
      Cost(done: roadmaps.before.state(id) == .complete, followers: followers(id, roadmaps.before).filter { each in
        into.map { !$0.utf8.elementsEqual(each.utf8) } ?? true && present(roadmaps.after, each)
      }.map {
        Cost.Follower(id: $0, label: label($0), follows: followed(roadmaps.after, $0).map(named))
      })
    }
    var rows: [Row] = []
    for case .object(let object) in changes {
      let change = ProposalChange(json: object)
      let (subject, id) = change.touches
      if !rows.contains(where: { $0.subject == subject && $0.id.utf8.elementsEqual(id.utf8) }) {
        rows.append(Row(subject: subject, id: id, label: subject == .kind ? kindLabel(id) : label(id)))
      }
      let at = rows.lastIndex { $0.subject == subject && $0.id.utf8.elementsEqual(id.utf8) } ?? 0
      var row = rows[at]
      row.ops = row.ops.adding(new: [change.op])
      switch change.op {
      case "add_step":
        row.added = true
        row.requires = row.requires + (after.map { followed($0, id) } ?? change.texts("prerequisites")).map(named)
        if let kind = change.text("kind") { row.kind = Named(id: kind, label: kindLabel(kind), added: false) }
      case "remove_step":
        row.removed = true
        if let folded { row.cost = cost(id, nil, folded) }
      case "rename": row.renamed = row.renamed ?? tree.step(id)?.label
      case "describe":
        if change.json["description"] != nil { row.described = (tree.step(id)?.description ?? "", after?.shown(id)?.description ?? change.text("description") ?? "") }
        if change.json["links"] != nil { row.linksChanged = true }
      case "set_kind": row.kind = change.text("kind").map { Named(id: $0, label: kindLabel($0), added: false) }
      case "connect": row.requires.append(named(change.text("prerequisiteId") ?? ""))
      case "disconnect": row.drops.append(named(change.text("prerequisiteId") ?? ""))
      case "merge":
        row.merged.append(Named(id: change.text("removeId") ?? "", label: tree.step(change.text("removeId") ?? "")?.label ?? "", added: false))
        if let folded { row.cost = cost(change.text("removeId") ?? "", id, folded) }
        if change.json["label"] != nil { row.renamed = row.renamed ?? tree.step(id)?.label }
        if change.json["description"] != nil { row.described = (tree.step(id)?.description ?? "", after?.shown(id)?.description ?? change.text("description") ?? "") }
      case "split":
        row.removed = true
        row.parts = change.parts.map { named($0.text("nodeId") ?? "") }
      case "set_progress": row.status = change.text("status")
      case "add_kind":
        row.added = true
        row.hue = (nil, change.text("hue") ?? "")
      case "rename_kind": row.renamed = row.renamed ?? tree.kinds.first { $0.id.utf8.elementsEqual(id.utf8) }?.label
      default: row.hue = (row.hue?.from ?? tree.kinds.first { $0.id.utf8.elementsEqual(id.utf8) }?.hue, change.text("hue") ?? "")
      }
      if !row.drops.isEmpty, let after { row.unlocks = present(after, id) ? after.graph.unlocks(id).count : 0 }
      rows[at] = row
    }
    return rows
  }

  // The fields of a step the set writes otherwise than the copy holds them, by name.
  static func differing(_ was: RoadmapDomain.Step, _ now: RoadmapDomain.Step) -> [String] {
    [("color", was.color != now.color), ("description", was.description != now.description),
     ("label", was.label != now.label), ("links", was.links.map(\.json) != now.links.map(\.json))].filter(\.1).map(\.0)
  }

  public var json: JSON {
    ["steps": .array(steps.map(\.json)), "kinds": .array(kinds.map(\.json)), "rows": .array(rows.map(\.json)),
     "after": ["done": JSON(after.done), "total": JSON(after.total)]]
  }
}

extension ProposalChange {
  // The step or kind a change touches, which is the row a person reads it in: a kind's change its kind's, any other its
  // step's, the step that waits for a link, the step that stays for a merge.
  var touches: (subject: ProposalReview.Row.Subject, id: String) {
    switch op {
    case "add_kind", "rename_kind", "recolor_kind": (.kind, text("kind") ?? text("ref") ?? "")
    default: (.step, text("nodeId") ?? text("ref") ?? "")
    }
  }

  // The row it is read in, byte for byte.
  var touched: [UInt8] { Array((touches.subject.rawValue + " " + touches.id).utf8) }
}

extension ProposalReview.Step {
  var json: JSON {
    ["id": .string(id), "label": .string(label), "color": .string(color), "ord": .string(ord), "mark": .string(mark.rawValue),
     "fields": .array(fields.map(JSON.string)), "done": .bool(done), "follows": .array(follows.map { ["id": .string($0.id), "mark": .string($0.mark.rawValue)] })]
  }
}

extension ProposalReview.Kind {
  var json: JSON {
    ["id": .string(id), "label": .string(label), "hue": .string(hue), "mark": .string(mark.rawValue), "fields": .array(fields.map(JSON.string))]
  }
}

extension ProposalReview.Named {
  public var json: JSON { ["id": .string(id), "label": .string(label), "added": .bool(added)] }

  public init(json: JSON) throws {
    self.init(id: try json.member("id").asString(), label: try json.member("label").asString(), added: try json.member("added").asBool())
  }
}

extension ProposalReview.Row {
  // An applied record's row, whose earlier words are those the device kept as it applied and whose words of now are the
  // step's as it stands, none once it is gone. On a device that kept none, a new name takes the place of the old one, and no
  // earlier description is told.
  func applied(over words: ReplacedWords?, standing: Step?) -> ProposalReview.Row {
    let before = subject == .kind ? words?.kind(id) : words?.step(id)
    var row = self
    row.renamed = renamed.map { _ in before?.label ?? label }
    row.described = described.map { _ in (before?.description ?? "", standing?.description ?? "") }
    return row
  }

  // A row as its facts are written, read back: what changes.json states a row's words of.
  public init(json: JSON) throws {
    let named = { (key: String) throws -> [ProposalReview.Named] in try json.member(key).asArray().map(ProposalReview.Named.init(json:)) }
    let text = { (key: String) throws -> String? in try json.member(key).nullable { try $0.asString() } }
    guard let subject = Subject(rawValue: try json.member("subject").asString()) else { throw JSONError.shape("a row is about a step or a kind") }
    self.init(subject: subject, id: try json.member("id").asString(), label: try json.member("label").asString(),
              ops: try json.member("ops").asArray().map { try $0.asString() }, added: try json.member("added").asBool(),
              removed: try json.member("removed").asBool(), renamed: try text("renamed"),
              described: try json.member("described").nullable { (try $0.member("from").asString(), try $0.member("to").asString()) },
              linksChanged: try json.member("linksChanged").asBool(), kind: try json.member("kind").nullable(ProposalReview.Named.init(json:)),
              requires: try named("requires"), drops: try named("drops"), status: try text("status"), merged: try named("merged"),
              parts: try named("parts"), hue: try json.member("hue").nullable { (try $0.member("from").nullable { try $0.asString() }, try $0.member("to").asString()) },
              cost: try json.member("cost").nullable { cost in
                ProposalReview.Cost(done: try cost.member("done").asBool(), followers: try cost.member("followers").asArray().map {
                  ProposalReview.Cost.Follower(id: try $0.member("id").asString(), label: try $0.member("label").asString(),
                                               follows: try $0.member("follows").asArray().map(ProposalReview.Named.init(json:)))
                })
              },
              unlocks: try json.member("unlocks").nullable { Int(try $0.asInteger()) })
  }

  public var json: JSON {
    ["subject": .string(subject.rawValue), "id": .string(id), "label": .string(label), "ops": .array(ops.map(JSON.string)), "added": .bool(added),
     "removed": .bool(removed), "renamed": .of(renamed), "described": described.map { ["from": .string($0.from), "to": .string($0.to)] } ?? .null,
     "linksChanged": .bool(linksChanged), "kind": kind?.json ?? .null, "requires": .array(requires.map(\.json)), "drops": .array(drops.map(\.json)),
     "status": .of(status), "merged": .array(merged.map(\.json)), "parts": .array(parts.map(\.json)),
     "hue": hue.map { ["from": .of($0.from), "to": .string($0.to)] } ?? .null,
     "cost": cost.map { cost in
       ["done": .bool(cost.done), "followers": .array(cost.followers.map { ["id": .string($0.id), "label": .string($0.label), "follows": .array($0.follows.map(\.json))] })]
     } ?? .null,
     "unlocks": unlocks.map { JSON($0) } ?? .null]
  }
}
