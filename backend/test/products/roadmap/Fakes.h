#pragma once

#include "products/roadmap/domain/Command.h"
#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/LooseGraph.h"
#include "products/roadmap/domain/Tree.h"
#include "products/roadmap/ports/OgVideoRepository.h"
#include "products/roadmap/ports/OpLog.h"
#include "products/roadmap/ports/RoadmapRecords.h"

#include <algorithm>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <functional>
#include <map>
#include <mutex>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <vector>

namespace wm::fake {

struct FakeOpLog : OpLog {
  std::map<std::string, std::vector<AppliedOp>> byTree;
  int failNextAppends = 0;  // the next N appends throw before recording, the way a dropped connection does
  void append(const TreeId& tree, const AppliedOp& op) override {
    if (failNextAppends > 0) {
      --failNextAppends;
      throw std::runtime_error("connection reset before the row landed");
    }
    byTree[tree.str()].push_back(op);
  }
  std::vector<AppliedOp> since(const TreeId& tree, Seq afterSeq) const override {
    std::vector<AppliedOp> out;
    auto it = byTree.find(tree.str());
    if (it == byTree.end()) return out;
    for (const auto& op : it->second) {
      if (op.seq > afterSeq) out.push_back(op);
    }
    return out;
  }
  LogPast past(const TreeId& tree, Seq head) const override {
    LogPast past;
    for (const AppliedOp& op : since(tree, head)) {
      ++past.rows;
      past.lastSeq = std::max(past.lastSeq, op.seq);
      past.greatestStamp = std::max(past.greatestStamp, op.hlc);
    }
    return past;
  }
};

// Roadmap's records as the engine holds them, in memory: each account's roadmaps, which account owns each id, the public
// roots the gallery may list with their lineage, and the sources each account copied. `failing` makes every read throw,
// as a store that cannot be reached does.
struct FakeRoadmapRecords : RoadmapRecords {
  std::map<std::string, UserId> owners;
  std::map<std::string, std::vector<roadmap::read::TreeRecords>> byOwner;
  std::map<std::string, std::uint64_t> editedAt;
  std::vector<ListedRoot> roots;
  std::map<std::string, ForkLineage> lineages;
  std::map<std::string, std::set<TreeId>> forked;
  bool failing = false;

  // A standing root of `owner`'s named `title`, read by whom `visibility` lets, its steps labelled `steps` in order.
  roadmap::read::TreeRecords plant(const UserId& owner, const std::string& id, const std::string& title,
                                   const std::string& visibility, const std::vector<std::string>& steps = {"Learn to sail"}) {
    roadmap::read::TreeRecords tree;
    tree.id = id;
    tree.meta = roadmap::read::Meta{.title = title, .visibility = visibility, .reach = visibility};
    for (std::size_t i = 0; i < steps.size(); ++i)
      tree.nodes.push_back(roadmap::read::Step{.id = "s" + std::to_string(i), .label = steps[i], .ord = "a" + std::to_string(i)});
    put(owner, tree);
    return tree;
  }

  // `tree` among `owner`'s roadmaps, last written at `edited`.
  void put(const UserId& owner, roadmap::read::TreeRecords tree, std::uint64_t edited = 0) {
    owners.insert_or_assign(tree.id, owner);
    editedAt[tree.id] = edited;
    std::vector<roadmap::read::TreeRecords>& held = byOwner[owner.str()];
    std::erase_if(held, [&](const roadmap::read::TreeRecords& each) { return each.id == tree.id; });
    held.push_back(std::move(tree));
  }

  std::optional<UserId> ownerOf(const TreeId& tree) override {
    refuseIfFailing();
    const auto found = owners.find(tree.str());
    return found == owners.end() ? std::nullopt : std::optional<UserId>(found->second);
  }
  AccountRoadmaps roadmapsOf(const UserId& owner, const std::optional<std::set<TreeId>>& only,
                             std::optional<std::chrono::milliseconds>) override {
    refuseIfFailing();
    AccountRoadmaps held;
    for (const roadmap::read::TreeRecords& tree : byOwner[owner.str()]) {
      if (only && !only->contains(TreeId{tree.id})) continue;
      held.editedAt[tree.id] = editedAt[tree.id];
      held.trees.push_back(tree);
    }
    return held;
  }
  std::vector<ListedRoot> publicRoots() override {
    refuseIfFailing();
    return roots;
  }
  ForkLineage lineageOf(const TreeId& tree) override {
    refuseIfFailing();
    const auto found = lineages.find(tree.str());
    return found == lineages.end() ? ForkLineage{} : found->second;
  }
  std::set<TreeId> forkedSources(const UserId& viewer) override {
    refuseIfFailing();
    return forked[viewer.str()];
  }

private:
  void refuseIfFailing() const {
    if (failing) throw std::runtime_error("the roadmap records could not be read");
  }
};

struct FakeOgVideoRepository : OgVideoRepository {
  std::map<std::string, StoredVideo> byId;
  void put(const std::string& treeId, const std::string& bytes, const std::string& mime) override {
    byId[treeId] = StoredVideo{bytes, mime};
  }
  std::optional<StoredVideo> get(const std::string& treeId) override {
    auto it = byId.find(treeId);
    if (it == byId.end()) return std::nullopt;
    return it->second;
  }
  bool has(const std::string& treeId) override { return byId.count(treeId) != 0; }
};

inline NodeId nid(const char* s) { return NodeId{std::string(s)}; }
inline TreeId tid(const char* s = "t") { return TreeId{std::string(s)}; }
inline UserId uid(const char* s = "u") { return UserId{std::string(s)}; }
inline Hlc at(std::uint64_t ms, const char* actor = "u") { return Hlc{ms, 0, actor}; }

inline Command createNode(const char* id) {
  return CreateNode{nid(id), id, "icon", NodeColor::sky};
}

}
