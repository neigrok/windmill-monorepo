import Foundation
import RoadmapDomain

// D-4 A direct write's receipt as the conversation shows it (design, Receipts; packages/api-contract/roadmap/
// coach/receipts.json): one line of at most eight words that states what Coach wrote, made from the receipt's facts and never
// from the model's text. A name too long for the line is cut a word at a time, the part with the most words first and the
// later of two, never to nothing, an ellipsis where it was cut. A receipt whose write was undone reads Undone.
enum CoachReceiptLine {
  static let maxWords = 8

  static var undone: String { String(localized: "Undone", comment: "A Coach receipt whose write was undone") }

  static func words(_ receipt: CoachReceipt, undone: Bool = false) -> String {
    if undone { return Self.undone }
    let step = receipt.label
    let first = receipt.prerequisites.first ?? ""
    switch receipt.change {
    case .drafted:
      let rows: [String: String] = ["label": String(localized: "Name"), "description": String(localized: "Description"), "kind": String(localized: "Kind"),
                                    "requires": String(localized: "Requires"), "opens": String(localized: "Opens"), "links": String(localized: "Links")]
      let fields = receipt.fields.compactMap { rows[$0] }.joined(separator: ", ")
      return String(localized: "Draft updated · \(fields)", comment: "A Coach receipt: the New step form's rows Coach filled, by their names")
    case .completed: return cut([step]) { String(localized: "Marked done · \($0[0])", comment: "A Coach receipt: the step marked done") }
    case .reset: return cut([step]) { String(localized: "Marked not done · \($0[0])", comment: "A Coach receipt: the step marked not done") }
    case .linked:
      return cut([step, first]) { String(localized: "Link added · \($0[0]) needs \($0[1])", comment: "A Coach receipt: the step that waits, and the step it now follows") }
    case .created:
      switch receipt.prerequisites.count {
      case 0: return cut([step]) { String(localized: "Step added · \($0[0])", comment: "A Coach receipt: the new step") }
      case 1: return cut([step, first]) { String(localized: "Step added · \($0[0]) · needs \($0[1])", comment: "A Coach receipt: the new step, and the step it follows") }
      default:
        let more = receipt.prerequisites.count - 1
        return cut([step, first]) {
          String(localized: "Step added · \($0[0]) · needs \($0[1]) +\(more)", locale: .app, comment: "A Coach receipt: the new step, the first step it follows, and how many more")
        }
      }
    case .changed:
      let (fields, items) = (receipt.fields, receipt.items)
      if fields.isEmpty && items.count == 1 { return cut([items[0]]) { String(localized: "Subtask added · \($0[0])", comment: "A Coach receipt: the subtask's words") } }
      if fields.isEmpty {
        return cut([step]) { String(localized: "\(items.count) subtasks added · \($0[0])", locale: .app, comment: "A Coach receipt: how many subtasks, and their step") }
      }
      guard fields.count == 1, items.isEmpty else { return cut([step]) { String(localized: "Step changed · \($0[0])", comment: "A Coach receipt: the step changed") } }
      switch fields[0] {
      case "label": return cut([step]) { String(localized: "Renamed · \($0[0])", comment: "A Coach receipt: the step's new name") }
      case "description": return cut([step]) { String(localized: "Description changed · \($0[0])", comment: "A Coach receipt: the step whose description changed") }
      case "links": return cut([step]) { String(localized: "Links changed · \($0[0])", comment: "A Coach receipt: the step whose web links changed") }
      default: return cut([step]) { String(localized: "Step changed · \($0[0])", comment: "A Coach receipt: the step changed") }
      }
    }
  }

  // The words a line counts: not its separators, nor a count of more.
  static func counted(_ line: String) -> Int {
    line.split(whereSeparator: \.isWhitespace).filter { $0 != "·" && !$0.hasPrefix("+") }.count
  }

  // A line with each of its parts cut, while the whole passes eight words.
  static func cut(_ parts: [String], compose: ([String]) -> String) -> String {
    let words = parts.map { $0.split(whereSeparator: \.isWhitespace).map(String.init) }
    var kept = words.map(\.count)
    func shown() -> [String] { zip(words, kept).map { part, count in part.prefix(count).joined(separator: " ") + (count < part.count ? "…" : "") } }
    while counted(compose(shown())) > maxWords, let most = kept.max(), most > 1, let index = kept.lastIndex(of: most) {
      kept[index] = most - 1
    }
    return compose(shown())
  }
}

// §7 A proposal's words as a person reads them (packages/api-contract/roadmap/coach/changes.json): each row of its review as
// the card's line and the review's section, with its subtitle, the facts under it and its footer; the outcome a decided card
// says; why an Apply wrote nothing; the steps deleted after a suggestion; and the counts the card and the review say. Made
// from the review's facts and never from the model's text.
enum ProposalWords {
  // A row as the card lists it and the review's Changes sets it out.
  struct Section: Equatable {
    struct Detail: Equatable {
      let label: String
      let value: String
    }

    let line: String
    let subtitle: String
    let details: [Detail]
    let footer: String?
  }

  // Words a record keeps, under what they are; the earlier ones are what the change replaced or removed.
  struct Passage: Equatable {
    let label: String
    let text: String
    let isEarlier: Bool
  }

  // What a decided card says, by the state the device shows it in, or Undone once an Undo on the web took something back.
  nonisolated enum Outcome: String {
    case applied, rejected, stale, replaced, undone
  }

  // Why an Apply wrote nothing (11.14b, 11.14d).
  enum Refused: String {
    case arriving = "roadmap-unavailable"
    case gone
  }

  static func section(_ row: ProposalReview.Row, after: (done: Int, total: Int)?, taking words: ReplacedWords?) -> Section {
    let (line, subtitle) = headline(row)
    let footers = [footer(row, after: after), goes(row, words)].compactMap(\.self)
    return Section(line: line, subtitle: subtitle, details: details(row, removes: String(localized: "Removes")), footer: footers.isEmpty ? nil : footers.joined(separator: " "))
  }

  // A row as the record of its Apply says it (F.34): what the change did, with nothing of what it would cost.
  static func record(_ row: ProposalReview.Row) -> Section {
    let (line, subtitle) = headline(row)
    let removed = String(localized: "Removed")
    return Section(line: line, subtitle: row.removed && row.parts.isEmpty ? removed : subtitle, details: details(row, removes: removed), footer: nil)
  }

  // The words a record shows of a row, to read and copy: a rewritten description before and now, the links a change of them
  // replaced, and of each step that went, removed or folded into another, its description, its note, its subtasks and its
  // links, each by its name and its address.
  static func passages(_ row: ProposalReview.Row, _ words: ReplacedWords?) -> [Passage] {
    let before = String(localized: "Before", comment: "A record's section: the description as it stood before the change")
    let links = { (links: [Step.Link]) in links.flatMap { [$0.label, $0.url] }.filter { !$0.isEmpty }.joined(separator: "\n") }

    var passages: [Passage] = []
    if let described = row.described {
      passages.append(Passage(label: before, text: described.from, isEarlier: true))
      passages.append(Passage(label: String(localized: "Now", comment: "A record's section: the description the change wrote"), text: described.to, isEarlier: false))
    }
    if !row.removed, let held = words?.step(row.id) {
      passages.append(Passage(label: "\(String(localized: "Links")) · \(before)", text: links(held.shared), isEarlier: true))
    }

    let gone = row.removed ? [row.id] : row.merged.map(\.id)
    for held in gone.compactMap({ words?.step($0) }) {
      let parts = [(String(localized: "Description"), held.description), (String(localized: "Note"), held.note),
                   (String(localized: "Subtasks"), held.subtasks.joined(separator: "\n")), (String(localized: "Links"), links(held.shared + held.links))]
      passages += parts.map { Passage(label: row.removed ? $0 : "\(held.label) · \($0)", text: $1, isEarlier: true) }
    }
    return passages.filter { !$0.text.isEmpty }
  }

  static func names(_ steps: [ProposalReview.Named]) -> String { steps.map(\.label).formatted(.list(type: .and).locale(.app)) }

  static func headline(_ row: ProposalReview.Row) -> (String, String) {
    let step = row.label
    if row.subject == .kind {
      if row.added { return (String(localized: "Add the kind \(step)", comment: "A proposal's change: a new kind, by its name"), String(localized: "New kind")) }
      if row.renamed == step { return (String(localized: "Rename a kind to \(step)", comment: "An applied proposal's change on a phone that did not apply it: the kind's new name"), String(localized: "Kind renamed")) }
      if let from = row.renamed {
        return (String(localized: "Rename the kind \(from) to \(step)", comment: "A proposal's change: a kind's old name and its new one"), String(localized: "Kind renamed"))
      }
      return (String(localized: "Recolor \(step)", comment: "A proposal's change: the kind given another colour"), String(localized: "Kind recolored"))
    }
    if row.added { return (String(localized: "Add \(step)", comment: "A proposal's change: a new step, by its name"), String(localized: "New step")) }
    if !row.parts.isEmpty {
      return (String(localized: "Split \(step) into \(row.parts.count) steps", locale: .app, comment: "A proposal's change: the step split, and into how many"),
              String(localized: "Split into \(row.parts.count) steps", locale: .app, comment: "A proposal's section: how many steps the step becomes"))
    }
    if row.removed { return (String(localized: "Remove \(step)", comment: "A proposal's change: the step removed"), String(localized: "Remove step")) }
    if let merged = row.merged.first?.label {
      return (String(localized: "Merge \(merged) into \(step)", comment: "A proposal's change: the step folded in, and the step it folds into"),
              String(localized: "Takes in \(merged)", comment: "A proposal's section: the step folded into this one"))
    }
    if !row.requires.isEmpty || !row.drops.isEmpty {
      let subtitle = String(localized: "Requires changed")
      if row.requires.count == 1, let first = row.requires.first {
        return (first.added ? String(localized: "\(step) follows the new step", comment: "A proposal's change: the step that comes to follow a step the proposal adds")
                : String(localized: "\(step) follows \(first.label)", comment: "A proposal's change: the step, and the step it comes to follow"), subtitle)
      }
      if row.requires.count == 2 { return (String(localized: "\(step) follows both", comment: "A proposal's change: the step that comes to follow two steps"), subtitle) }
      if row.requires.count > 2 {
        return (String(localized: "\(step) follows \(row.requires.count) steps", locale: .app, comment: "A proposal's change: the step, and how many steps it comes to follow"), subtitle)
      }
      if row.drops.count == 1, let drop = row.drops.first {
        return (String(localized: "\(step) no longer follows \(drop.label)", comment: "A proposal's change: the step, and the step it stops following"), subtitle)
      }
      return (String(localized: "\(step) no longer follows \(row.drops.count) steps", locale: .app, comment: "A proposal's change: the step, and how many steps it stops following"), subtitle)
    }
    if row.renamed == step { return (String(localized: "Rename a step to \(step)", comment: "An applied proposal's change on a phone that did not apply it: the step's new name"), String(localized: "Renamed")) }
    if let from = row.renamed {
      return (String(localized: "Rename \(from) to \(step)", comment: "A proposal's change: a step's old name and its new one"), String(localized: "Renamed"))
    }
    if row.described != nil {
      return (String(localized: "Rewrite \(step)’s description", comment: "A proposal's change: the step whose description it rewrites"), String(localized: "Description rewritten"))
    }
    if row.linksChanged { return (String(localized: "Change \(step)’s links", comment: "A proposal's change: the step whose web links it changes"), String(localized: "Links changed")) }
    if let kind = row.kind {
      return (String(localized: "Move \(step) to \(kind.label)", comment: "A proposal's change: the step, and the kind it comes to wear"), String(localized: "Kind changed"))
    }
    if row.status == "complete" { return (String(localized: "Mark \(step) done", comment: "A proposal's change: the step marked done"), String(localized: "Marked done")) }
    return (String(localized: "Mark \(step) not done", comment: "A proposal's change: the step marked not done"), String(localized: "Marked not done"))
  }

  // The facts under a row's section, each a label and its value, in the order a person reads them: every fact Apply writes that
  // the row's line does not say already. A fact with no value of its own is its words alone, with an empty value.
  // `removes` leads a link that goes: a suggestion removes it, and a record has.
  static func details(_ row: ProposalReview.Row, removes: String) -> [Section.Detail] {
    let (_, subtitle) = headline(row)
    var said: [Section.Detail] = []
    guard row.subject == .step else {
      let recolored = String(localized: "Kind recolored")
      if !row.added, row.hue != nil, subtitle != recolored { said.append(Section.Detail(label: recolored, value: "")) }
      return said
    }
    if let kind = row.kind { said.append(Section.Detail(label: String(localized: "Kind"), value: kind.label)) }
    if !row.requires.isEmpty { said.append(Section.Detail(label: String(localized: "Requires"), value: names(row.requires))) }
    for drop in row.drops {
      said.append(Section.Detail(label: removes, value: String(localized: "Link from \(drop.label)", comment: "A proposal's section: the link it removes, by the step it comes from")))
    }
    if let renamed = row.renamed, renamed != row.label { said.append(Section.Detail(label: String(localized: "Was"), value: renamed)) }
    let links = String(localized: "Links changed")
    if row.linksChanged, subtitle != links { said.append(Section.Detail(label: links, value: "")) }
    if !row.merged.isEmpty { said.append(Section.Detail(label: String(localized: "Takes in"), value: names(row.merged))) }
    if !row.parts.isEmpty { said.append(Section.Detail(label: String(localized: "Becomes"), value: names(row.parts))) }
    let marked = row.status.map { $0 == "complete" ? String(localized: "Marked done") : String(localized: "Marked not done") }
    if let marked, subtitle != marked { said.append(Section.Detail(label: String(localized: "Progress"), value: marked)) }
    if row.cost?.done == true { said.append(Section.Detail(label: String(localized: "Progress"), value: String(localized: "Your Done mark goes"))) }
    for follower in row.cost?.followers ?? [] {
      let value = follower.follows.isEmpty ? String(localized: "Follows no step")
        : String(localized: "Follows \(names(follower.follows))", comment: "A removal's section: what a step that followed the removed step follows once it has gone")
      said.append(Section.Detail(label: follower.label, value: value))
    }
    return said
  }

  // What a row's section says under its facts: what removing a step leaves of the roadmap, or what removing a link costs.
  static func footer(_ row: ProposalReview.Row, after: (done: Int, total: Int)?) -> String? {
    if row.subject == .step, row.removed, row.cost != nil, let after {
      return String(localized: "The roadmap would read \(after.done) of \(after.total) done.", locale: .app, comment: "A removal's section: how far the roadmap would be once the step has gone")
    }
    guard !row.drops.isEmpty else { return nil }
    let loses = row.drops.count == 1 ? String(localized: "Removing this link loses no progress.") : String(localized: "Removing these links loses no progress.")
    guard let unlocks = row.unlocks else { return loses }
    let after = switch unlocks {
    case 0: String(localized: "\(row.label) unlocks nothing.", comment: "A proposal's section: the step that leads to no step once its link goes")
    case 1: String(localized: "\(row.label) unlocks 1 step.", comment: "A proposal's section: the step that leads to one step")
    default: String(localized: "\(row.label) unlocks \(unlocks) steps.", locale: .app, comment: "A proposal's section: the step, and how many steps it leads to")
    }
    return loses + " " + after
  }

  static func outcome(_ outcome: Outcome) -> String {
    switch outcome {
    case .applied: String(localized: "Applied")
    case .rejected: String(localized: "Rejected")
    case .stale: String(localized: "The roadmap changed since. Nothing was applied.")
    case .replaced: String(localized: "A newer suggestion replaced this one. Nothing was applied.")
    case .undone: String(localized: "Undone")
    }
  }

  static func refused(_ refused: Refused) -> String {
    switch refused {
    case .arriving: String(localized: "Your roadmap is still arriving on this phone. Apply again in a moment.")
    case .gone: String(localized: "The roadmap was deleted elsewhere. Nothing was applied.")
    }
  }

  static func deleted(_ steps: [ProposalReview.Named]) -> String {
    if steps.count == 1, let step = steps.first {
      return String(localized: "\(step.label) was deleted after this suggestion. Ask Coach for a new one.", comment: "A review's band: the one step its changes name that was deleted since")
    }
    return String(localized: "\(names(steps)) were deleted after this suggestion.", comment: "A review's band: the steps its changes name that were deleted since")
  }

  static func count(_ count: Int) -> String {
    count == 1 ? String(localized: "1 suggested change") : String(localized: "\(count) suggested changes", locale: .app, comment: "A proposal's title on its card and its review: how many changes it suggests")
  }

  // What stands under the roadmap's name in the review: how many changes are suggested, or in a record how many were made.
  static func title(_ proposal: RoadmapCoach.Proposal) -> String {
    let changes = proposal.rows.count
    if !proposal.isRecord { return count(changes) }
    return String(localized: "\(changes) changes applied", locale: .app, comment: "The title of an applied proposal's record: how many changes it made")
  }

  // What goes with each step a change removes or folds into another, before Apply: its note, its subtasks and its links.
  static func goes(_ row: ProposalReview.Row, _ words: ReplacedWords?) -> String? {
    if row.removed { return words?.step(row.id).map(RoadmapModel.Belongings.init(of:)).flatMap(DeleteQuestion.goes) }
    let folded = row.merged.compactMap { merged -> String? in
      guard let held = words?.step(merged.id), let listed = DeleteQuestion.listed(RoadmapModel.Belongings(of: held)) else { return nil }
      return String(localized: "Not kept: \(held.label)’s \(listed.things).", comment: "A merge's section: the step folded into another, and what the phone's person kept beside it, as note and 2 subtasks")
    }
    return folded.isEmpty ? nil : folded.joined(separator: " ")
  }

  static func more(_ count: Int) -> String {
    String(localized: "and \(count) more", locale: .app, comment: "A proposal's card: how many of its changes it lists no line of")
  }
}
