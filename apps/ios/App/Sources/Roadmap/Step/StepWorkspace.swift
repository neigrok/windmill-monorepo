import Foundation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore

// A step's private workspace as its page reads it (Roadmap · iOS S.1): the person's subtasks and links of
// the step, each in the order of their overlay's list, and their note. It is read from the person's overlay of the
// roadmap on the phone's copy, as the web's room reads one (`HeldRoadmap.workspace`). What a subtask, a link and a note
// may hold is the domain's.
struct StepWorkspace {
  // A link the person keeps beside the step, with the address its row opens.
  struct Link: Identifiable {
    let link: WorkspaceLink
    let address: LinkAddress

    var id: ID<WorkspaceLink> { link.id }
    // The title the person gave it, or its host where they gave none (the web's `title || domain`).
    var title: String { link.title.nilIfEmpty ?? address.host ?? link.url }
  }

  var subtasks: [Subtask] = []
  // The links whose address the page opens: the web's page lists no other (`SAFE_URL`).
  var links: [Link] = []
  // The note the overlay draws: one that holds no text is not drawn.
  var note: StepNote?

  // Every step's workspace that one overlay holds, by its step.
  static func read(_ overlay: [Record]) throws(DecodeError) -> [ID<RoadmapStep>: StepWorkspace] {
    let records = { (type: String) -> [Record] in overlay.filter { $0.type.utf8.elementsEqual(type.utf8) } }
    var workspaces: [ID<RoadmapStep>: StepWorkspace] = [:]
    for subtask in try Repository<Subtask>.decode(records(Subtask.type)) {
      workspaces[subtask.step, default: StepWorkspace()].subtasks.append(subtask)
    }
    for link in try Repository<WorkspaceLink>.decode(records(WorkspaceLink.type)) {
      guard let address = LinkAddress(link.url) else { continue }
      workspaces[link.step, default: StepWorkspace()].links.append(Link(link: link, address: address))
    }
    for note in try Repository<StepNote>.decode(records(StepNote.type)) {
      workspaces[ID(note.id.record), default: StepWorkspace()].note = note
    }
    return workspaces
  }
}

// A link's address as the web's room reads one. A page opens an address the domain's rule shows, http, https or mailto
// (`RoadmapRules.showsAddress`, the web's `SAFE_URL`).
struct LinkAddress: Equatable {
  let url: URL

  // None where no page opens it.
  init?(_ held: String) {
    guard RoadmapRules.showsAddress(held), let url = URL(string: held) else { return nil }
    self.url = url
  }

  // The host, which names a link with no title, without a leading www. (the web's `domain`); none for a mail address.
  var host: String? {
    guard let host = url.host(), !host.isEmpty else { return nil }
    return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
  }
}

// What a tap or a swipe does to a line of the workspace, each one act of the domain in the person's overlay, through the
// room's write door, told as the web tells it. The lines themselves are written by the step's editor.
extension RoadmapModel {
  // A tap on a subtask checks it or unchecks it in place.
  func toggle(_ subtask: Subtask) {
    guard let shown else { return }
    let change = ChangeSubtask(tree: shown.id, id: subtask.id, changes: Subtask.Changes(done: !subtask.done))
    guard write(change, as: "workspace").committed != nil else { return }
    telemetry.event("roadmap_board_workspace", properties: ["action": "subtaskToggle"])
  }

  // A subtask's swipe: it goes at once.
  func remove(_ subtask: Subtask) {
    guard let shown, write(DeleteSubtask(tree: shown.id, id: subtask.id), as: "workspace").committed != nil else { return }
    telemetry.event("roadmap_board_workspace", properties: ["action": "subtaskDelete"])
  }

  // A link's swipe: it goes at once.
  func remove(_ link: StepWorkspace.Link) {
    guard let shown, write(DeleteStepLink(tree: shown.id, id: link.id), as: "workspace").committed != nil else { return }
    telemetry.event("roadmap_board_workspace", properties: ["action": "linkDelete"])
  }
}
