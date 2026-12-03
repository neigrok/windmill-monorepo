#include "products/roadmap/adapters/postgres/PgOpLog.h"

#include "platform/adapters/json/JsonText.h"
#include "products/roadmap/adapters/json/CommandJson.h"
#include "test/PgTestPool.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <cstdlib>
#include <string>
#include <vector>

// The op log against the real table: opt-in, runs only when WM_PG_TEST is set.
using namespace wm;

namespace {

const char* kNeedsPostgres = "WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7";
const TreeId kTree{std::string("pgtest-op-log")};
const UserId kOwner{std::string("00000000-0000-4000-8000-0000000000a1")};

void reset() {
  PgLease conn{*pgTestPool()};
  pqxx::work txn{*conn};
  txn.exec_params("INSERT INTO users(id,email) VALUES($1::uuid,'pg-op-log@example.test') ON CONFLICT(id) DO NOTHING", kOwner.str());
  txn.exec_params("DELETE FROM tree_ops WHERE tree_id = $1", kTree.str());
  txn.commit();
}

// A row of the log as the binding writes it: `kind` and `payload` a command's, its stamp `hlc`.
void insert(const TreeId& tree, long long seq, const std::string& kind, const std::string& payload, const std::string& hlc) {
  PgLease conn{*pgTestPool()};
  pqxx::work txn{*conn};
  txn.exec_params("INSERT INTO tree_ops (tree_id, seq, actor_id, op_id, kind, payload, hlc) VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7)",
                  tree.str(), seq, kOwner.str(), "op-" + std::to_string(seq), kind, payload, hlc);
  txn.commit();
}
}

// Each tree's own rows past a head, in seq order, a row the server can no longer decode left out; another tree's rows and
// the ones at or below the head are not among them.
TEST(pg_op_log_answers_each_trees_own_decodable_rows_past_a_head_in_seq_order) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  const TreeId other{std::string("pgtest-op-log-other")};
  const auto clearOther = [&] {
    PgLease conn{*pgTestPool()};
    pqxx::work txn{*conn};
    txn.exec_params("DELETE FROM tree_ops WHERE tree_id = $1", other.str());
    txn.commit();
  };
  clearOther();
  for (long long seq : {1, 2, 3, 5}) insert(kTree, seq, "CreateNode", R"({"id":"a","label":"A","color":"sky"})", "10:0:srv");
  insert(kTree, 4, "NoSuchDeed", "{}", "11:0:srv");
  insert(other, 7, "CreateNode", R"({"id":"b","label":"B","color":"sky"})", "12:0:srv");
  PgOpLog log{pgTestPool()};

  std::vector<Seq> read;
  for (const AppliedOp& op : log.since(kTree, 1)) read.push_back(op.seq);
  CHECK_EQ(read, (std::vector<Seq>{2, 3, 5}));
  CHECK(log.since(kTree, 5).empty());
  REQUIRE_EQ(log.since(other, 0).size(), 1u);
  CHECK_EQ(log.since(other, 0)[0].opId, std::string("op-7"));
  clearOther();
}

// A node has no position, but the log holds the rows an earlier image wrote: a create carrying x and y, a move, and a
// Batch holding a move. The log reads every one — a row it could not decode would be skipped, and a Batch with it —
// the create without its x and y, the move as a command that carries nothing.
TEST(pg_op_log_reads_the_rows_an_earlier_image_wrote_that_set_a_position) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  insert(kTree, 1, "CreateNode", R"({"id":"a","label":"A","color":"sky","x":3,"y":4})", "1:0:srv");
  insert(kTree, 2, "RepositionNode", R"({"id":"a","x":5,"y":6})", "2:0:srv");
  insert(kTree, 3, "Batch", R"({"commands":[{"kind":"RepositionNode","payload":{"id":"a","x":7,"y":8}},
                                            {"kind":"RenameNode","payload":{"id":"a","label":"Alpha"}}]})", "3:0:srv");

  PgOpLog log{pgTestPool()};
  std::vector<std::string> read;
  for (const AppliedOp& op : log.since(kTree, 0))
    read.push_back(std::to_string(op.seq) + " " + commandKind(op.command) + " " + dump(commandPayload(op.command)));
  CHECK_EQ(read, (std::vector<std::string>{
                     R"(1 CreateNode {"color":"sky","icon":"","id":"a","label":"A"})",
                     "2 RepositionNode {}",
                     R"(3 Batch {"commands":[{"kind":"RepositionNode","payload":{}},)"
                     R"({"kind":"RenameNode","payload":{"id":"a","label":"Alpha"}}]})"}));
}
