import DomainKit
import SyncCore

// Roadmap Coach §6.2 and Roadmap · iOS 05.1 to 05.15: the New step form's draft as plain data, the form's own rules over it,
// and `draft_step`, the ability that fills it. A call fills the draft as the person's hand does and writes nothing to the
// roadmap: the person reviews the form, and its Create is the write. The form and Coach keep one set of rules, so Coach sets
// only what the person could.

// What the New step form sets of a step before Create writes it: its name as typed, its description, the hue it wears, the
// steps it requires and the steps it opens, in the order chosen, and the links it shares. The Roadmap row, which the form
// keeps beside them, is no part of it: no call fills it.
public struct StepDraftFields: Equatable, Sendable {
  // The two sides a step is placed from, each a list of steps: the ones it requires, and the ones it opens.
  public enum Side: String, Sendable {
    case requires, opens
  }

  public var label: String
  public var description: String
  public var color: String
  public var requires: [String]
  public var opens: [String]
  public var links: [Step.Link]

  public init(label: String = "", description: String = "", color: String, requires: [String] = [], opens: [String] = [], links: [Step.Link] = []) {
    self.label = label
    self.description = description
    self.color = color
    self.requires = requires
    self.opens = opens
    self.links = links
  }

  public func chosen(_ side: Side) -> [String] { side == .requires ? requires : opens }

  // The steps a link of `step` would close a loop through, over the roadmap as the draft would leave it, `step` itself left
  // out: a step cannot require what comes after the steps it opens, nor open what comes before the steps it requires. The
  // domain's `effects` read over the draft's two sides, in the roadmap's order.
  public func blocked(_ side: Side, of step: String, over graph: FollowGraph) -> [String] {
    let loops = EffectsRead(graph, ids: [step], links: EffectsRead.Links(requires: requires, opens: opens)).loops
    return ((side == .requires ? loops?.requires : loops?.opens) ?? []).filter { !$0.utf8.elementsEqual(step.utf8) }
  }

  // The first step the draft chose that closes a loop, `requires` before `opens`, and its side: what the form's Create is
  // refused by, and names. A step on both sides closes one.
  public func closing(of step: String, over graph: FollowGraph) -> (step: String, side: Side)? {
    for side in [Side.requires, .opens] {
      let loops = blocked(side, of: step, over: graph)
      if let first = chosen(side).first(where: { chosen in loops.contains { $0.utf8.elementsEqual(chosen.utf8) } }) { return (first, side) }
    }
    return nil
  }

  // Whether the form's link form takes an address, as the domain stores it, trimmed: `http` or `https`, in any case, then a
  // host, what comes before the first `/`, `?` or `#`, less a user's `…@` and a port, that is not empty and holds no white
  // space and no `%`.
  public static func takes(address url: String) -> Bool {
    let folded = url.utf8.prefix(8).map { (0x41...0x5A).contains($0) ? $0 | 0x20 : $0 }
    guard let scheme = ["https://", "http://"].first(where: { folded.starts(with: $0.utf8) }) else { return false }
    let authority = url.unicodeScalars.dropFirst(scheme.utf8.count).prefix { !["/", "?", "#"].contains($0) }
    let host = (authority.lastIndex(of: "@").map { authority[authority.index(after: $0)...] } ?? authority).prefix { $0 != ":" }
    return !host.isEmpty && !host.contains { $0 == "%" || TextSpec.isBlank(String($0)) }
  }
}

extension Step.Link: Equatable {
  public static func == (a: Step.Link, b: Step.Link) -> Bool {
    a.url.utf8.elementsEqual(b.url.utf8) && a.label.utf8.elementsEqual(b.label.utf8)
  }
}

// The open New step form a Coach turn fills: the roadmap it writes to, the id its new step takes, and its draft as it stands.
public struct DraftedStep: Equatable, Sendable {
  public let treeId: String
  public let step: String
  public var fields: StepDraftFields

  public init(treeId: String, step: String, fields: StepDraftFields) {
    self.treeId = treeId
    self.step = step
    self.fields = fields
  }
}

public enum DraftStep {
  public static let name = "draft_step"

  // A field the call can fill, in the form's order and as the call names it.
  public enum Field: String, CaseIterable, Sendable {
    case label, description, kind, requires, opens, links
  }

  // A call taken: the draft as it leaves it, and the fields whose value it changed, in the form's order.
  public struct Fill: Equatable, Sendable {
    public let fields: StepDraftFields
    public let filled: [Field]

    // What the call answers the model.
    public var result: JSON { ["filled": .array(filled.map { .string($0.rawValue) })] }
  }

  // §6.2: the call checked in its order, the first failure refusing it whole, over the standing roadmap and the draft of the
  // form the turn was asked from, none once the form has closed.
  public static func answer(_ input: JSON, over standing: StandingRoadmaps, draft: DraftedStep?) -> Result<Fill, CoachRefusal> {
    guard let draft else { return .failure(CoachRefusal(.noDraft)) }
    let call: Call
    do { call = try Call(input) } catch { return .failure(CoachRefusal(.invalidInput)) }
    do throws(CoachRefusal) { return .success(try call.fill(draft, over: standing)) } catch { return .failure(error) }
  }

  // The draft as the turn tells it beside the context (§8): in the call's own shape, its kind the choice of the form's Kind
  // list it wears, by the id of the named kind that owns its hue or else by the hue's name.
  public static func context(_ draft: DraftedStep, over standing: StandingRoadmaps) -> JSON {
    let choices = (try? standing.open(draft.treeId, about: draft.treeId)).map(Self.choices(of:)) ?? []
    let kind = choices.first { $0.hue.utf8.elementsEqual(draft.fields.color.utf8) }?.name ?? draft.fields.color
    return ["treeId": .string(draft.treeId), "label": .string(draft.fields.label), "description": .string(draft.fields.description),
            "kind": .string(kind), "requires": .array(draft.fields.requires.map(JSON.string)), "opens": .array(draft.fields.opens.map(JSON.string)),
            "links": .array(draft.fields.links.map(\.json))]
  }

  // The six kinds the form's Kind list offers (Roadmap · iOS 05.2, the legend's `choices`): each named kind the legend shows,
  // by its id, then each other hue, by its name; and the hue each wears.
  static func choices(of roadmap: StandingRoadmap) -> [(name: String, hue: String)] {
    let named = roadmap.kinds.filter { !$0.label.isEmpty }
    let others = RoadmapRules.hues.filter { hue in !named.contains { $0.hue.utf8.elementsEqual(hue.utf8) } }
    return named.map { ($0.id, $0.hue) } + others.map { ($0, $0) }
  }

  // A call as it names each field: none it leaves out; a list without a step named twice.
  struct Call {
    let treeId: String
    let label: String?
    let description: String?
    let kind: String?
    let requires: [String]?
    let opens: [String]?
    let links: [(url: String, label: String?)]?

    init(_ input: JSON) throws {
      let distinct = { (ids: [String]?) -> [String]? in
        var named = Set<[UInt8]>()
        return ids?.filter { named.insert(Array($0.utf8)).inserted }
      }
      treeId = try input.text("treeId")
      label = try input.text(ifAny: "label")
      description = try input.text(ifAny: "description")
      kind = try input.text(ifAny: "kind")
      requires = distinct(try input.texts(ifAny: "requires"))
      opens = distinct(try input.texts(ifAny: "opens"))
      links = try input["links"]?.asArray().map { (url: try $0.text("url"), label: try $0.text(ifAny: "label")) }
    }

    func fill(_ draft: DraftedStep, over standing: StandingRoadmaps) throws(CoachRefusal) -> Fill {
      let roadmap = try standing.writable(treeId, about: draft.treeId, naming: (requires ?? []) + (opens ?? []))
      guard label != nil || description != nil || kind != nil || requires != nil || opens != nil || links != nil else { throw CoachRefusal(.invalidInput) }
      if let label, TextSpec.isBlank(label) { throw CoachRefusal(.invalidInput) }
      let addresses = (links ?? []).flatMap { (link: (url: String, label: String?)) -> [(String?, TextSpec)] in
        [(link.url, RoadmapSpecs.linkUrl), (link.label, RoadmapSpecs.linkLabel)]
      }
      let texts = [(label, RoadmapSpecs.label), (description, RoadmapSpecs.description)] + addresses
      if let code = CoachRefusal.Code(refusing: texts) ?? ((links?.count ?? 0) > RoadmapSpecs.links.max ? .overLimit : nil) { throw CoachRefusal(code) }
      let shared = links?.map { Step.Link(url: RoadmapSpecs.linkUrl.normalised($0.url), label: $0.label ?? "") }
      if shared?.contains(where: { !StepDraftFields.takes(address: $0.url) }) == true { throw CoachRefusal(.addressNotAllowed) }
      var color: String?
      if let kind {
        guard let choice = DraftStep.choices(of: roadmap).first(where: { $0.name.utf8.elementsEqual(kind.utf8) }) else { throw CoachRefusal(.unknownKind, kind) }
        color = choice.hue
      }
      let own = { (id: String) in id.utf8.elementsEqual(draft.step.utf8) }
      if let unknown = ((requires ?? []) + (opens ?? [])).first(where: { own($0) || roadmap.shown($0) == nil }) { throw CoachRefusal(.unknownStep, unknown) }
      let before = draft.fields
      let after = StepDraftFields(label: label ?? before.label, description: description ?? before.description, color: color ?? before.color,
                                  requires: requires ?? before.requires, opens: opens ?? before.opens, links: shared ?? before.links)
      if let closing = after.closing(of: draft.step, over: roadmap.graph) { throw CoachRefusal(.closesCycle, closing.step) }
      let filled = Field.allCases.filter { field in
        switch field {
        case .label: label != nil && !after.label.utf8.elementsEqual(before.label.utf8)
        case .description: description != nil && !after.description.utf8.elementsEqual(before.description.utf8)
        case .kind: kind != nil && !after.color.utf8.elementsEqual(before.color.utf8)
        case .requires: requires != nil && after.requires != before.requires
        case .opens: opens != nil && after.opens != before.opens
        case .links: links != nil && after.links != before.links
        }
      }
      guard !filled.isEmpty else { throw CoachRefusal(.noChange) }
      return Fill(fields: after, filled: filled)
    }
  }
}
