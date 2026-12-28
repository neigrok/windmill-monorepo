import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncObservation

// The guide's page (Roadmap · iOS 08.1 to 08.5): in Roadmap Details the open roadmap's guide, read with the guide of the
// folder it is in and those of the roadmaps above it, and from a folder's menu that folder's, which every roadmap in it
// reads first (FI.4). The domain reads it from the phone's copy, and it is written on the same page from one draft, saved
// once through the room's write door. Saving a blank draft removes the guide. A draft holding the person's words keeps its
// sheet open on what it last read of a roadmap or a folder deleted meanwhile, here or by another device, until Save or
// Discard; a folder's then says that it cannot be saved, and offers its words to copy.
@Observable @MainActor
final class GuideSheet: Identifiable {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // The gesture that started a draft, as its event names it: the bar's Edit, or Add Guide on a roadmap with none.
  enum Via: String {
    case edit, add
  }

  // What the guide is of: the roadmap the room has open, or a folder.
  enum Subject {
    case roadmap(DomainKit.ID<RoadmapEntry>), folder(DomainKit.ID<RoadmapFolder>)
  }

  // The guide as the phone's copy holds it, and those read with it from above, a folder's having none.
  struct Read {
    let text: String
    let above: [Guide]
  }

  unowned let room: RoadmapModel
  private(set) var subject: Subject
  // The folder was deleted under the person's words, which can be copied and saved no more.
  private(set) var isGone = false
  // The guide as the page last read it: as it stands, and what it held once its roadmap or its folder does not.
  private(set) var read: Read
  // The draft while the page writes; none while it reads.
  private(set) var draft: GuideDraft? {
    didSet {
      // The words went, saved or let go: a link that waited on them is followed.
      if draft == nil, oldValue != nil { room.root.links?.followPending(in: room.root) }
    }
  }
  // The guide this page has just written, which it reads until the phone's copy is read again and holds it (the note's
  // screen keeps what it opened on the same way while it leaves).
  private var lastWrite: String?
  // Discard draft? stands over Cancel.
  var asksDiscard = false

  // None for a roadmap that is not the open one, or a folder the phone does not hold.
  init?(of subject: Subject, in room: RoadmapModel) {
    guard let read = Self.read(subject, in: room) else { return nil }
    self.room = room
    self.subject = subject
    self.read = read
  }

  static func read(_ subject: Subject, in room: RoadmapModel) -> Read? {
    switch subject {
    case .roadmap(let tree):
      guard let shown = room.shown, shown.id == tree else { return nil }
      return Read(text: shown.tree.meta?.guide ?? "", above: shown.guidesAbove)
    case .folder(let id):
      return room.account.folders.readAs(id.description).map { Read(text: $0.guide, above: []) }
    }
  }

  // The guide as it stands, while its roadmap is the open one or its folder is there.
  var standing: Read? { Self.read(subject, in: room) }

  // The guide itself, as the phone's copy holds it or as this page has just written it.
  var text: String { lastWrite ?? read.text }

  // A guide of blanks alone is no guide.
  var written: Bool { !TextSpec.isBlank(text) }

  var above: [Guide] { read.above }

  // Edit, or Add Guide: the page writes, from the guide as it stands.
  func edit(via gesture: Via) {
    guard standing != nil, draft == nil else { return }
    draft = GuideDraft(text)
    tell(["step": "edit", "via": gesture.rawValue])
  }

  // What is typed, all of it: a draft that goes past the limit is refused there, as the footer then says, and told once
  // each time it goes over.
  func type(_ typed: String) {
    guard var draft, draft.text != typed else { return }
    let fitted = draft.fits
    draft.text = typed
    self.draft = draft
    if fitted && !draft.fits { tell(["step": "tooLong"]) }
  }

  // Save, offered on a changed draft that fits: the draft's one write. Written, the page reads what it wrote, and a draft
  // begun from a guide another device has since replaced is told as a conflict, as the web tells it; refused or failed, the
  // draft stays as it was typed, told by why, a roadmap or a folder the phone holds deleted among them.
  func save() {
    guard let draft, draft.changed, draft.fits, !isGone else { return }
    let replaced = draft.base != text
    let written = switch subject {
    case .roadmap(let tree): room.write(WriteRoadmap(tree: tree, guide: draft.saved), as: "guide")
    case .folder(let folder): room.write(ChangeFolder(folder: folder, guide: draft.saved), as: "guide")
    }
    switch written {
    case .committed:
      (self.draft, lastWrite) = (nil, draft.saved)
      room.feel(.success)
      tell(["step": "save", "outcome": draft.saved.isEmpty ? "cleared" : "saved", "length": draft.lengthBucket])
      if replaced { tell(["step": "conflict"]) }
    case .unchanged: self.draft = nil
    case .refused:
      tell(["step": "save", "outcome": "failed", "length": draft.lengthBucket, "reason": "refused"])
    case .failed:
      tell(["step": "save", "outcome": "failed", "length": draft.lengthBucket, "reason": "device"])
    case .overtaken:
      tell(["step": "save", "outcome": "failed", "length": draft.lengthBucket, "reason": "account-changed"])
    }
  }

  // Copy, in Save's place once the folder is gone: the words go to the clipboard, and the draft stays as it is.
  func copy() {
    guard let draft else { return }
    room.clipboard.copy(draft.text)
    room.feel(.success)
    tell(["step": "copy"])
  }

  // Cancel: a changed draft asks once, and an unchanged one goes with nothing written.
  func cancel() {
    guard let draft else { return }
    guard !draft.changed else {
      asksDiscard = true
      return
    }
    self.draft = nil
    tell(["step": "cancel"])
  }

  // Discard, the question's one answer: the draft goes with nothing written, and the sheet with it where the roadmap is not
  // the open one, or the folder is gone.
  func discard() {
    draft = nil
    tell(["step": "discard"])
    if standing == nil { leave() }
  }

  // The sheet the page stands in goes: Roadmap Details, or the folder's guide's own.
  func leave() {
    switch subject {
    case .roadmap: room.details = nil
    case .folder: room.folders.guide = nil
    }
  }

  // Each step of the page is told, a folder's guide's as the folder's.
  func tell(_ step: [String: String]) {
    let told = switch subject {
    case .roadmap: step
    case .folder: step.merging(["target": "folder"]) { step, _ in step }
    }
    room.telemetry.event("roadmap_guide", properties: told)
  }

  // The room read the phone's copy anew (Roadmap on the sync engine §6), a guide this page wrote included. While the
  // roadmap or the folder stands the page reads its guide as it is now, and a draft holding no change starts again from it,
  // so the field shows what another device wrote; one that holds a change keeps the person's words, which its save writes
  // over the guide. A folder's page goes on with the folder it is read as now, its elder where another device merged the
  // two. Once it does not stand the page stays on what it last read, and a folder's says so once.
  func follow() {
    if case .folder(let folder) = subject, let now = room.folders.folder(folder.description) {
      subject = .folder(DomainKit.ID(RecordID(now.id)))
    }
    guard let standing else {
      guard case .folder = subject, !isGone, draft?.changed == true else { return }
      isGone = true
      room.say(Self.folderGone)
      return tell(["step": "gone"])
    }

    read = standing
    lastWrite = nil
    guard let draft, !draft.changed, draft.base != text else { return }
    self.draft = GuideDraft(text)
  }

  static var folderGone: String {
    String(localized: "The folder was deleted elsewhere. Copy your words to keep them.",
           comment: "A folder's guide being written, once another device deleted the folder: why the words cannot be saved, over the Copy button")
  }

  // What VoiceOver reads of Guides in Roadmap Details: how many guides of the roadmaps above apply too.
  static func spoken(above count: Int) -> String {
    String(localized: "Guides, +\(count) from above", locale: .app,
           comment: "VoiceOver's label of Guides in Roadmap Details: how many guides of the roadmaps above the roadmap apply too")
  }
}

// A guide as its editor writes it (08.3, 08.4): the text typed over the guide it started from, every character kept but
// a NUL, which a guide cannot hold and which draws nothing (the web's `heldText` drops it too), counted as the domain
// counts a guide. The counter shows from 4,500 of the domain's 5,000 characters; past them it counts the excess, and
// nothing is written until the text fits. Blanks against no guide are no change, and a blank draft saves no guide.
struct GuideDraft: Equatable {
  static let countedFrom = 4_500

  let base: String
  var text: String {
    didSet {
      guard text.unicodeScalars.contains("\u{0}") else { return }
      text = String(String.UnicodeScalarView(text.unicodeScalars.filter { $0 != "\u{0}" }))
    }
  }

  init(_ base: String) {
    self.base = base
    text = base
  }

  var length: Int { RoadmapSpecs.guide.measure(text) }
  var fits: Bool { length <= RoadmapSpecs.guide.max }
  var changed: Bool { text != base && (!TextSpec.isBlank(text) || !TextSpec.isBlank(base)) }
  var saved: String { TextSpec.isBlank(text) ? "" : text }

  // What the footer counts, from 4,500 characters: what the guide may still hold, or how far past its limit the draft is.
  var count: String? {
    guard length >= Self.countedFrom else { return nil }
    let limit = RoadmapSpecs.guide.max
    if fits {
      return String(localized: "\(limit - length) left", locale: .app, comment: "The guide's counter from 4,500 characters: how many more it may hold")
    }
    return String(localized: "\(length - limit) over", locale: .app, comment: "The guide's counter past its 5,000 characters: how many too many")
  }

  // The saved guide's length as an event carries it, in the web's buckets (`guideLengthBucket`).
  var lengthBucket: String {
    let saved = TextSpec.isBlank(text) ? 0 : length
    if saved < 1 { return "0" }
    if saved <= 500 { return "1-500" }
    if saved <= 2_000 { return "501-2000" }
    return saved <= Self.countedFrom ? "2001-4500" : "4501-5000"
  }
}

extension RoadmapModel.OpenRoadmap {
  // The guides from above this roadmap: first that of the folder it is in, then those of the roadmaps above it, nearest
  // first, so the guide the person writes stands before them (08.5), and equals in id byte order, as the domain orders them.
  var guidesAbove: [Guide] {
    let above = guides.compactMap { (guide: Guide) -> (guide: Guide, distance: Int)? in
      switch guide.source {
      case .folder: (guide, 0)
      case .roadmap(_, let distance): distance > 0 ? (guide, distance) : nil
      }
    }
    return above.sorted { a, b in
      a.distance != b.distance ? a.distance < b.distance : a.guide.source.id.utf8.lexicographicallyPrecedes(b.guide.source.id.utf8)
    }.map(\.guide)
  }
}
