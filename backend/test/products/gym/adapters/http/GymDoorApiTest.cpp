#include "test/products/gym/adapters/http/GymApiFixture.h"
#include "test/products/gym/sync/GymDoorFixture.h"

#include "platform/adapters/http/WriteRoutes.h"

#include <cstdlib>
#include <set>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;
using namespace wm::gym;
using namespace wm::gym::apitest;

namespace {

Json::Value sessionArgs(const std::string& id) {
  Json::Value args(Json::objectValue);
  args["sessionId"] = id;
  return args;
}

}

TEST(gym_engine_real_mcp_write_catalog_admits_synced_records_and_keeps_shares) {
  if (!std::getenv("WM_PG_TEST")) SKIP("set WM_PG_TEST=1 for Postgres");
  DoorApis h;
  std::set<std::string> written;
  const auto admit = [&](const std::string& name, const Json::Value& args, bool synced = true) {
    const auto before = h.seq();
    const auto result = h.call(name, args);
    CHECK_FALSE(result.isError);
    if (result.isError) std::cerr << result.content[0]["text"].asString() << "\n";
    if (synced) CHECK(h.seq() > before);
    else CHECK_EQ(h.seq(), before);
    written.insert(name);
    return result;
  };
  admit("create_exercise", exerciseBody("ex_door0001"));
  admit("create_routine", routineBody("rt_door0001"));
  Json::Value note(Json::objectValue);
  note["id"] = "note_door001";
  note["title"] = "Goal";
  note["body"] = "Build strength";
  admit("save_note", note);
  admit("update_exercise", parse(R"({"exerciseId":"bench-press","equipment":"dumbbell","loadCount":2})"));
  Json::Value start = startBody("ses_door0001", h.clock.now - 120000);
  start["routineId"] = "rt_door0001";
  const auto started = admit("start_session", start);
  CHECK_EQ(started.payload["id"].asString(), "ses_door0001");
  Json::Value set = setBody("set_door0001", "bench-press", 80, h.clock.now - 100000);
  set["sessionId"] = "ses_door0001";
  admit("log_set", set);
  Json::Value batch = sessionArgs("ses_door0001");
  batch["sets"] = Json::Value(Json::arrayValue);
  batch["sets"].append(setBody("set_door0002", "bench-press", 82.5, h.clock.now - 80000));
  admit("log_sets", batch);
  Json::Value workout(Json::objectValue);
  workout["id"] = "prop_door003";
  workout["sessionId"] = "ses_door0001";
  workout["entries"] = routineBody("rt_door0001")["entries"];
  workout["entries"].append(parse(R"({"exerciseId":"back-squat"})"));
  // The phone Coach's alone, so it comes through the Coach door, for the discard below to kill.
  ReadReceipt coach;
  REQUIRE(!h.tools.callTool("propose_workout_change", workout, ToolCaller{h.user, ToolScope::everything()},
                            ProposalSource{ProposalDoor::ask, "", "", std::nullopt}, coach).isError);
  Json::Value finish = sessionArgs("ses_door0001");
  finish["finishedAt"] = Json::UInt64(h.clock.now - 60000);
  admit("finish_session", finish);
  const auto shared = admit("share_session", sessionArgs("ses_door0001"), false);
  REQUIRE(shared.payload["token"].isString());
  CHECK(h.repo.log.sharedSession(shared.payload["token"].asString(), h.clock.now));
  admit("revoke_share", sessionArgs("ses_door0001"), false);
  CHECK_FALSE(h.repo.log.sharedSession(shared.payload["token"].asString(), h.clock.now));
  Json::Value proposal = routineBody("prop_door001", "Push B");
  proposal["routineId"] = "rt_door0001";
  proposal["summary"] = "Adjust the day";
  admit("propose_routine_change", proposal);
  Json::Value removal(Json::objectValue);
  removal["id"] = "prop_door002";
  removal["routineId"] = "rt_door0001";
  removal["summary"] = "Remove the day";
  admit("propose_routine_removal", removal);
  Json::Value imported = startBody("ses_door0002", h.clock.now - 600000);
  imported["finishedAt"] = Json::UInt64(h.clock.now - 500000);
  imported["sets"] = Json::Value(Json::arrayValue);
  imported["sets"].append(setBody("set_door0003", "bench-press", 70, h.clock.now - 550000));
  admit("import_session", imported);
  admit("discard_session", sessionArgs("ses_door0001"));
  for (const auto& tool : h.tools.declareTools())
    if (tool.access != Access::read) CHECK(written.contains(tool.name()));
  CHECK_EQ(written.size(), std::size_t{14});
  PgLease lease{*doortest::pool()};
  pqxx::work txn{*lease};
  const auto spent = txn.exec_params("select type,id from sync_spent where scope_key=$1 order by type,id", "acct:" + h.user.str() + "/gym");
  // The discarded workout, its two sets and the workout proposal it killed.
  CHECK_EQ(spent.size(), std::size_t{4});
  const auto metadata = txn.exec("select seq,born,name_stamp from gym_routines where id='rt_door0001'");
  REQUIRE_EQ(metadata.size(), std::size_t{1});
  CHECK(metadata[0]["seq"].as<long long>() > 0);
  CHECK_FALSE(metadata[0]["born"].is_null());
  CHECK_FALSE(metadata[0]["name_stamp"].is_null());
  CHECK(h.failures.messages.empty());
}

// What Coach writes carries its door, and a proposal the conversation it was written in.
TEST(gym_engine_real_coach_records_keep_their_door_and_conversation) {
  if (!std::getenv("WM_PG_TEST")) SKIP("set WM_PG_TEST=1 for Postgres");
  DoorApis h;
  const ThreadId thread{"thr_doormcp01"};
  const auto coach = [&](const std::string& name, const Json::Value& args) {
    ReadReceipt run;
    return h.tools.callTool(name, args, ToolCaller{h.user, ToolScope::everything()},
                            ProposalSource{ProposalDoor::ask, "", "", thread}, run);
  };
  REQUIRE(!coach("create_routine", routineBody("rt_doorcoach")).isError);
  Json::Value proposal = routineBody("prop_coach001", "Push B");
  proposal.removeMember("position");
  proposal["routineId"] = "rt_doorcoach";
  REQUIRE(!coach("propose_routine_change", proposal).isError);
  Json::Value start = startBody("ses_coach001", h.clock.now - 120000);
  start["routineId"] = "rt_doorcoach";
  REQUIRE(!h.call("start_session", start).isError);
  std::vector<RoutineEntry> plan = h.repo.program.routine(h.user, RoutineId{"rt_doorcoach"})->entries;
  plan.push_back(RoutineEntry{static_cast<int>(plan.size()) + 1, ExerciseId{"back-squat"}, {}, std::nullopt});
  REQUIRE(h.door.proposeWorkout(h.user, WorkoutProposalWrite{ProposalId{"wprop_coach01"}, SessionId{"ses_coach001"}, "Add squats",
                                plan, ProposalSource{ProposalDoor::ask, "", "", thread}}).proposal);
  const auto stored = h.repo.program.proposal(h.user, ProposalId{"prop_coach001"});
  REQUIRE(stored);
  CHECK_EQ(stored->head.source.door, ProposalDoor::ask);
  CHECK_EQ(stored->head.source.thread, std::optional<ThreadId>{thread});
  PgLease connection{*doortest::pool()};
  pqxx::work txn{*connection};
  const auto routine = txn.exec("select created_door,created_door_stamp from gym_routines where id='rt_doorcoach'");
  REQUIRE_EQ(routine.size(), std::size_t{1});
  CHECK_EQ(routine[0]["created_door"].as<std::string>(), "ask");
  CHECK_FALSE(routine[0]["created_door_stamp"].is_null());
  const auto workout = txn.exec("select thread_id from gym_workout_proposals where id='wprop_coach01'");
  REQUIRE_EQ(workout.size(), std::size_t{1});
  CHECK_EQ(workout[0]["thread_id"].as<std::string>(), thread.str());
  CHECK(h.failures.messages.empty());
}

// A workout proposal the door refuses before admitting writes nothing, and the door's write line names the refusal.
TEST(gym_engine_workout_proposal_refused_before_admission_names_its_refusal_on_the_door_line) {
  if (!std::getenv("WM_PG_TEST")) SKIP("set WM_PG_TEST=1 for Postgres");
  DoorApis h;
  REQUIRE(!h.call("create_routine", routineBody("rt_doorwp01")).isError);
  Json::Value start = startBody("ses_doorwp01", h.clock.now - 120000);
  start["routineId"] = "rt_doorwp01";
  REQUIRE(!h.call("start_session", start).isError);
  Json::Value unchanged(Json::objectValue);
  unchanged["id"] = "wprop_door01";
  unchanged["sessionId"] = "ses_doorwp01";
  unchanged["entries"] = routineBody("rt_doorwp01")["entries"];
  Json::Value absent = unchanged;
  absent["sessionId"] = "ses_absent01";
  const auto before = h.seq();
  std::vector<std::string> lines;
  installWriteSink([&](const WriteCompletion& completion) { lines.push_back(completion.operation + " | " + completion.outcome); });
  const auto coach = [&](const Json::Value& args) {
    ReadReceipt run;
    return h.tools.callTool("propose_workout_change", args, ToolCaller{h.user, ToolScope::everything()},
                            ProposalSource{ProposalDoor::ask, "", "", std::nullopt}, run);
  };
  CHECK(coach(unchanged).isError);
  CHECK(coach(absent).isError);
  installWriteSink({});
  CHECK_EQ(h.seq(), before);
  CHECK_EQ(lines, (std::vector<std::string>{"sync.admit | ok", "gym.server_call | no-change", "sync.admit | ok", "gym.server_call | unknown-record"}));
  CHECK(h.failures.messages.empty());
}
