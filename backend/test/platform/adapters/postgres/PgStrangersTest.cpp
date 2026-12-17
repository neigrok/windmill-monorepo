#include "platform/application/sync/SyncService.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/ports/Clock.h"
#include "test/platform/adapters/postgres/SteppedServer.h"
#include "test/testing.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <future>
#include <map>
#include <set>
#include <string>
#include <utility>
#include <variant>
#include <vector>

// §6.1 step 3 and INV-7(e) over Postgres: nobody asks for a lock on a scope he may not write or on a tree he may not
// read, so no stranger waits for an owner's write; and a tree he names but does not write is read beside its head, never
// locked, so she waits for none of his.

using namespace wm;
using namespace wm::sync;

namespace {

constexpr Ms kNow = 1'000'000;
const std::string kJohnsPhone = "rp_" + std::string(32, 'a');

test::PgWorld& world() {
  static test::PgWorld pg;
  return pg;
}

// `wire` with every `{name}` replaced.
Json::Value filled(std::string wire, const std::map<std::string, std::string>& names) {
  for (const auto& [name, value] : names) {
    for (std::size_t at = wire.find("{" + name + "}"); at != std::string::npos; at = wire.find("{" + name + "}")) wire.replace(at, name.size() + 2, value);
  }
  return parseJson(wire);
}

std::string numbered(const std::string& prefix, int k) {
  char id[16];
  std::snprintf(id, sizeof id, "%07x", static_cast<unsigned>(k));
  return prefix + id;
}

const std::vector<std::string> kCalls = {"a push", "a push to his overlay", "a copy", "a branch", "an undo into it", "an undo that read it"};

// John's every way to name `tree`, the k-th time he does: each writes anew where he may write.
Json::Value johnsCall(const std::string& call, const std::string& tree, int k) {
  const std::map<std::string, std::string> names = {
      {"tree", tree}, {"k", std::to_string(k)}, {"fresh", numbered("b_a", k)}, {"stamp", std::to_string(5'000 + k) + ":0:r_aaaaaaaaaaaa"},
      {"parent", call == "an undo into it" ? tree : "b_00000004"}, {"read", call == "an undo into it" ? "b_00000004" : tree}};
  const std::map<std::string, std::string> wires = {
      {"a push", R"({"scope":"tree/{tree}","d":[{"t":"tag","id":"oak","born":"1000:0:r_bbbbbbbbbbbb","f":{"label":["Johns oak {k}","{stamp}"]}}]})"},
      {"a push to his overlay", R"({"scope":"self/overlay/{tree}","d":[{"t":"mark","id":"oak","f":{"done":[true,"{stamp}"]}}]})"},
      {"a copy", R"({"scope":"self/probe","cmd":{"name":"probe.copy","args":{"src":"{tree}","dst":"{fresh}"}}})"},
      {"a branch", R"({"scope":"self/probe","cmd":{"name":"probe.branch","args":{"parent":"{tree}","child":"{fresh}","title":"Johns {k}"}}})"},
  };
  const std::string undo = R"({"scope":"self/probe","cmd":{"name":"probe.unbranch","args":{"input":{"parent":"{parent}","child":"{fresh}","title":"Plan"},
      "evidence":{"expectedEpoch":"ep-1","ownedFields":[{"target":{"scope":"tree/{read}","t":"tag","id":"oak","slot":{"kind":"born"}},
          "version":{"kind":"stamp","stamp":"1000:0:r_bbbbbbbbbbbb"}}],
        "unchangedCreatedRecords":[{"record":{"scope":"self/probe","t":"board","id":"{fresh}"},"rowSeq":1,
          "footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"1000:0:srv"}}]}],
        "unchangedCreatedScopes":[{"scope":"tree/{fresh}","seq":2}]}}}})";
  const auto wire = wires.find(call);
  return filled(wire == wires.end() ? undo : wire->second, names);
}

// What its owner does to a tree.
enum class Act { create, plantOak, plantYew, uprootOak, rename, open, close, kill };

Json::Value wireOf(Act act, const std::string& tree) {
  const auto meta = [&](const std::string& field, const std::string& value) {
    return filled(R"({"scope":"tree/{tree}","d":[{"t":"meta","id":"meta","f":{"{field}":["{value}",null]}}]})",
                  {{"tree", tree}, {"field", field}, {"value", value}});
  };
  const auto tag = [&](const std::string& id) {
    return filled(R"({"scope":"tree/{tree}","d":[{"t":"tag","id":"{id}","born":"1000:0:r_bbbbbbbbbbbb","life":["alive","1000:0:r_bbbbbbbbbbbb"],
        "f":{"label":["Janes {id}","1000:0:r_bbbbbbbbbbbb"]}}]})", {{"tree", tree}, {"id", id}});
  };
  const auto board = [&](const std::string& life) {
    return filled(R"({"scope":"self/probe","d":[{"t":"board","id":"{tree}","born":"1000:0:r_bbbbbbbbbbbb","life":{life}}]})", {{"tree", tree}, {"life", life}});
  };
  switch (act) {
    case Act::create: return board(R"(["alive","1000:0:r_bbbbbbbbbbbb"])");
    case Act::plantOak: return tag("oak");
    case Act::plantYew: return tag("yew");
    case Act::uprootOak:
      return filled(R"({"scope":"tree/{tree}","d":[{"t":"tag","id":"oak","born":"1000:0:r_bbbbbbbbbbbb","life":["dead",null]}]})", {{"tree", tree}});
    case Act::rename: return meta("title", "Big plan");
    case Act::open: return meta("visibility", "public");
    case Act::close: return meta("visibility", "private");
    case Act::kill: return board(R"(["dead","6000:0:r_bbbbbbbbbbbb"])");
  }
  throw std::logic_error("an act without a wire");
}

// The code an answer carries, `ok` with what an inverse says of each operation, or `retry`.
std::string codeOf(const AdmitOutcome& outcome) {
  if (std::holds_alternative<Retry>(outcome)) return "retry";
  const Json::Value& result = std::get<Admitted>(outcome).result;
  if (result["s"] != "ok") return result["code"].asString();
  std::string code = "ok";
  for (const Json::Value& undone : result["detail"]["command"]["inverse"]["outcomes"]) code += " " + undone.get("code", undone["s"]).asString();
  return code;
}

std::string does(test::Server& server, const std::string& owner, const std::vector<Act>& acts, const std::string& tree) {
  for (const Act act : acts) {
    const std::string answered = codeOf(server.admit(ServerOrigin{world().account(owner), std::nullopt}, wireOf(act, tree)));
    if (answered != "ok") return answered;
  }
  return "ok";
}

// Jane's b_00000001 is private and her b_00000003 open; John's b_00000004 is private.
void growFourTrees(test::Server& server) {
  world().seed(parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"Jane":{"name":"Jane Doe"},"John":{"name":"John Doe"}}})"));
  CHECK_EQ(does(server, "Jane", {Act::create, Act::plantOak}, "b_00000001"), "ok");
  CHECK_EQ(does(server, "Jane", {Act::create, Act::plantOak, Act::open}, "b_00000003"), "ok");
  CHECK_EQ(does(server, "John", {Act::create, Act::plantOak}, "b_00000004"), "ok");
}

// John's phone, whose every call takes its next number.
class JohnsPhone {
public:
  explicit JohnsPhone(test::Server& server) : server_(server) {}

  std::string sends(const std::string& call, const std::string& tree) { return sendsTo(server_, call, tree); }

  std::string sendsTo(test::Server& server, const std::string& call, const std::string& tree) {
    ++n_;
    const Json::Value intent = johnsCall(call, tree, n_);
    const ReplicaOrigin origin{world().account("John"), kJohnsPhone, static_cast<std::uint64_t>(n_), intentDigest(intent)};
    return codeOf(server.admit(origin, intent));
  }

  // The statements such a call makes, and what it answers.
  std::pair<std::vector<std::string>, std::string> statements(const std::string& call, const std::string& tree) {
    server_.steps.clear();
    std::string answered = sends(call, tree);
    return {server_.steps.names(), std::move(answered)};
  }

  int n() const { return n_; }

private:
  test::Server& server_;
  int n_ = 0;
};

Json::Value relabel(const std::string& tree, int k) {
  return filled(R"({"scope":"tree/{tree}","d":[{"t":"tag","id":"oak","born":"1000:0:r_bbbbbbbbbbbb","f":{"label":["Oak {k}",null]}}]})",
                {{"tree", tree}, {"k", std::to_string(k)}});
}

}

TEST(a_stranger_waits_for_no_write_of_an_owners_and_is_answered_as_where_no_tree_is) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);
  const auto relabels = [&](const std::string& tree) { return codeOf(one.admit(ServerOrigin{world().account("Jane"), std::nullopt}, relabel(tree, phone.n()))); };

  std::vector<std::string> whereNoTreeIs;
  for (const std::string& call : kCalls) whereNoTreeIs.push_back(call + ": " + phone.sends(call, "b_00000009"));

  // Her relabelling stands before its commit, its last statement, while he sends every call.
  one.steps.clear();
  CHECK_EQ(relabels("b_00000001"), "ok");
  const std::size_t commit = one.steps.names().size() - 1;
  std::map<std::string, std::vector<std::string>> whileSheWrites;
  for (test::Server* server : {&one, &another}) {
    for (const std::string tree : {"b_00000001", "b_00000003"}) {
      std::vector<std::string> answers;
      const auto johns = [&] {
        for (const std::string& call : kCalls) answers.push_back(call + ": " + phone.sendsTo(*server, call, tree));
        return std::string("answered");
      };
      const test::Passed passed = test::pass(one, commit, [&] { return relabels(tree); }, johns);
      CHECK_EQ(passed.held, "ok");
      CHECK_EQ(passed.waited, false);
      whileSheWrites[(tree == "b_00000001" ? "private, " : "open, ") + std::string(server == &one ? "her process" : "another")] = answers;
    }
  }

  CHECK_EQ(whereNoTreeIs, (std::vector<std::string>{"a push: not-found", "a push to his overlay: not-found", "a copy: not-found", "a branch: not-found",
                                                    "an undo into it: ok record-changed", "an undo that read it: ok version-changed"}));
  const std::vector<std::string> ofAnOpenTree = {"a push: forbidden", "a push to his overlay: ok", "a copy: ok", "a branch: forbidden",
                                                 "an undo into it: forbidden", "an undo that read it: ok record-changed"};
  CHECK_EQ(whileSheWrites["private, her process"], whereNoTreeIs);
  CHECK_EQ(whileSheWrites["private, another"], whereNoTreeIs);
  CHECK_EQ(whileSheWrites["open, her process"], ofAnOpenTree);
  CHECK_EQ(whileSheWrites["open, another"], ofAnOpenTree);
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

TEST(an_owner_waits_for_no_call_of_a_strangers_that_names_her_tree) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);

  std::vector<std::string> waits;
  for (const std::string tree : {"b_00000001", "b_00000003"}) {
    for (const std::string& call : kCalls) {
      phone.sends(call, tree);
      const std::vector<std::string> statements = phone.statements(call, tree).first;
      std::vector<std::string> waitedAt;
      for (std::size_t nth = 0; nth < statements.size(); ++nth) {
        for (test::Server* server : {&one, &another}) {
          const auto relabels = [&] { return codeOf(server->admit(ServerOrigin{world().account("Jane"), std::nullopt}, relabel(tree, phone.n()))); };
          const test::Passed passed = test::pass(one, nth, [&] { return phone.sends(call, tree); }, relabels);
          CHECK_EQ(passed.passing, "ok");
          if (passed.waited) waitedAt.push_back(statements[nth]);
        }
      }
      if (waitedAt.empty()) continue;
      waits.push_back(call + (tree == "b_00000001" ? " of a private tree: " : " of an open tree: ") + std::to_string(waitedAt.size()) + " from " +
                      waitedAt.front() + " to " + waitedAt.back());
    }
  }

  CHECK_EQ(waits, std::vector<std::string>{});
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

// His copy of her open tree, held once it has read her rows, holds none of her writes: her push commits within a second
// while the copy stands held, and the copy, made again, holds what she pushed (§6.1 step 8).
TEST(an_owners_push_commits_within_a_second_while_a_strangers_copy_of_her_tree_is_held_after_its_rows) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);
  one.steps.feeds = true;
  const std::vector<std::string> statements = phone.statements("a copy", "b_00000003").first;
  const auto itsRows = std::find(statements.begin(), statements.end(), "feed");
  const auto afterThem = std::find_if(itsRows, statements.end(), [](const std::string& statement) { return statement != "feed"; });
  REQUIRE(afterThem != statements.end());
  const std::size_t afterItsRows = static_cast<std::size_t>(afterThem - statements.begin());

  std::chrono::milliseconds pushed{};
  const test::Passed passed = test::pass(one, afterItsRows, [&] { return phone.sends("a copy", "b_00000003"); }, [&] {
    const auto started = std::chrono::steady_clock::now();
    const std::string answered = codeOf(another.admit(ServerOrigin{world().account("Jane"), std::nullopt}, relabel("b_00000003", phone.n())));
    pushed = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - started);
    return answered;
  });

  CHECK_EQ(passed.passing, "ok");
  CHECK_EQ(passed.waited, false);
  CHECK(pushed < std::chrono::seconds(1));
  CHECK_EQ(passed.held, "ok");
  const Json::Value state = world().dump();
  std::vector<std::string> labels;
  for (const Json::Value& row : state["rows"]["tree:" + numbered("b_a", phone.n())]) {
    if (row["t"] == "tag") labels.push_back(row["f"]["label"][0].asString());
  }
  CHECK_EQ(labels, std::vector<std::string>{"Oak " + std::to_string(phone.n())});
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

// Before each statement of his copy, each read of her rows among them, she adds a tag, removes one, renames the tree or
// kills it: the copy holds the tree as it was before her write or as it is after it, never some of each, and no copy
// lands of a tree that died before its end (§6.1 step 8).
TEST(a_copy_of_a_tree_its_owner_writes_at_any_step_of_it_is_the_tree_as_it_was_or_as_it_is_and_never_a_mix) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);
  one.steps.feeds = true;
  const std::vector<Act> open = {Act::create, Act::plantOak, Act::open};
  const std::vector<std::pair<std::string, Act>> writes = {
      {"Jane adds a tag", Act::plantYew}, {"Jane removes one", Act::uprootOak}, {"Jane renames it", Act::rename}, {"Jane deletes it", Act::kill}};
  // What his last copy answered, and the rows it holds.
  const auto copied = [&](const std::string& answered) {
    const Json::Value state = world().dump();
    std::string rows;
    for (const Json::Value& row : state["rows"]["tree:" + numbered("b_a", phone.n())]) {
      const Json::Value& field = row["f"].isMember("title") ? row["f"]["title"] : row["f"]["label"];
      rows += (rows.empty() ? "" : ", ") + row["t"].asString() + " " + row["id"].asString() + (field.isArray() ? " " + field[0].asString() : "");
    }
    return answered + " [" + rows + "]";
  };

  int grown = 0;
  bool waited = false;
  std::vector<std::string> told;
  for (const auto& [name, write] : writes) {
    const auto grow = [&] {
      const std::string tree = numbered("b_d", ++grown);
      CHECK_EQ(does(another, "Jane", open, tree), "ok");
      return tree;
    };
    one.steps.clear();
    const std::string asItWas = copied(phone.sends("a copy", grow()));
    const std::vector<std::string> statements = one.steps.names();
    const std::string settled = grow();
    CHECK_EQ(does(another, "Jane", {write}, settled), "ok");
    const std::string asItIs = copied(phone.sends("a copy", settled));

    std::string answers;
    std::string last;
    for (std::size_t nth = 0; nth < statements.size(); ++nth) {
      const std::string tree = grow();
      const test::Passed passed = test::pass(one, nth, [&] { return phone.sends("a copy", tree); }, [&] { return does(another, "Jane", {write}, tree); });
      CHECK_EQ(passed.passing, "ok");
      waited = waited || passed.waited;
      const std::string copy = copied(passed.held);
      CHECK(copy == asItWas || copy == asItIs);
      if (copy == last) continue;
      last = copy;
      answers += (answers.empty() ? "" : ", ") + copy + " from " + statements[nth] + " " + std::to_string(nth + 1);
    }
    told.push_back("as " + name + ": " + answers);
  }

  CHECK_EQ(waited, false);
  CHECK_EQ(told, (std::vector<std::string>{
      "as Jane adds a tag: ok [tag oak Janes oak, tag yew Janes yew] from scopes 1, ok [tag oak Janes oak] from saveScope 13",
      "as Jane removes one: ok [] from scopes 1, ok [tag oak Janes oak] from saveScope 13",
      "as Jane renames it: ok [meta meta Big plan, tag oak Janes oak] from scopes 1, ok [tag oak Janes oak] from saveScope 13",
      "as Jane deletes it: not-found [] from scopes 1, ok [tag oak Janes oak] from saveScope 13",
  }));
  test::checkDigests(world().dump());
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

TEST(a_tree_that_changes_at_any_step_of_a_call_answers_it_as_it_was_or_as_it_is) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);
  struct Change {
    std::string name;
    std::string owner;
    std::vector<Act> before;
    std::vector<Act> then;
  };
  const std::vector<Act> closed = {Act::create, Act::plantOak};
  const std::vector<Act> open = {Act::create, Act::plantOak, Act::open};
  const std::vector<Change> changes = {
      {"Jane closes it", "Jane", open, {Act::close, Act::plantYew}}, {"Jane opens it", "Jane", closed, {Act::open}},
      {"Jane deletes it", "Jane", open, {Act::kill}},                {"Jane makes it", "Jane", {}, open},
      {"he deletes his own", "John", closed, {Act::kill}},
  };

  int grown = 0;
  std::vector<std::string> told;
  for (const Change& change : changes) {
    const auto grow = [&] {
      const std::string tree = numbered("b_c", ++grown);
      CHECK_EQ(does(another, change.owner, change.before, tree), "ok");
      return tree;
    };
    for (const std::string& call : kCalls) {
      const auto [statements, asItWas] = phone.statements(call, grow());
      const std::string settled = grow();
      CHECK_EQ(does(another, change.owner, change.then, settled), "ok");
      const std::string asItIs = phone.sends(call, settled);

      std::string answers;
      std::string last;
      for (std::size_t nth = 0; nth < statements.size(); ++nth) {
        const std::string tree = grow();
        const test::Passed passed = test::pass(one, nth, [&] { return phone.sends(call, tree); }, [&] { return does(another, change.owner, change.then, tree); });
        CHECK_EQ(passed.passing, "ok");
        CHECK(passed.held == asItWas || passed.held == asItIs);
        if (passed.held == last) continue;
        last = passed.held;
        answers += (answers.empty() ? "" : ", ") + last + " from " + statements[nth] + " " + std::to_string(nth + 1);
      }
      told.push_back(call + " as " + change.name + ": " + answers);
    }
  }

  CHECK_EQ(told, (std::vector<std::string>{
      "a push as Jane closes it: not-found from scopes 1, forbidden from commit 2",
      "a push to his overlay as Jane closes it: not-found from scopes 1, ok from insertScope 3",
      "a copy as Jane closes it: not-found from scopes 1, ok from saveScope 10",
      "a branch as Jane closes it: not-found from scopes 1, forbidden from lockScope 2",
      "an undo into it as Jane closes it: ok record-changed from lockScope 1, forbidden from lockIds 3",
      "an undo that read it as Jane closes it: ok version-changed from lockScope 1, ok record-changed from commit 10",
      "a push as Jane opens it: forbidden from scopes 1, not-found from commit 2",
      "a push to his overlay as Jane opens it: ok from scopes 1, not-found from commit 2",
      "a copy as Jane opens it: ok from scopes 1, not-found from lockScope 2",
      "a branch as Jane opens it: forbidden from scopes 1, not-found from lockScope 2",
      "an undo into it as Jane opens it: forbidden from lockScope 1, ok record-changed from lockIds 3",
      "an undo that read it as Jane opens it: ok record-changed from lockScope 1, ok version-changed from lockIds 3",
      "a push as Jane deletes it: not-found from scopes 1, forbidden from commit 2",
      "a push to his overlay as Jane deletes it: not-found from scopes 1, ok from insertScope 3",
      "a copy as Jane deletes it: not-found from scopes 1, ok from saveScope 10",
      "a branch as Jane deletes it: not-found from scopes 1, forbidden from lockScope 2",
      "an undo into it as Jane deletes it: ok record-changed from lockScope 1, forbidden from lockIds 3",
      "an undo that read it as Jane deletes it: ok version-changed from lockScope 1, ok record-changed from commit 10",
      "a push as Jane makes it: forbidden from scopes 1, not-found from commit 2",
      "a push to his overlay as Jane makes it: ok from scopes 1, not-found from commit 2",
      "a copy as Jane makes it: ok from scopes 1, not-found from commit 10",
      "a branch as Jane makes it: forbidden from scopes 1, not-found from scopes 4",
      "an undo into it as Jane makes it: forbidden from lockScope 1, ok record-changed from scopes 4",
      "an undo that read it as Jane makes it: ok record-changed from lockScope 1, ok version-changed from commit 8",
      "a push as he deletes his own: scope-dead from scopes 1, ok from rows 3",
      "a push to his overlay as he deletes his own: scope-dead from scopes 1, ok from insertScope 3",
      "a copy as he deletes his own: not-found from scopes 1, ok from rows 3",
      "a branch as he deletes his own: scope-dead from scopes 1, ok from lockIds 3",
      "an undo into it as he deletes his own: scope-dead from lockScope 1, ok record-changed from scopes 2",
      "an undo that read it as he deletes his own: ok version-changed from lockScope 1, ok record-changed from scopes 2",
  }));
  const Json::Value state = world().dump();
  for (const std::string& key : state["rows"].getMemberNames()) {
    const std::string rows = jcs(state["rows"][key]);
    const bool janes = state["scopes"][key]["owner"] == "Jane";
    CHECK_EQ(rows.find(janes ? "Johns" : "Janes yew"), std::string::npos);
  }
  test::checkDigests(state);
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

TEST(a_target_that_closes_or_dies_before_it_is_locked_is_refused_as_one_that_was_so_before_the_call) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  // A tag named as a tree reaches its writer's overlay of that tree.
  struct ReachingTags final : TypeRules {
    std::set<ScopeKey> discoverEffectScopes(const CheckCtx& ctx) override {
      return {ScopeKey::overlay(ctx.caller.account, ctx.intent.d[0].id.json().asString())};
    }
  } reaching;
  test::Server one{world(), {{"tag", &reaching}}};
  test::Server another{world()};
  growFourTrees(another);
  JohnsPhone phone(another);
  struct Change {
    std::string name;
    std::string owner;
    std::vector<Act> before;
    Act then;
  };
  const std::vector<Change> changes = {
      {"Jane closes it", "Jane", {Act::create, Act::plantOak, Act::open}, Act::close},
      {"he deletes his own", "John", {Act::create, Act::plantOak}, Act::kill},
  };

  int grown = 0;
  std::vector<std::string> told;
  for (const Change& change : changes) {
    const auto grow = [&] {
      const std::string tree = numbered("b_c", ++grown);
      CHECK_EQ(does(another, change.owner, change.before, tree), "ok");
      CHECK_EQ(phone.sends("a push to his overlay", tree), "ok");
      return tree;
    };
    const auto reaches = [&](const std::string& tree) {
      const Json::Value tag = filled(R"({"scope":"tree/b_00000004","d":[{"t":"tag","id":"{tree}","born":null,"life":["alive",null],"f":{"label":["Reach",null]}}]})",
                                     {{"tree", tree}});
      return codeOf(one.admit(ServerOrigin{world().account("John"), std::nullopt}, tag));
    };
    one.steps.clear();
    CHECK_EQ(reaches(grow()), "ok");
    const std::vector<std::string> statements = one.steps.names();

    std::string last;
    for (std::size_t nth = 0; nth < statements.size(); ++nth) {
      const std::string tree = grow();
      const test::Passed passed = test::pass(one, nth, [&] { return reaches(tree); }, [&] { return does(another, change.owner, {change.then}, tree); });
      CHECK_EQ(passed.passing, "ok");
      const std::string answer = passed.held + (passed.waited ? ", and the change waits," : "");
      if (answer == last) continue;
      last = answer;
      told.push_back(change.name + ": " + answer + " from " + statements[nth] + " " + std::to_string(nth + 1));
    }
  }

  CHECK_EQ(told, (std::vector<std::string>{
      "Jane closes it: not-found from scopes 1",
      "Jane closes it: ok from lockScope 6",
      "he deletes his own: scope-dead from scopes 1",
      "he deletes his own: ok, and the change waits, from lockScope 6",
  }));
  test::checkDigests(world().dump());
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

TEST(an_intent_sent_again_once_its_tree_closed_or_died_gets_the_answer_stored_for_it) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::Server server{world()};
  growFourTrees(server);
  struct PushClock final : Clock {
    std::uint64_t nowMs() override { return kNow; }
  } clock;
  fake::RecordingChangeFeed feed;
  Admission admission(world().catalog(), world().store(), feed, world().clock(), world().failures);
  SyncService service(world().catalog(), world().store(), admission, clock);
  const auto pushes = [&](std::uint64_t first, const std::vector<std::pair<std::string, std::string>>& calls) {
    Json::Value request = filled(R"({"replica":"{phone}","account":"{john}","ackThrough":0,"intents":[]})", {{"phone", kJohnsPhone}, {"john", world().account("John").str()}});
    for (const auto& [call, tree] : calls) {
      Json::Value intent = johnsCall(call, tree, 1);
      intent["n"] = Json::UInt64{first++};
      request["intents"].append(intent);
    }
    TimeBudget budget{60'000};
    return jcs(service.push(Credential::sent(world().account("John")), jcs(request), budget).body["results"]);
  };
  const std::vector<std::pair<std::string, std::string>> calls = {{"a push to his overlay", "b_00000003"}, {"a push", "b_00000004"}};

  const std::string first = pushes(1, calls);
  CHECK_EQ(does(server, "Jane", {Act::close}, "b_00000003"), "ok");
  CHECK_EQ(does(server, "John", {Act::kill}, "b_00000004"), "ok");

  CHECK_EQ(first, R"([{"n":1,"s":"ok","seq":1},{"n":2,"s":"ok","seq":2}])");
  CHECK_EQ(pushes(1, calls), first);
  CHECK_EQ(pushes(3, calls), R"([{"code":"not-found","n":3,"s":"refused"},{"code":"scope-dead","n":4,"s":"refused"}])");
  CHECK(server.failures.reports.empty());
}

// Before one statement of his undo she closes her tree and plants a yew, and before the next she fells it and opens the
// tree again: for every statement, and each time another yew. Evidence that names one alive holds while it stands, so
// the undo comes to the board its call made, which is gone: `record-changed`. Since it is felled, the evidence is broken
// and nothing tells what stood only while the tree was closed (engine.md §6.1 step 8).
TEST(what_stood_in_a_tree_only_while_it_was_closed_is_told_to_nobody_though_it_is_open_again) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(another);
  const std::string tree = "b_00000003";
  const auto writes = [&](const std::string& yew, const std::string& life) {
    const Json::Value tag = filled(R"({"scope":"tree/{tree}","d":[{"t":"tag","id":"{yew}","born":"4000:0:r_bbbbbbbbbbbb","life":{life}}]})",
                                   {{"tree", tree}, {"yew", yew}, {"life", life}});
    CHECK_EQ(codeOf(another.admit(ServerOrigin{world().account("Jane"), std::nullopt}, tag)), "ok");
  };
  const std::string alive = R"(["alive","4000:0:r_bbbbbbbbbbbb"])";
  const std::string dead = R"(["dead","6000:0:r_bbbbbbbbbbbb"])";
  const auto asks = [&](const std::string& yew) {
    const Json::Value undo = filled(R"({"scope":"self/probe","cmd":{"name":"probe.unbranch","args":{
        "input":{"parent":"b_00000004","child":"b_0000000b","title":"Plan"},
        "evidence":{"expectedEpoch":"ep-1",
          "ownedFields":[{"target":{"scope":"tree/{tree}","t":"tag","id":"{yew}","slot":{"kind":"life"}},
            "version":{"kind":"stamp","stamp":"4000:0:r_bbbbbbbbbbbb"}}],
          "unchangedCreatedRecords":[{"record":{"scope":"self/probe","t":"board","id":"b_0000000b"},"rowSeq":1,
            "footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"1000:0:srv"}}]}],
          "unchangedCreatedScopes":[{"scope":"tree/b_0000000b","seq":2}]}}}})", {{"tree", tree}, {"yew", yew}});
    return codeOf(one.admit(ServerOrigin{world().account("John"), std::nullopt}, undo));
  };

  writes("yew00", alive);
  one.steps.clear();
  const std::string whileItStood = asks("yew00");
  const std::vector<std::string> statements = one.steps.names();
  writes("yew00", dead);

  std::set<std::string> onceFelled;
  for (std::size_t nth = 0; nth < statements.size(); ++nth) {
    const std::string yew = numbered("yew", static_cast<int>(nth + 1));
    one.steps.holdBefore(nth);
    std::future<std::string> told = std::async(std::launch::async, [&] { return asks(yew); });
    const auto heldOrAnswered = [&] {
      while (told.wait_for(std::chrono::milliseconds(1)) == std::future_status::timeout && !one.steps.arrives(std::chrono::milliseconds(1))) {
      }
    };
    heldOrAnswered();
    CHECK_EQ(does(another, "Jane", {Act::close}, tree), "ok");
    writes(yew, alive);

    one.steps.holdNext();
    heldOrAnswered();
    writes(yew, dead);
    CHECK_EQ(does(another, "Jane", {Act::open}, tree), "ok");
    one.steps.release();
    onceFelled.insert(told.get());
  }

  CHECK_EQ(whileItStood, "ok record-changed");
  CHECK_EQ(onceFelled, std::set<std::string>{"ok version-changed"});
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

// John copies a tree of Jane's that is not there when his copy starts, and before each of its statements she makes it:
// creates the board, plants its oak and opens it. His copy reads the tree absent, and the closing read sees it come, so
// the copy is made again and holds it; past the closing read it answers as where no tree is. Her making never waits.
TEST(a_copy_of_a_tree_made_meanwhile_is_of_one_moment_and_never_holds_its_owner_off) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server one{world()};
  test::Server another{world()};
  growFourTrees(one);
  JohnsPhone phone(one);
  const auto copied = [&](const std::string& answered) {
    const Json::Value state = world().dump();
    std::string rows;
    for (const Json::Value& row : state["rows"]["tree:" + numbered("b_a", phone.n())]) rows += (rows.empty() ? "" : ", ") + row["t"].asString() + " " + row["id"].asString();
    return answered + " [" + rows + "]";
  };

  const auto [statements, absent] = phone.statements("a copy", "b_e0000000");
  std::string told;
  std::string last;
  std::vector<std::string> waits;
  for (std::size_t nth = 0; nth < statements.size(); ++nth) {
    const std::string tree = numbered("b_e", static_cast<int>(nth) + 1);
    const test::Passed passed = test::pass(one, nth, [&] { return phone.sends("a copy", tree); },
                                           [&] { return does(another, "Jane", {Act::create, Act::plantOak, Act::open}, tree); });
    CHECK_EQ(passed.passing, "ok");
    if (passed.waited) waits.push_back(statements[nth] + " " + std::to_string(nth + 1));
    const std::string copy = copied(passed.held);
    if (copy == last) continue;
    last = copy;
    told += (told.empty() ? "" : ", ") + copy + " from " + statements[nth] + " " + std::to_string(nth + 1);
  }

  CHECK_EQ(absent, "not-found");
  CHECK_EQ(waits, std::vector<std::string>{});
  CHECK_EQ(told, "ok [tag oak] from scopes 1, not-found [] from commit 10");
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}
