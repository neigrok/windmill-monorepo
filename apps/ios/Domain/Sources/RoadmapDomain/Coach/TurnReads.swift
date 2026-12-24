import DomainKit
import SyncAPI
import SyncCore

// Roadmap Coach §5: what a turn has read of the person's roadmaps, as its tool host keeps it, for the two rules its writes
// and its proposals are held to by it. The stamps of the registers its reads returned (`seen`): a proposal stands on none
// that has moved since (§7). And each step's words as its reads answered them (`words`), the description and the web links a
// write replaces whole: none is replaced that the turn has not read in full as it stands (§6, rule 9). What the turn wrote
// itself is noted as read.

// A step's words the turn has read, each field where a read answered it.
public struct StepWords: Sendable {
  public let tree: String
  public let step: String
  public private(set) var description: String?
  public private(set) var links: [JSON]?

  public init(tree: String, step: String, description: String? = nil, links: [JSON]? = nil) {
    self.tree = tree
    self.step = step
    self.description = description
    self.links = links
  }

  public var json: JSON {
    var form: JSON.Object = ["tree": .string(tree), "step": .string(step)]
    if let description { form["description"] = .string(description) }
    if let links { form["links"] = .array(links) }
    return .object(form)
  }

  // The words with those one line of a read gives of the step (§5.1): a value sent in parts (§5.2) goes on from the parts
  // before it, and a summary that is not cut is the whole description.
  func reading(_ line: JSON) -> StepWords {
    let part = (try? line["part"]?.asInteger()) ?? 1
    var words = self
    if let summary = try? line["summary"]?.asString(), summary.unicodeScalars.count <= StandingRoadmap.summaryScalars { words.description = summary }
    if let text = try? line["description"]?.asString() { words.description = part == 1 ? text : (description ?? "") + text }
    if let shown = try? line["links"]?.asArray() { words.links = part == 1 ? shown : (links ?? []) + shown }
    return words
  }

  // The words with those one of the room's acts wrote, as the domain stores them.
  func written(by act: RoomAct) -> StepWords {
    let changes: RoadmapStep.Changes
    switch act {
    case .changeStep(let act): changes = act.changes
    case .createStep(let act): changes = act.step
    case .mark, .addSubtask, .changePrerequisites: return self
    }
    var words = self
    if let description = changes.description { words.description = description }
    if let links = changes.links { words.links = links.map(\.json) }
    return words
  }
}

public struct TurnReads: Sendable {
  public private(set) var seen: [RecordStamps]
  public private(set) var words: [StepWords]
  // Where the words of each step stand in `words`, by its roadmap and its id.
  private var places: ByText<Int>

  public init(seen: [RecordStamps] = [], words: [StepWords] = []) {
    self.seen = seen
    self.words = words
    places = ByText(words.enumerated().map { (Self.key($1.tree, $1.step), $0) }) { _, last in last }
  }

  static func key(_ treeId: String, _ step: String) -> [UInt8] { Array((treeId + " " + step).utf8) }

  // One read of the roadmap `treeId`, noted. Of each step it answered, in a line of `steps` or as a completion: the stamps of
  // its record's life and every field, of its mark and of the life of each link into it, and its words. Of a roadmap whose
  // header it answered, its kinds' stamps. The stamps are the copy's, in the order it holds them. A read of no one roadmap
  // notes nothing.
  public mutating func note(_ answer: JSON, of treeId: String?, over standing: StandingRoadmaps) {
    guard let treeId else { return }
    let lines = ["steps", "completed"].flatMap { (try? answer[$0]?.asArray()) ?? [] }.compactMap { line in
      (try? line.text("id")).map { (id: $0, line: line) }
    }
    see(Set(lines.map { Array($0.id.utf8) }), kinds: answer["tree"] != nil, of: treeId, over: standing)
    for (id, line) in lines { hold(words(of: id, in: treeId).reading(line)) }
  }

  // A direct write of the turn that landed, noted as a read of the step it wrote, over the roadmaps as it left them.
  mutating func note(_ acts: [RoomAct], of step: String, in treeId: String, over standing: StandingRoadmaps) {
    see([Array(step.utf8)], kinds: false, of: treeId, over: standing)
    hold(acts.reduce(words(of: step, in: treeId)) { $0.written(by: $1) })
  }

  // §6 rule 9: whether a write that gives a step of `roadmap` this description or these web links replaces some that stand and
  // that the turn has not read in full as they stand.
  func replacesUnread(_ roadmap: StandingRoadmap, _ step: String, description: JSON? = nil, links: JSON? = nil) -> Bool {
    let stands = roadmap.step(step, fields: [.description, .links])
    let read = words(of: step, in: roadmap.tree.id)
    let unread = { (sent: JSON?, stood: JSON?, read: JSON?, empty: JSON) in sent != nil && stood != empty && sent != stood && read != stood }
    return unread(description, stands["description"], read.description.map { .string($0) }, "")
      || unread(links, stands["links"], read.links.map { .array($0) }, [])
  }

  private func words(of step: String, in treeId: String) -> StepWords {
    places[Self.key(treeId, step)].map { words[$0] } ?? StepWords(tree: treeId, step: step)
  }

  private mutating func hold(_ read: StepWords) {
    guard read.description != nil || read.links != nil else { return }
    let key = Self.key(read.tree, read.step)
    if let place = places[key] { words[place] = read; return }
    places[key] = words.count
    words.append(read)
  }

  private mutating func see(_ steps: Set<[UInt8]>, kinds: Bool, of treeId: String, over standing: StandingRoadmaps) {
    let (tree, overlay) = (ScopeRef.tree(treeId).description, ScopeRef.overlay(treeId).description)
    let answered = { (id: JSON) in (try? id.asString()).map { steps.contains(Array($0.utf8)) } ?? false }
    seen += standing.stamps.filter { record in
      if record.scope == overlay { return record.t == StepMark.type && answered(record.id) }
      guard record.scope == tree else { return false }
      switch record.t {
      case RoadmapStep.type: return answered(record.id)
      case RoadmapLink.type: return ((try? record.id.asArray()) ?? []).last.map(answered) ?? false
      case RoadmapKind.type: return kinds
      default: return false
      }
    }
  }
}
