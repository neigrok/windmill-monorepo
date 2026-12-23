import DomainKit
import SyncCore

// Roadmap Coach D-8, §5: the setting of a conversation, which only the app can say as a turn opens. Everything else Coach
// knows of a roadmap it reads.
extension StandingRoadmaps {
  // The setting of a conversation about `about`: the roadmap by id and title, none where the device holds no title, and
  // whether it is the person's own; and the step it started from, by id and title, while the roadmap shows it. None about
  // all of the person's roadmaps, which have nothing to name.
  public func setting(about: String?, step: String?) -> JSON? {
    guard let about else {
      precondition(step == nil, "a conversation started from a step is about that step's roadmap")
      return nil
    }
    let tree = account.byId[about]
    var setting: JSON.Object = ["roadmap": ["id": .string(about), "title": .of(tree?.meta?.title), "yours": .bool(tree?.own == true)]]
    if let step, let index = tree?.index, let slot = index.slot(of: step) {
      setting["step"] = ["id": .string(step), "label": .string(index.nodes[slot].label)]
    }
    return .object(setting)
  }
}
