#include "products/gym/sync/GymRules.h"

#include "products/gym/domain/Proposal.h"
#include "products/gym/domain/Training.h"

#include "platform/adapters/json/JsonSchema.h"
#include "platform/application/WriteObservation.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/domain/sync/TextMerge.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cstdio>
#include <functional>
#include <set>

namespace wm::gym::engine {

using namespace sync;

const Row* GymFacts::row(const std::string& type, const std::string& id) const {
  for (const Row& row : rows) if (row.t == type && row.id.column() == id) return &row;
  const auto found = locked.find({type, id});
  return found != locked.end() && found->second.stored ? &*found->second.stored : nullptr;
}

IdState::Kind GymFacts::identity(const std::string& type, const std::string& id) const {
  if (const auto found = locked.find({type, id}); found != locked.end()) return found->second.state.kind;
  const Row* stored = row(type, id);
  if (stored) return stored->alive() ? IdState::Kind::alive : IdState::Kind::dead;
  return IdState::Kind::none;
}

Json::Value value(const Row* row, const std::string& field) {
  if (!row) return {};
  const auto found = row->lattice.f.find(field);
  return found == row->lattice.f.end() ? Json::Value() : found->second.value;
}

bool open(const Row& session) {
  return session.alive() && value(&session, "finishedAt").isNull();
}

Ms lastActivity(const GymFacts& facts, const Row& session) {
  std::optional<Ms> last;
  for (const Row& set : facts.rows) {
    if (set.t != "set" || !set.alive() || value(&set, "sessionId") != session.id.json()) continue;
    const Ms at = value(&set, "completedAt").asUInt64();
    last = std::max(last.value_or(at), at);
  }
  return last.value_or(value(&session, "startedAt").asUInt64());
}

namespace {

bool same(const Json::Value& a, const Json::Value& b) { return jcs(a) == jcs(b); }
bool created(const Change& change) { return change.after.alive() && !change.wasAlive(); }
bool died(const Change& change) { return !change.after.alive() && change.wasAlive(); }
bool changed(const Change& change, const std::string& field) {
  return change.after.alive() && change.wasAlive() && !same(value(&*change.stored, field), value(&change.after, field));
}

// A.2 display names: a new blank register is invalid; untouched historical names stand.
bool blankNamed(const Change& change, const std::string& field) {
  const Json::Value name = value(&change.after, field);
  if (!change.after.alive() || !name.isString() || !isBlank(name.asString())) return false;
  if (created(change)) return true;
  const auto before = change.stored->lattice.f.find(field);
  const auto& after = change.after.lattice.f.at(field);
  return before == change.stored->lattice.f.end() || before->second.stamp != after.stamp
      || !same(before->second.value, after.value);
}

Delta deltaFor(const Row& row) {
  Delta delta{.t = row.t, .id = row.id};
  delta.lattice.born = row.lattice.born;
  return delta;
}

Delta fields(const Row& row, const Json::Value& values) {
  Delta delta = deltaFor(row);
  for (const std::string& name : values.getMemberNames()) delta.lattice.f.emplace(name, Reg(values[name], Stamp{}));
  return delta;
}

Delta death(const Row& row) {
  Delta delta = deltaFor(row);
  delta.lattice.life = Life(LifeState::dead, Stamp{});
  return delta;
}

Json::Value object(std::initializer_list<std::pair<const char*, Json::Value>> entries) {
  Json::Value result(Json::objectValue);
  for (const auto& [key, v] : entries) result[key] = v;
  return result;
}

Json::Value renamed(const Json::Value& aliases, const Json::Value& before, const Json::Value& after) {
  Json::Value result(Json::arrayValue);
  result.append(before);
  for (const Json::Value& alias : aliases) {
    if (alias == before || alias == after || result.size() == 5) continue;
    result.append(alias);
  }
  return result;
}

std::string stateOf(const Row& proposal) { return value(&proposal, "state").isNull() ? "pending" : value(&proposal, "state").asString(); }

// Gym Coach §9.1: the lifter's text bound, the states a writer ends in, Coach-only registers, and the final ones.
constexpr std::size_t kMaxQuestionBytes = 8000;
bool writerEnded(const Row& message) {
  const Json::Value state = value(&message, "state");
  return state == "completed" || state == "declined" || state == "failed" || state == "stopped";
}
constexpr std::array<const char*, 5> kCoachRegisters{"replica", "state", "truncated", "receipt", "calls"};
constexpr std::array<const char*, 4> kFinalRegisters{"state", "text", "receipt", "calls"};
// What the admission's line names a rule's refusal by, so those refusals can be counted: a Coach message's calls or
// receipt out of shape, or a load past the load bound.
const WriteMetadataField kRefusalRule{"rule", {"coach-message-shape", "load-bound"}};

// A.2's load bound refuses a load a write enters past ±2,000 kg, and names itself on the admission's line.
void holdLoadBound(const Json::Value& load) {
  if (!load.isNumeric() || withinLoadBound(load.asDouble())) return;
  labelCurrentWrite(kRefusalRule, "load-bound");
  throw Refusal(code::invalid);
}

std::vector<Delta> staleClose(const GymFacts& facts, Ms now) {
  for (const Row& row : facts.rows) {
    if (row.t != "session" || !open(row)) continue;
    const Ms at = lastActivity(facts, row);
    if (now < at || now - at < kStaleMs) return {};
    return {fields(row, object({{"finishedAt", Json::UInt64(at)}, {"closedBy", "stale"}}))};
  }
  return {};
}

void requireAlive(const GymFacts& facts, const std::string& type, const std::string& id) {
  const IdState::Kind state = facts.identity(type, id);
  if (state == IdState::Kind::none || state == IdState::Kind::foreign) throw Refusal(code::unknownRecord);
  if (state == IdState::Kind::dead) throw Refusal(code::recordDead);
}

std::vector<WriteEntry> replayWrite(const GymFacts& facts, const std::string& id, const Json::Value& sets) {
  std::vector<WriteEntry> entries;
  auto add = [&](const std::string& type, const std::string& id) {
    const Row* row = facts.row(type, id);
    if (row && row->alive()) entries.push_back(WriteEntry{.t = type, .id = row->id, .born = row->lattice.born});
  };
  add("session", id);
  for (const Json::Value& set : sets) add("set", set["id"].asString());
  return entries;
}

void append(CommandOutcome& outcome, Delta delta, bool born = false) {
  WriteEntry entry{.t = delta.t, .id = delta.id};
  if (born) entry.born = Stamp{};
  for (const auto& [name, reg] : delta.lattice.f) entry.f.emplace(name, Stamp{});
  outcome.deltas.push_back(std::move(delta));
  outcome.write.push_back(std::move(entry));
}

void checkInterval(const GymFacts& facts, const std::string& id, const Json::Value& args, Ms now) {
  const Ms start = args["startedAt"].asUInt64();
  const Ms finish = args["finishedAt"].asUInt64();
  if (finish < start || finish > now) throw Refusal("bad-instant");
  for (const Json::Value& set : args["sets"]) {
    const Ms at = set["completedAt"].asUInt64();
    if (at < start || at > finish) throw Refusal("bad-instant");
  }
  const Row* crossing = nullptr;
  for (const Row& row : facts.rows) {
    if (row.t != "session" || !row.alive() || row.id.column() == id || value(&row, "finishedAt").isNull()) continue;
    const Ms otherStart = value(&row, "startedAt").asUInt64();
    const Ms otherEnd = std::max(value(&row, "finishedAt").asUInt64(), otherStart + 1);
    if (otherStart >= std::max(finish, start + 1) || start >= otherEnd) continue;
    if (!crossing || std::pair(otherStart, row.id) < std::pair(value(crossing, "startedAt").asUInt64(), crossing->id)) crossing = &row;
  }
  if (crossing) throw Refusal("session-overlap", object({{"sessionId", crossing->id.json()}}));
}

void uniqueIds(const Json::Value& sets) {
  std::set<std::string> ids;
  for (const Json::Value& set : sets) if (!ids.insert(set["id"].asString()).second) throw Refusal(code::invalid);
}

Delta newSession(const GymFacts& facts, const Json::Value& args, bool finished) {
  Delta delta{.t = "session", .id = RecordId(args["id"])};
  delta.lattice.born = Stamp{};
  delta.lattice.life = Life(LifeState::alive, Stamp{});
  delta.lattice.f.emplace("startedAt", Reg(args["startedAt"], Stamp{}));
  if (finished) {
    delta.lattice.f.emplace("finishedAt", Reg(args["finishedAt"], Stamp{}));
    delta.lattice.f.emplace("closedBy", Reg("finish", Stamp{}));
  }
  if (!args.isMember("routineId")) return delta;
  const Row* routine = facts.row("routine", args["routineId"].asString());
  const bool readable = routine && routine->alive();
  const Json::Value plan = readable ? object({{"routine", value(routine, "name")}, {"entries", value(routine, "entries")}}) : Json::Value();
  delta.lattice.f.emplace("routineId", Reg(readable ? args["routineId"] : Json::Value(), Stamp{}));
  delta.lattice.f.emplace("plan", Reg(plan, Stamp{}));
  if (!readable) return delta;
  delta.lattice.f.emplace("historyRoutineId", Reg(args["routineId"], Stamp{}));
  // The routine revision the plan froze at, which a workout's receipt reads to say the routine moved since.
  if (!value(routine, "revision").isNull()) delta.lattice.f.emplace("routineRevision", Reg(value(routine, "revision"), Stamp{}));
  return delta;
}

Delta newSet(const std::string& session, const Json::Value& set, bool correction) {
  Delta delta{.t = "set", .id = RecordId(set["id"])};
  delta.lattice.born = Stamp{};
  delta.lattice.life = Life(LifeState::alive, Stamp{});
  Json::Value f = object({{"sessionId", session}, {"exerciseId", set["exerciseId"]}, {"weightKg", set["weightKg"]},
                         {"reps", set["reps"]}, {"note", set.get("note", "")}, {"completedAt", set["completedAt"]}});
  for (const std::string& name : f.getMemberNames()) delta.lattice.f.emplace(name, Reg(f[name], Stamp{}));
  if (correction) delta.v["setNumber"] = set["setNumber"];
  return delta;
}

std::string supersededReason(const GymFacts& facts, const Row& proposal) {
  if (!value(&proposal, "supersededBy").isNull()) return "replaced";
  const std::string routine = value(&proposal, "routineId").asString();
  if (value(facts.row("routine", routine), "revision") != value(&proposal, "baseRevision")) return "routine-changed";
  return "superseded";
}

Json::Value proposalChanges(const Json::Value& base, const Json::Value& proposed) {
  auto side = [](const Json::Value& entry) {
    Json::Value result(Json::objectValue);
    for (const char* field : {"sets", "restSeconds"}) if (entry.isMember(field)) result[field] = entry[field];
    return result;
  };
  std::set<Json::ArrayIndex> matched;
  Json::Value changes(Json::arrayValue);
  for (const Json::Value& entry : proposed) {
    Json::Value change = object({{"kind", "added"}, {"exerciseId", entry["exerciseId"]}, {"after", side(entry)}});
    for (Json::ArrayIndex i = 0; i < base.size(); ++i) {
      if (matched.contains(i) || base[i]["exerciseId"] != entry["exerciseId"]) continue;
      matched.insert(i);
      change["before"] = side(base[i]);
      change["kind"] = same(change["before"], change["after"]) ? "kept" : "retargeted";
      break;
    }
    changes.append(change);
  }
  for (Json::ArrayIndex i = 0; i < base.size(); ++i) {
    if (!matched.contains(i)) changes.append(object({{"kind", "removed"}, {"exerciseId", base[i]["exerciseId"]}, {"before", side(base[i])}}));
  }
  return changes;
}

// The document a diff proposes: every line but the removed ones, in order.
Json::Value documentOf(const Json::Value& changes) {
  Json::Value document(Json::arrayValue);
  for (const Json::Value& change : changes) {
    if (change["kind"] == "removed") continue;
    Json::Value entry = change["after"];
    entry["exerciseId"] = change["exerciseId"];
    document.append(entry);
  }
  return document;
}

// The apply count of a diff, what a card, a sheet and a receipt say: every line not kept and every kept line that moved.
int changeCountOf(const Json::Value& base, const Json::Value& changes) {
  int count = 0;
  std::set<Json::ArrayIndex> matched;
  std::vector<PlacedLine> retained;
  int place = 0;
  for (const Json::Value& change : changes) {
    if (change["kind"] != "kept") ++count;
    if (change["kind"] == "removed") continue;
    const int to = place++;
    if (change["kind"] == "added") continue;
    for (Json::ArrayIndex i = 0; i < base.size(); ++i) {
      if (matched.contains(i) || base[i]["exerciseId"] != change["exerciseId"]) continue;
      matched.insert(i);
      retained.push_back({change["kind"] == "kept", static_cast<int>(i), to});
      break;
    }
  }
  return count + keptLinesMoved(retained);
}

Json::Value planEntries(const Json::Value& plan) {
  return plan["entries"].isArray() ? plan["entries"] : Json::Value(Json::arrayValue);
}

std::int64_t planRevision(const Row& session) {
  const Json::Value revision = value(&session, "planRevision");
  return revision.isNull() ? 1 : revision.asInt64();
}

// A session takes no plan revision once finished, or once open 4 h or more past its last activity.
bool closed(const Row& session, Ms lastActivity, Ms now) {
  return !value(&session, "finishedAt").isNull() || (now >= lastActivity && now - lastActivity >= kStaleMs);
}

// The movements a session holds an alive set of, among the rows given.
std::set<std::string> loggedMovements(const std::vector<const Row*>& rows, const Json::Value& session) {
  std::set<std::string> logged;
  for (const Row* set : rows)
    if (set->t == "set" && set->alive() && value(set, "sessionId") == session) logged.insert(value(set, "exerciseId").asString());
  return logged;
}

// A.2's logged-movement rule: the first logged movement, in the order the two plans name movements, whose entries
// differ between them. A movement with a logged set keeps its plan.
std::optional<std::string> changedLoggedMovement(const Json::Value& before, const Json::Value& after, const std::set<std::string>& logged) {
  auto entriesOf = [](const Json::Value& entries, const Json::Value& exercise) {
    Json::Value named(Json::arrayValue);
    for (const Json::Value& entry : entries) if (entry["exerciseId"] == exercise) named.append(entry);
    return named;
  };
  for (const Json::Value* plan : {&before, &after}) {
    for (const Json::Value& entry : *plan) {
      const Json::Value& exercise = entry["exerciseId"];
      if (logged.contains(exercise.asString()) && !same(entriesOf(before, exercise), entriesOf(after, exercise))) return exercise.asString();
    }
  }
  return std::nullopt;
}

// The rows a rule reads a record from: the intent's joined rows during a check, the stored ones in a command.
using Current = std::function<const Row*(const std::string& type, const Json::Value& id)>;

// A.2's load floor: a barbell or a pair of dumbbells carries 0 kg or more; every other loading keeps its sign, an
// assisted machine's included. A movement the account cannot name has no floor here.
bool floored(const GymFacts& facts, const Current& current, const Json::Value& exercise) {
  const Row* name = current("exerciseName", exercise);
  const Json::Value seed = exercise.isString() ? facts.books["seeds"][exercise.asString()] : Json::Value();
  Json::Value equipment = value(name, "equipment");
  if (equipment.isNull()) equipment = value(current("exercise", exercise), "equipment");
  if (equipment.isNull()) equipment = seed["equipment"];
  Json::Value loadCount = value(name, "loadCount");
  if (loadCount.isNull()) loadCount = seed["loadCount"];
  const bool single = loadCount.isIntegral() && loadCount.asInt() == 1;
  return equipment == "barbell" || (equipment == "dumbbell" && !single);
}

// A.2's load rules judge only what a write of targets sets: an entry a write leaves as it stood keeps what it held.
bool heldAsItStood(const Json::Value& before, const Json::Value& entry) {
  return std::any_of(before.begin(), before.end(), [&](const Json::Value& line) {
    return line["exerciseId"] == entry["exerciseId"] && same(line["sets"], entry["sets"]);
  });
}

// A.2's load bound over a write of targets: every load of an entry it sets lies within ±2,000 kg.
void checkLoadBound(const Json::Value& before, const Json::Value& after) {
  for (const Json::Value& entry : after) {
    if (heldAsItStood(before, entry)) continue;
    for (const Json::Value& set : entry["sets"]) holdLoadBound(set["weightKg"]);
  }
}

// A.2's load floor over a write of targets: an entry it sets takes its movement's floor.
void checkLoadFloor(const GymFacts& facts, const Current& current, const Json::Value& before, const Json::Value& after) {
  for (const Json::Value& entry : after) {
    if (heldAsItStood(before, entry) || !floored(facts, current, entry["exerciseId"])) continue;
    for (const Json::Value& set : entry["sets"])
      if (set["weightKg"].isNumeric() && set["weightKg"].asDouble() < 0) throw Refusal(code::invalid);
  }
}

// Why a workout proposal cannot apply, first match wins: a newer proposal replaced it, its workout closed, the plan
// moved past its base, or a movement it changes was logged since. Nothing: it applies.
std::optional<std::string> workoutReason(const GymFacts& facts, const Row& proposal, Ms now) {
  if (!value(&proposal, "supersededBy").isNull()) return "replaced";
  const Row* session = facts.row("session", value(&proposal, "sessionId").asString());
  if (!session || !session->alive() || closed(*session, lastActivity(facts, *session), now)) return "workout-finished";
  if (stateOf(proposal) == "superseded" || planRevision(*session) != value(&proposal, "baseRevision").asInt64()) return "workout-changed";
  std::vector<const Row*> rows;
  for (const Row& row : facts.rows) rows.push_back(&row);
  if (changedLoggedMovement(planEntries(value(session, "plan")), documentOf(value(&proposal, "changes")), loggedMovements(rows, session->id.json())))
    return "workout-moved";
  return std::nullopt;
}

// gym.applyWorkoutProposal and gym.dismissWorkoutProposal: an apply writes the proposal's document as the workout's
// plan and keeps a receipt; a dismissal runs no workout check on a pending proposal.
GymOutcome settleWorkoutProposal(bool apply, const std::string& id, const GymFacts& facts, Ms now) {
  GymOutcome result;
  if (apply && facts.books["workoutProposalApplies"].isMember(id)) return result;
  requireAlive(facts, "workoutProposal", id);
  const Row& proposal = *facts.row("workoutProposal", id);
  const std::string state = stateOf(proposal);
  if (apply) {
    result.receiptKind = "workoutProposalApplies";
    result.receiptId = id;
    result.receipt = true;
  }
  if (state == (apply ? "applied" : "dismissed")) return result;
  if (state == "applied" || state == "dismissed") throw Refusal("proposal-settled", object({{"state", state}}));
  if (apply || state == "superseded")
    if (const auto reason = workoutReason(facts, proposal, now)) throw Refusal("proposal-superseded", object({{"reason", *reason}}));
  if (!apply) {
    append(result.command, fields(proposal, object({{"state", "dismissed"}, {"settledAt", Json::UInt64(now)}})));
    return result;
  }
  const Row& session = *facts.row("session", value(&proposal, "sessionId").asString());
  const Json::Value plan = object({{"routine", value(&session, "plan")["routine"]}, {"entries", documentOf(value(&proposal, "changes"))}});
  const Current stored = [&](const std::string& type, const Json::Value& id) { return id.isString() ? facts.row(type, id.asString()) : nullptr; };
  checkLoadBound(planEntries(value(&session, "plan")), plan["entries"]);
  checkLoadFloor(facts, stored, planEntries(value(&session, "plan")), plan["entries"]);
  append(result.command, fields(proposal, object({{"state", "applied"}, {"settledAt", Json::UInt64(now)}})));
  append(result.command, fields(session, object({{"plan", plan}})));
  return result;
}

}

// The shapes a Coach message's calls and receipt take, as every client writes them (gym/domain/coach-message.schema.json).
std::string_view coachMessageSchemaText();

std::vector<Delta> checkGym(const GymFacts& facts, const std::vector<Change>& changes, const Intent& intent, bool server, Ms now) {
  const std::map<std::string, std::vector<std::string>> authored{
      {"routine", {"revision", "createdEntries"}}, {"proposal", {"baseRevision", "baseName", "changeCount"}}, {"note", {"updatedAt"}},
      {"session", {"planRevision", "routineRevision"}}, {"workoutProposal", {"baseRevision", "changeCount"}}};
  for (const Delta& delta : intent.d) {
    if (delta.t == "routineCreation") throw Refusal(code::invalid);
    const auto found = authored.find(delta.t);
    if (found != authored.end()) for (const std::string& field : found->second)
      if (delta.lattice.f.contains(field)) throw Refusal(code::invalid);
  }
  using Key = std::pair<std::string, std::string>;
  std::map<Key, Row> joined;
  std::set<std::string> futureProposals;
  std::map<std::pair<std::string, std::string>, std::int64_t> numbers;
  for (const Row& row : facts.rows) {
    joined.insert_or_assign({row.t, row.id.column()}, row);
    if (row.t != "set" || !row.alive()) continue;
    const auto number = row.v.find("setNumber");
    if (number == row.v.end()) continue;
    auto& highest = numbers[{value(&row, "sessionId").asString(), value(&row, "exerciseId").asString()}];
    highest = std::max(highest, number->second.asInt64());
  }
  for (const Change& change : changes) {
    joined.insert_or_assign({change.after.t, change.after.id.column()}, change.after);
    if ((change.after.t == "proposal" || change.after.t == "workoutProposal") && created(change)) futureProposals.insert(change.after.id.column());
  }
  auto current = [&](const std::string& type, const Json::Value& id) -> const Row* {
    if (!id.isString()) return nullptr;
    const auto found = joined.find({type, id.asString()});
    return found == joined.end() ? nullptr : &found->second;
  };
  auto known = [&](const Json::Value& id) {
    if (!id.isString()) return false;
    if (facts.books["seeds"].isMember(id.asString())) return true;
    const Row* exercise = current("exercise", id);
    return exercise && exercise->alive();
  };
  auto activity = [&](const Row& session) {
    std::optional<Ms> last;
    for (const auto& [key, set] : joined) {
      if (set.t != "set" || !set.alive() || value(&set, "sessionId") != session.id.json()) continue;
      const Ms at = value(&set, "completedAt").asUInt64();
      last = std::max(last.value_or(at), at);
    }
    return last.value_or(value(&session, "startedAt").asUInt64());
  };
  auto rowsOf = [&](const std::string& type) {
    std::vector<const Row*> rows;
    for (const auto& [key, row] : joined) if (row.t == type) rows.push_back(&row);
    return rows;
  };
  // A replica's write held to D-19: the intent guards the register at the stamp it read, the absent one included.
  auto guarded = [&](const std::string& type, const Json::Value& id, const std::string& field, const Row* row) {
    std::optional<Stamp> stamp;
    if (row) if (const auto reg = row->lattice.f.find(field); reg != row->lattice.f.end()) stamp = reg->second.stamp;
    return std::any_of(intent.guard.begin(), intent.guard.end(), [&](const Guard& guard) {
      return guard.t == type && guard.id.json() == id && guard.field == field && guard.stamp == stamp;
    });
  };
  // A.2's plan revision rules, shared by a plan write and a workout proposal: no empty set scheme, known movements,
  // and no second entry of a movement the plan held once or not at all.
  auto checkPlanShape = [&](const Json::Value& before, const Json::Value& after) {
    auto count = [](const Json::Value& entries, const Json::Value& exercise) {
      return std::count_if(entries.begin(), entries.end(), [&](const Json::Value& entry) { return entry["exerciseId"] == exercise; });
    };
    for (const Json::Value& entry : after) if (entry.isMember("sets") && entry["sets"].empty()) throw Refusal(code::invalid);
    for (const Json::Value& entry : after) if (!known(entry["exerciseId"])) throw Refusal("unknown-exercise");
    for (const Json::Value& entry : after)
      if (count(after, entry["exerciseId"]) > std::max<std::ptrdiff_t>(count(before, entry["exerciseId"]), 1)) throw Refusal(code::invalid);
  };
  // A.2's logged-movement rule over the intent's joined sets: a net plan change, whatever wrote it, and a workout
  // proposal's document keep every logged movement's entries.
  auto checkLoggedKept = [&](const Json::Value& before, const Json::Value& after, const Json::Value& session) {
    if (const auto logged = changedLoggedMovement(before, after, loggedMovements(rowsOf("set"), session)))
      throw Refusal("plan-logged", object({{"exerciseId", *logged}}));
  };
  std::vector<Delta> appended;
  auto append = [&](Delta delta) {
    auto [position, inserted] = joined.try_emplace(Key{delta.t, delta.id.column()}, delta.t, delta.id);
    Row& row = position->second;
    if (delta.lattice.life) row.lattice.life = delta.lattice.life;
    for (const auto& [field, reg] : delta.lattice.f) row.lattice.f.insert_or_assign(field, reg);
    appended.push_back(std::move(delta));
  };
  for (const Change& change : changes) {
    const Row& after = change.after;
    if (after.t != "routine" || !after.alive()) continue;
    const bool fresh = created(change);
    if (!fresh && !changed(change, "name") && !changed(change, "entries")) continue;
    const Json::Value prior = value(change.stored ? &*change.stored : nullptr, "revision");
    if (!fresh && (prior.isNull() || prior.asInt64() >= 2'147'483'647)) throw Refusal(code::invalid);
    Json::Value values = object({{"revision", fresh ? Json::Value(1) : Json::Value(prior.asInt64() + 1)}});
    if (fresh) values["createdEntries"] = value(&after, "entries").size();
    append(fields(after, values));
  }
  for (const Change& change : changes) {
    const Row& after = change.after;
    if (after.t == "set") {
      if (after.alive()) {
        const auto supplied = after.v.find("setNumber");
        if (supplied != after.v.end() && (supplied->second.asInt64() < 1 || supplied->second.asInt64() > 2'147'483'647)) throw Refusal(code::invalid);
      }
      if (created(change) || changed(change, "weightKg")) holdLoadBound(value(&after, "weightKg"));
      if (!created(change)) {
        for (const Delta& delta : intent.d) {
          if (delta.t == "set" && delta.id == after.id && delta.lattice.f.contains("completedAt") && change.stored) throw Refusal(code::invalid);
        }
        continue;
      }
      const Row* session = current("session", value(&after, "sessionId"));
      const bool command = std::find(change.createdBy.begin(), change.createdBy.end(), Source::command) != change.createdBy.end();
      if (!command && session && session->alive()) {
        const Json::Value finished = value(session, "finishedAt");
        if (!finished.isNull()) {
          const Ms at = value(&after, "completedAt").asUInt64();
          if (value(session, "closedBy") != "stale" || at > finished.asUInt64() + kStaleMs) throw Refusal("session-finished");
          if (at > finished.asUInt64()) append(fields(*session, object({{"finishedAt", Json::UInt64(at)}})));
        }
      }
      if (!known(value(&after, "exerciseId"))) throw Refusal("unknown-exercise");
      if (change.isNew) {
        auto& highest = numbers[{value(&after, "sessionId").asString(), value(&after, "exerciseId").asString()}];
        const auto supplied = after.v.find("setNumber");
        const std::int64_t number = supplied == after.v.end() ? highest + 1 : supplied->second.asInt64();
        if (number > 2'147'483'647) throw Refusal(code::invalid);
        highest = std::max(highest, number);
      }
      continue;
    }
    if (after.t == "session") {
      if (created(change)) {
        if (std::any_of(change.createdBy.begin(), change.createdBy.end(), [](Source source) { return source != Source::command; })) throw Refusal(code::invalid);
        continue;
      }
      if (died(change)) {
        const Row& prior = *change.stored;
        const Ms at = activity(prior);
        if (value(&prior, "finishedAt").isNull() && (now < at || now - at < kStaleMs)) throw Refusal("session-open");
        for (const auto& [key, row] : joined) {
          if ((row.t == "set" || row.t == "workoutProposal") && row.alive() && value(&row, "sessionId") == after.id.json()) append(death(row));
        }
        continue;
      }
      if (!after.alive() || !change.stored) continue;
      const Row& prior = *change.stored;
      const bool planWritten = std::any_of(intent.d.begin(), intent.d.end(), [&](const Delta& delta) {
        return delta.t == "session" && delta.id == after.id && delta.lattice.f.contains("plan");
      });
      if (planWritten) {
        if (!server && !guarded("session", after.id.json(), "plan", &prior)) throw Refusal(code::invalid);
        const Json::Value before = value(&prior, "plan");
        const Json::Value plan = value(&after, "plan");
        if (before.isNull() || plan.isNull() || !same(plan["routine"], before["routine"])) throw Refusal(code::invalid);
        if (closed(prior, activity(prior), now)) throw Refusal("session-finished");
        checkPlanShape(planEntries(before), planEntries(plan));
        checkLoadBound(planEntries(before), planEntries(plan));
      }
      if (same(value(&prior, "plan"), value(&after, "plan"))) continue;
      checkLoggedKept(planEntries(value(&prior, "plan")), planEntries(value(&after, "plan")), after.id.json());
      const std::int64_t revision = planRevision(prior) + 1;
      if (revision > 2'147'483'647) throw Refusal(code::invalid);
      append(fields(after, object({{"planRevision", Json::Int64(revision)}})));
      for (const Row* proposal : rowsOf("workoutProposal")) {
        if (!proposal->alive() || value(proposal, "sessionId") != after.id.json() || stateOf(*proposal) != "pending") continue;
        append(fields(*proposal, object({{"state", "superseded"}, {"settledAt", Json::UInt64(now)}})));
      }
      continue;
    }
    if (after.t == "workoutProposal") {
      if (!created(change)) continue;
      futureProposals.erase(after.id.column());
      const Json::Value sessionId = value(&after, "sessionId");
      const Row* session = current("session", sessionId);
      if (!server) {
        if (value(&after, "door") != "ask" || !value(&after, "connection").asString().empty() || !value(&after, "agent").asString().empty()) throw Refusal(code::invalid);
        if (!guarded("session", sessionId, "plan", session)) throw Refusal(code::invalid);
      }
      if (!session || !session->alive()) throw Refusal(code::unknownRecord);
      const Json::Value plan = value(session, "plan");
      if (plan.isNull()) throw Refusal(code::invalid);
      if (closed(*session, activity(*session), now)) throw Refusal("session-finished");
      const Json::Value base = planEntries(plan);
      const Json::Value changes = value(&after, "changes");
      const Json::Value proposed = documentOf(changes);
      if (proposed.size() > 50 || !same(changes, proposalChanges(base, proposed))) throw Refusal(code::invalid);
      checkPlanShape(base, proposed);
      checkLoggedKept(base, proposed, sessionId);
      checkLoadBound(base, proposed);
      checkLoadFloor(facts, current, base, proposed);
      append(fields(after, object({{"baseRevision", Json::Int64(planRevision(*session))}, {"changeCount", changeCountOf(base, changes)}})));
      for (const Row* other : rowsOf("workoutProposal")) {
        if (other->id == after.id || futureProposals.contains(other->id.column())) continue;
        if (!other->alive() || stateOf(*other) != "pending" || value(other, "sessionId") != sessionId || value(other, "door") != value(&after, "door")) continue;
        if (value(other, "connection").asString() != value(&after, "connection").asString()) continue;
        append(fields(*other, object({{"state", "superseded"}, {"supersededBy", after.id.json()}, {"settledAt", Json::UInt64(now)}})));
      }
      continue;
    }
    if (after.t == "routine") {
      if (died(change)) {
        for (const auto& [key, row] : joined) {
          if (!row.alive() || value(&row, "routineId") != after.id.json()) continue;
          if (row.t == "proposal") append(death(row));
          if (row.t == "session") append(fields(row, object({{"routineId", Json::Value()}})));
        }
        continue;
      }
      if (!after.alive()) continue;
      if (blankNamed(change, "name")) throw Refusal(code::invalid);
      if (created(change) || changed(change, "entries")) {
        const Json::Value entries = value(&after, "entries");
        if (!entries.isArray() || entries.empty()) throw Refusal(code::invalid);
        for (const Json::Value& entry : entries) {
          if (entry.isMember("sets") && entry["sets"].empty()) throw Refusal(code::invalid);
        }
        for (const Json::Value& entry : entries) if (!known(entry["exerciseId"])) throw Refusal("unknown-exercise");
        const Json::Value before = value(change.isNew || !change.stored ? nullptr : &*change.stored, "entries");
        checkLoadBound(before, entries);
        checkLoadFloor(facts, current, before, entries);
      }
      if (created(change) && value(&after, "createdDoor") == "ask") {
        if (current("routineCreation", after.id.json())) throw Refusal(code::invalid);
        Json::Value snapshot = object({{"id", after.id.json()}, {"name", value(&after, "name")},
            {"position", value(&after, "position").isNull() ? Json::Value(0) : value(&after, "position")},
            {"revision", 1}, {"entries", value(&after, "entries")}});
        int position = 0;
        for (auto& entry : snapshot["entries"]) entry["position"] = ++position;
        Row receipt("routineCreation", after.id);
        append(fields(receipt, object({{"snapshot", snapshot}})));
      }
      if (!changed(change, "name") && !changed(change, "entries")) continue;
      for (const auto& [key, proposal] : joined) {
        if (proposal.t != "proposal" || !proposal.alive() || value(&proposal, "routineId") != after.id.json() || stateOf(proposal) != "pending") continue;
        append(fields(proposal, object({{"state", "superseded"}, {"settledAt", Json::UInt64(now)}})));
      }
      continue;
    }
    if (after.t == "exercise") {
      if (died(change) || (created(change) && value(&after, "stepKg").isNull())) throw Refusal(code::invalid);
      if (blankNamed(change, "name")) throw Refusal(code::invalid);
      if (changed(change, "name")) append(fields(after, object({{"aliases", renamed(value(&after, "aliases"), value(&*change.stored, "name"), value(&after, "name"))}})));
      continue;
    }
    if (after.t == "exerciseName") {
      const Json::Value seed = facts.books["seeds"][after.id.column()];
      if (seed.isNull()) {
        if (!known(after.id.json()) || after.lattice.f.contains("name")) throw Refusal(code::invalid);
        continue;
      }
      if (blankNamed(change, "name")) throw Refusal(code::invalid);
      Json::Value before = value(change.stored ? &*change.stored : nullptr, "name");
      Json::Value next = value(&after, "name");
      if (before.isNull()) before = seed["name"];
      if (next.isNull()) next = seed["name"];
      if (before != next) append(fields(after, object({{"aliases", renamed(value(&after, "aliases"), before, next)}})));
      continue;
    }
    if (after.t == "weighin") {
      using namespace std::chrono;
      const year_month_day day{floor<days>(sys_time<milliseconds>{milliseconds{now + 86'400'000}})};
      char date[11];
      std::snprintf(date, sizeof date, "%04d-%02u-%02u", int(day.year()), unsigned(day.month()), unsigned(day.day()));
      if (after.alive() && after.id.column() > date) throw Refusal("bad-instant");
      continue;
    }
    if (after.t == "note") {
      if (blankNamed(change, "title")) throw Refusal(code::invalid);
      if (created(change) || changed(change, "title") || changed(change, "body")) append(fields(after, object({{"updatedAt", Json::UInt64(now)}})));
      continue;
    }
    if (after.t == "thread") {
      if (created(change) && value(&after, "title").isNull()) throw Refusal(code::invalid);
      if (!died(change)) continue;
      for (const auto& [key, row] : joined) {
        if (!row.alive() || value(&row, "threadId") != after.id.json()) continue;
        if (row.t == "message") append(death(row));
        if (row.t == "proposal" || row.t == "workoutProposal") append(fields(row, object({{"threadId", Json::Value()}})));
      }
      continue;
    }
    if (after.t == "message") {
      if (!after.alive()) continue;
      Json::Value written(Json::objectValue);
      for (const Delta& delta : intent.d) {
        if (delta.t != "message" || delta.id != after.id) continue;
        for (const auto& [field, reg] : delta.lattice.f) written[field] = reg.value;
      }
      if (created(change) && (value(&after, "role").isNull() || value(&after, "at").isNull())) throw Refusal(code::invalid);
      if (value(&after, "role") == "lifter") {
        for (const char* field : kCoachRegisters) if (written.isMember(field)) throw Refusal(code::invalid);
        if (value(&after, "text").asString().size() > kMaxQuestionBytes) throw Refusal(code::invalid);
      } else if (created(change) && value(&after, "replica").isNull()) throw Refusal(code::invalid);
      static const JsonSchema shapes{parseJson(coachMessageSchemaText())};
      if (shapes.violation(written)) {
        labelCurrentWrite(kRefusalRule, "coach-message-shape");
        throw Refusal(code::invalid);
      }
      if (!change.wasAlive() || !writerEnded(*change.stored)) continue;
      for (const char* field : kFinalRegisters) if (written.isMember(field)) throw Refusal("message-final");
      continue;
    }
    if (after.t != "proposal" || !created(change)) continue;
    futureProposals.erase(after.id.column());
    if (!server && (value(&after, "door") != "ask" || !value(&after, "connection").asString().empty() || !value(&after, "agent").asString().empty())) throw Refusal(code::invalid);
    const Json::Value routineId = value(&after, "routineId");
    const Row* routine = current("routine", routineId);
    if (!routine || !routine->alive()) throw Refusal(code::unknownRecord);
    if (!server)
      for (const char* field : {"entries", "name"}) if (!guarded("routine", routineId, field, routine)) throw Refusal(code::invalid);
    const Json::Value proposed = documentOf(value(&after, "changes"));
    if (value(&after, "intent") == "remove" ? !proposed.empty() : proposed.empty() || proposed.size() > 50 || isBlank(value(&after, "proposedName").asString())) throw Refusal(code::invalid);
    for (const Json::Value& entry : proposed) {
      if (entry.isMember("sets") && entry["sets"].empty()) throw Refusal(code::invalid);
    }
    if (!same(value(&after, "changes"), proposalChanges(value(routine, "entries"), proposed))) throw Refusal(code::invalid);
    for (const Json::Value& entry : proposed) if (!known(entry["exerciseId"])) throw Refusal("unknown-exercise");
    checkLoadBound(value(routine, "entries"), proposed);
    checkLoadFloor(facts, current, value(routine, "entries"), proposed);
    append(fields(after, object({{"baseRevision", value(routine, "revision")},
        {"baseName", value(routine, "name")},
        {"changeCount", changeCountOf(value(routine, "entries"), value(&after, "changes")) + (value(routine, "name") == value(&after, "proposedName") ? 0 : 1)}})));
    for (const auto& [key, other] : joined) {
      if (other.t != "proposal" || other.id == after.id || futureProposals.contains(other.id.column())) continue;
      if (!other.alive() || stateOf(other) != "pending" || value(&other, "routineId") != routineId || value(&other, "door") != value(&after, "door")) continue;
      if (value(&other, "connection").asString() != value(&after, "connection").asString()) continue;
      append(fields(other, object({{"state", "superseded"}, {"supersededBy", after.id.json()}, {"settledAt", Json::UInt64(now)}})));
    }
  }
  return appended;
}

GymOutcome runGym(const std::string& name, const Json::Value& args, const Json::Value& rawArgs, const GymFacts& facts, Ms now) {
  GymOutcome result;
  CommandOutcome& outcome = result.command;
  if (name == "gym.closeStale") {
    outcome.deltas = staleClose(facts, now);
    return result;
  }
  if (name == "gym.start") {
    outcome.deltas = staleClose(facts, now);
    const std::string called = args["id"].asString();
    const Json::Value receipt = facts.books["starts"][called];
    const Row* own = facts.row("session", called);
    if (!receipt.isNull() || own) {
      const std::string resolved = receipt.isNull() ? called : receipt.asString();
      const Row* session = facts.row("session", resolved);
      if (!session || !session->alive()) return result;
      WriteEntry entry{.t = "session", .id = session->id, .born = session->lattice.born};
      if (resolved != called) entry.from = RecordId(called);
      outcome.write.push_back(std::move(entry));
      return result;
    }
    for (const Row& session : facts.rows) {
      if (session.t != "session" || !open(session)) continue;
      if (std::any_of(outcome.deltas.begin(), outcome.deltas.end(), [&](const Delta& delta) { return delta.id == session.id; })) continue;
      if (!args["joinOpenSession"].asBool()) throw Refusal("session-open");
      result.receiptKind = "starts";
      result.receiptId = called;
      result.receipt = session.id.json();
      outcome.write.push_back(WriteEntry{.t = "session", .id = session.id, .from = RecordId(called), .born = session.lattice.born});
      return result;
    }
    result.receiptKind = "starts";
    result.receiptId = called;
    result.receipt = called;
    append(outcome, newSession(facts, args, false), true);
    return result;
  }
  if (name == "gym.importSession") {
    outcome.deltas = staleClose(facts, now);
    const std::string id = args["id"].asString();
    const Json::Value receipt = facts.books["imports"][id];
    if (!receipt.isNull() || facts.books["importHashes"].isMember(id)) {
      const Json::Value hash = facts.books["importHashes"][id];
      if (hash.isString() ? hash.asString() != sha256(jcs(rawArgs)).hex() : !same(receipt, rawArgs)) throw Refusal("payload-conflict");
      outcome.write = replayWrite(facts, id, args["sets"]);
      return result;
    }
    const IdState::Kind state = facts.identity("session", id);
    if (state == IdState::Kind::alive || state == IdState::Kind::dead) throw Refusal("payload-conflict");
    if (state == IdState::Kind::foreign) throw Refusal(code::idTaken);
    uniqueIds(args["sets"]);
    checkInterval(facts, id, args, now);
    append(outcome, newSession(facts, args, true), true);
    for (const Json::Value& set : args["sets"]) append(outcome, newSet(id, set, false), true);
    result.receiptKind = "imports";
    result.receiptId = id;
    result.receipt = rawArgs;
    return result;
  }
  if (name == "gym.correctSession") {
    const std::string id = args["sessionId"].asString();
    requireAlive(facts, "session", id);
    const std::string request = args["requestId"].asString();
    const Json::Value receipt = facts.books["corrections"][request];
    if (!receipt.isNull()) {
      const Json::Value hash = facts.books["correctionHashes"][request];
      const bool conflict = hash.isString() ? hash.asString() != sha256(jcs(rawArgs)).hex() : !same(receipt["args"], rawArgs);
      if (receipt["sessionId"] != args["sessionId"] || conflict) throw Refusal("payload-conflict");
      outcome.write = replayWrite(facts, id, args["sets"]);
      return result;
    }
    const Row& session = *facts.row("session", id);
    if (open(session)) throw Refusal("session-open");
    if (args["sets"].empty()) throw Refusal(code::invalid);
    uniqueIds(args["sets"]);
    std::set<std::pair<std::string, std::int64_t>> numbers;
    for (const Json::Value& set : args["sets"]) if (!numbers.emplace(set["exerciseId"].asString(), set["setNumber"].asInt64()).second) throw Refusal(code::invalid);
    checkInterval(facts, id, args, now);
    const bool preserve = args.get("preserveOtherSets", false).asBool();
    std::set<std::string> named;
    for (const Json::Value& set : args["sets"]) named.insert(set["id"].asString());
    if (preserve) for (const Row& row : facts.rows) {
      if (row.t != "set" || !row.alive() || value(&row, "sessionId") != args["sessionId"] || named.contains(row.id.column())) continue;
      const Ms completed = value(&row, "completedAt").asUInt64();
      if (completed < args["startedAt"].asUInt64() || completed > args["finishedAt"].asUInt64()) throw Refusal("bad-instant");
      if (!numbers.emplace(value(&row, "exerciseId").asString(), row.v.at("setNumber").asInt64()).second) throw Refusal(code::invalid);
    }
    append(outcome, fields(session, object({{"startedAt", args["startedAt"]}, {"finishedAt", args["finishedAt"]}, {"closedBy", "finish"}, {"displayName", args["routineName"]}})));
    for (const Json::Value& set : args["sets"]) {
      const std::string setId = set["id"].asString();
      const Row* prior = facts.row("set", setId);
      if (!prior || !prior->alive() || value(prior, "sessionId") != args["sessionId"]) {
        append(outcome, newSet(id, set, true), true);
        continue;
      }
      if (value(prior, "exerciseId") != set["exerciseId"]) throw Refusal(code::invalid);
      Json::Value f = object({{"weightKg", set["weightKg"]}, {"reps", set["reps"]}, {"completedAt", set["completedAt"]}});
      if (set.isMember("note")) f["note"] = set["note"];
      Delta delta = fields(*prior, f);
      delta.v["setNumber"] = set["setNumber"];
      append(outcome, std::move(delta));
    }
    if (!preserve) for (const Row& row : facts.rows) if (row.t == "set" && row.alive() && value(&row, "sessionId") == args["sessionId"] && !named.contains(row.id.column())) outcome.deltas.push_back(death(row));
    result.receiptKind = "corrections";
    result.receiptId = request;
    result.receipt = object({{"sessionId", args["sessionId"]}, {"args", rawArgs}});
    return result;
  }
  if (name == "gym.finish") {
    const std::string id = args["sessionId"].asString();
    requireAlive(facts, "session", id);
    const Row& session = *facts.row("session", id);
    const Ms finish = args["finishedAt"].asUInt64();
    // A finish lands no earlier than the last activity, the last alive set or else the start: a clamped future finishedAt
    // reads serverNow, which a set stamped, or a start named, by a clock ahead of the server can outrun.
    const Ms landing = std::max(finish, lastActivity(facts, session));
    if (!landing || landing < value(&session, "startedAt").asUInt64()) throw Refusal("bad-instant");
    const Json::Value stored = value(&session, "finishedAt");
    if (!stored.isNull() && value(&session, "closedBy") != "stale") return result;
    const Ms at = stored.isNull() ? landing : landing > stored.asUInt64() + kStaleMs ? stored.asUInt64() : std::max(stored.asUInt64(), landing);
    append(outcome, fields(session, object({{"finishedAt", Json::UInt64(at)}, {"closedBy", "finish"}})));
    return result;
  }
  if (name == "gym.applyWorkoutProposal" || name == "gym.dismissWorkoutProposal")
    return settleWorkoutProposal(name == "gym.applyWorkoutProposal", args["proposalId"].asString(), facts, now);
  const std::string id = args["proposalId"].asString();
  const bool apply = name == "gym.applyProposal";
  if (apply && facts.books["proposalApplies"].isMember(id)) return result;
  requireAlive(facts, "proposal", id);
  const Row& proposal = *facts.row("proposal", id);
  const std::string state = stateOf(proposal);
  if (apply) {
    result.receiptKind = "proposalApplies";
    result.receiptId = id;
    result.receipt = true;
  }
  if (state == (apply ? "applied" : "dismissed")) return result;
  if (state == "applied" || state == "dismissed") throw Refusal("proposal-settled", object({{"state", state}}));
  if (state == "superseded") throw Refusal("proposal-superseded", object({{"reason", supersededReason(facts, proposal)}}));
  const std::string routineId = value(&proposal, "routineId").asString();
  if (apply && value(facts.row("routine", routineId), "revision") != value(&proposal, "baseRevision")) throw Refusal("proposal-superseded", object({{"reason", "routine-changed"}}));
  Delta settle = fields(proposal, object({{"state", apply ? "applied" : "dismissed"}, {"settledAt", Json::UInt64(now)}}));
  if (!apply) {
    append(outcome, std::move(settle));
    return result;
  }
  const Row& routine = *facts.row("routine", routineId);
  if (value(&proposal, "intent") == "remove") {
    outcome.deltas = {settle, death(routine)};
    return result;
  }
  append(outcome, std::move(settle));
  append(outcome, fields(routine, object({{"name", value(&proposal, "proposedName")}, {"entries", documentOf(value(&proposal, "changes"))}})));
  return result;
}

}
