import Foundation
import Observation
import RoadmapDomain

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
// still waiting or still opening. What the room raised gives way first (`sendSheetsAway`). Their own roadmap opens in
// the room, a subtree of theirs on the roadmap it stands in, and the link lands once the room shows that roadmap: on the
// page of the step it names, or on its Board where the roadmap holds no such step. Anyone else's raises a cover, closing
// the one that stands, which stays where it shows that same roadmap; and an address that names no roadmap opens All
// Roadmaps. A fork's copy opens with its band once the room's list holds it, and closes the cover that forked it.
@Observable @MainActor
final class RoadmapLinks {
  let sources: RoadmapCover.Sources
  // The cover a shared roadmap's link raised over the room, while it stands.
  var cover: RoadmapCover?
  // The link waiting to be followed, and whether it is told: one a cover follows again after a sign-in was told already.
  @ObservationIgnored var pending: (link: ClaimedLink, tells: Bool)?
  // The link followed to the person's own roadmap, until the room shows the roadmap it opens, the root it stands in.
  @ObservationIgnored var opening: (link: ClaimedLink, root: String, tells: Bool)?
  // The copy a fork made, which the room opens with the band once its list holds it; let go once another roadmap opens.
  @ObservationIgnored var forkArriving: String?

  init(sources: RoadmapCover.Sources) {
    self.sources = sources
  }

  func follow(_ link: ClaimedLink, in room: RoadmapModel, tells: Bool = true) {
    pending = (link, tells)
    followPending(in: room)
  }

  func followPending(in room: RoadmapModel) {
    guard let (link, tells) = pending, room.listArrived else { return }
    pending = nil
    opening = nil
    room.sendSheetsAway()

    guard let address = link.address else {
      if tells { room.telemetry.event("roadmap_link_opened", properties: ["address": link.form.rawValue, "target": "none"]) }
      cover?.close(.replaced)
      room.path = [.roadmaps]
      return
    }

    guard let root = room.ownRoot(of: address.tree) else {
      if tells {
        room.telemetry.event("roadmap_link_opened", properties: ["address": link.form.rawValue, "target": address.target, "mine": "false"])
      }
      if let cover, cover.address.tree.utf8.elementsEqual(address.tree.utf8) { return cover.followedAgain() }
      cover?.close(.replaced)
      let raised = RoadmapCover(link, over: room, links: self)
      cover = raised
      raised.open()
      return
    }

    cover?.close(.replaced)
    opening = (link, root, tells)
    forkArriving = nil
    room.path = []
    room.arriving = nil
    room.phone.set(root, forKey: RoadmapModel.lastOpen)
    room.observe()
  }

  // The room showed a roadmap it read, where the link followed to the person's own roadmap lands, told with what it came
  // to: the page of the step it names is pushed where the roadmap holds that step, its Board stays where it holds none or
  // the link named a subtree's, and a link whose roadmap went before the room could show it lands nowhere.
  func land(on open: RoadmapModel.OpenRoadmap, in room: RoadmapModel) {
    guard let (link, root, tells) = opening, let address = link.address else { return }
    opening = nil
    let told = { (outcome: String) in
      guard tells else { return }
      room.telemetry.event("roadmap_link_opened",
                           properties: ["address": link.form.rawValue, "target": address.target, "mine": "true", "outcome": outcome])
    }

    guard open.listed.id.utf8.elementsEqual(root.utf8) else { return told("unknown-roadmap") }
    guard let step = address.step, address.tree.utf8.elementsEqual(root.utf8) else { return told("ok") }
    guard let row = open.step(step) else { return told("unknown-step") }

    told("ok")
    room.path = [.step(row.id, by: .link)]
  }

  // A fork's copy, answered by the server: the room opens it once its list holds it.
  func forked(_ copy: String, in room: RoadmapModel) {
    forkArriving = copy
    room.arriving = copy
    room.observe()
  }

  // The room opened a roadmap: where it is the copy a fork made, the cover that forked it closes, and the band says so.
  func arrived(_ opened: String) -> Bool {
    guard let copy = forkArriving, copy.utf8.elementsEqual(opened.utf8) else { return false }
    forkArriving = nil
    cover?.close(.forked)
    return true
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
