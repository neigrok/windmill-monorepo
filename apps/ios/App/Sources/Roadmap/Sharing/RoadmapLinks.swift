import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine

// A roadmap's address on the site that the system handed the app (Roadmap on iOS §4, R-4): the roadmap and step it names,
// and which of the two claimed forms it came in, which its event tells: the share's `/t/<id>`, or the app's `#/app/<id>`
// on the site's root or on the Roadmap room's path, where the web moves it.
// It names none where its path names no roadmap, or where it stands off the site whose addresses Share hands out: another
// scheme, host or port, whatever its path.
struct ClaimedLink: Equatable {
  enum Form: String {
    case share, app
  }

  let address: RoadmapAddress?
  let form: Form

  init(_ url: URL, on site: URL?) {
    let parts = URLComponents(url: url, resolvingAgainstBaseURL: false)
    let (path, fragment) = (parts?.percentEncodedPath ?? "", parts?.percentEncodedFragment)
    let origin = Self.origin(of: url)
    address = origin != nil && origin == site.flatMap(Self.origin) ? RoadmapAddress(path: path, fragment: fragment) : nil
    form = path.hasPrefix("/t/") && fragment?.hasPrefix("/") != true ? .share : .app
  }

  // A URL's origin as a browser compares two: its scheme, its host in any case and its port, a scheme's default written
  // or not; none without a host.
  static func origin(of url: URL) -> String? {
    guard let scheme = url.scheme?.lowercased(), let host = url.host(percentEncoded: true)?.lowercased(), !host.isEmpty else { return nil }
    let port = url.port ?? ["http": 80, "https": 443][scheme]
    return "\(scheme)://\(host):\(port.map(String.init) ?? "")"
  }
}

// What a roadmap's link does to the person's own room (Roadmap on iOS §4), the owner's collaborator
// (`RoadmapModel.Role.owner`). A link is followed once the room has read the phone's copy and the person's list has
// arrived, or no connection can bring it, so the list can say whose the roadmap is; a later link takes the place of one
// still waiting. What the room raised gives way first (`sendSheetsAway`); a form holding the person's words asks once
// before it lets them go, and the link waits until it does, by Save, Discard or Cancel. An address in the person's own
// form whose roadmap or step the phone does not hold yet waits, online, for the pull under way to bring it, ten seconds
// at most. Their own roadmap opens in the room, a subtree of theirs on the roadmap it stands in, and the link lands once
// the room shows that roadmap (`RoadmapModel.Arrival`): on the page of the step it names, or on its Board where the
// roadmap holds no such step. Anyone else's raises a cover, closing the one that stands, which stays where it shows that
// same roadmap; and an address that names no roadmap opens All Roadmaps.
@Observable @MainActor
final class RoadmapLinks {
  // A link waiting to be followed: whether it is told, as one a cover follows again after a sign-in was told already is
  // not; whether the form holding the person's words was asked to let them go, which it asks once, so Keep Editing
  // stands; and whether it has waited out the pull that may bring what it names.
  struct Pending {
    let link: ClaimedLink
    let tells: Bool
    var formAsked = false
    var pullWaited = false
  }

  // The person's own roadmap a link opened, as the room's arrival carries it until the room shows that roadmap: the
  // address it named, the root the room opens, the form it came in and whether it is told.
  struct OwnLink {
    let address: RoadmapAddress
    let root: String
    let form: ClaimedLink.Form
    let tells: Bool

    // What it came to, told once.
    func tell(_ outcome: Outcome, in telemetry: any Telemetry) {
      guard tells else { return }
      telemetry.event("roadmap_link_opened", properties: ["address": form.rawValue, "target": address.target, "mine": "true",
                                                          "outcome": outcome.rawValue])
    }
  }

  // Where a link to the person's own roadmap came to rest: the step's page, or its Board for a roadmap or a subtree it
  // named; its Board for a step it does not hold; nowhere for a roadmap gone from the list before the room could show it,
  // or for one another door took the room from first.
  enum Outcome: String {
    case ok
    case unknownStep = "unknown-step"
    case unknownRoadmap = "unknown-roadmap"
    case overtaken
  }

  // How often, and how many times, a link waiting for the pull asks whether it has come: ten seconds at most.
  static let pullCheck = Duration.milliseconds(500)
  static let pullChecks = 20

  let sources: RoadmapCover.Sources
  // The cover a shared roadmap's link raised over the room, while it stands.
  var cover: RoadmapCover?
  @ObservationIgnored var pending: Pending?
  // The wait for the pull a pending link holds for, while it runs.
  @ObservationIgnored var pullWait: Task<Void, Never>?

  init(sources: RoadmapCover.Sources) {
    self.sources = sources
  }

  func follow(_ link: ClaimedLink, in room: RoadmapModel, tells: Bool = true) {
    pending = Pending(link: link, tells: tells)
    pullWait?.cancel()
    pullWait = nil
    followPending(in: room)
  }

  func followPending(in room: RoadmapModel) {
    guard let next = pending, room.listArrived else { return }
    guard !room.holdsWords else {
      guard !next.formAsked else { return }
      pending?.formAsked = true
      room.sendSheetsAway()
      return
    }
    guard next.pullWaited || !awaitsPull(next.link, in: room) else { return waitForPull(in: room) }

    pending = nil
    pullWait?.cancel()
    pullWait = nil
    room.sendSheetsAway()
    room.overtakeArrival()
    let form = next.link.form.rawValue

    guard let address = next.link.address else {
      if next.tells { room.telemetry.event("roadmap_link_opened", properties: ["address": form, "target": "none"]) }
      cover?.close(.replaced)
      room.path = [.roadmaps]
      return
    }

    guard let root = room.ownRoot(of: address.tree) else {
      if next.tells { room.telemetry.event("roadmap_link_opened", properties: ["address": form, "target": address.target, "mine": "false"]) }
      if let cover, cover.address.tree.utf8.elementsEqual(address.tree.utf8) { return cover.followedAgain() }
      cover?.close(.replaced)
      let raised = RoadmapCover(next.link, over: room, links: self)
      cover = raised
      raised.open()
      return
    }

    cover?.close(.replaced)
    room.path = []
    room.expect(.link(OwnLink(address: address, root: root, form: next.link.form, tells: next.tells)))
    room.observe()
  }

  // An address in the person's own form, online, whose roadmap the phone's list does not hold, or whose step the roadmap
  // does not, before the pull under way has brought the list, or that roadmap, to its head: it may name one made
  // elsewhere a moment ago. A subtree's step lands on its root's Board, so it waits for nothing.
  func awaitsPull(_ link: ClaimedLink, in room: RoadmapModel) -> Bool {
    guard link.form == .app, let address = link.address, sources.online() else { return false }
    guard let root = room.ownRoot(of: address.tree) else { return !sources.pulled(RoadmapEntry.scope) }
    guard let step = address.step, address.tree.utf8.elementsEqual(root.utf8) else { return false }

    let tree = room.account.trees.first { $0.id.utf8.elementsEqual(root.utf8) }
    guard tree?.step(step) == nil else { return false }
    return !sources.pulled(ID<RoadmapEntry>(RecordID(root)).tree)
  }

  // The pending link waits for the pull, asking every half second whether it has come, and is followed once it has, or
  // once ten seconds have gone; what the pull brings meanwhile has the room follow it sooner.
  func waitForPull(in room: RoadmapModel) {
    guard pullWait == nil else { return }
    pullWait = Task { [weak self, weak room] in
      for _ in 0..<Self.pullChecks {
        guard let wait = room?.wait, (try? await wait(Self.pullCheck)) != nil else { return }
        guard let self, let room, let next = pending else { return }
        if !awaitsPull(next.link, in: room) { break }
      }
      guard let self, let room else { return }
      pullWait = nil
      pending?.pullWaited = true
      followPending(in: room)
    }
  }

  // A fork's copy, answered by the server: the room opens it once its list holds it.
  func forked(_ copy: String, in room: RoadmapModel) {
    room.expect(.forked(copy))
    room.observe()
  }
}

extension RoadmapAddress {
  // What the address names, as a link's event tells it: a roadmap, or a step of one.
  var target: String { step == nil ? "roadmap" : "step" }
}

extension RoadmapModel {
  // The room has read the phone's copy and the person's list has arrived, or no connection can bring it: what says whose a
  // roadmap is.
  var listArrived: Bool {
    if case .unread = phase { return false }
    return (try? snapshot(RoadmapEntry.scope, RoadmapEntry.type))?.firstPullComplete == true || links?.sources.online() == false
  }
}
