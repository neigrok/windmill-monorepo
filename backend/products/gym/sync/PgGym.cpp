#include "products/gym/sync/PgGym.h"

#include "platform/adapters/postgres/PgSyncStore.h"
#include "platform/domain/sync/Jcs.h"
#include "products/gym/sync/GymRules.h"
#include "products/gym/sync/GymDoorHash.h"

#include <cctype>
#include <stdexcept>

namespace wm::gym::engine {

using namespace sync;

namespace {

std::string snake(const std::string& field) {
  std::string result;
  for (unsigned char c : field) {
    if (std::isupper(c)) result += '_';
    result += static_cast<char>(std::tolower(c));
  }
  return result;
}

// A register kept in its own relation tables rather than a column: a routine's entries, a routine proposal's
// changes, and the aliases of a movement. A workout proposal keeps its changes whole in a jsonb column.
bool complex(const std::string& type, const std::string& field) {
  return field == "entries" || field == "aliases" || (type == "proposal" && field == "changes");
}
// A register kept whole in a jsonb column.
bool jsonColumn(const std::string& type, const FieldDef& field, const std::string& name) {
  if (complex(type, name) || !field.domain) return false;
  const Domain::Type kind = field.domain->type;
  return kind == Domain::Type::json || kind == Domain::Type::array || kind == Domain::Type::object;
}
bool instant(const std::string& type, const std::string& field) {
  return field == "startedAt" || field == "finishedAt" || field == "completedAt" || ((type == "proposal" || type == "workoutProposal") && field == "settledAt") || (type == "note" && field == "updatedAt");
}
std::string column(const std::string& type, const std::string& field) {
  if (type == "proposal" && field == "changeCount") return "changes";
  if (type == "routineCreation" && field == "snapshot") return "routine";
  if (type == "weighin" && field == "kg") return "weight_kg";
  if (type == "message" && field == "text") return "body";
  return snake(field);
}

Json::Value readEntries(SyncTxn& txn, const std::string& id) {
  auto& sql = sqlOf(txn);
  Json::Value entries(Json::arrayValue);
  for (const auto& row : sql.exec("select * from gym_routine_entries where routine_id=$1 order by position", pqxx::params{id})) {
    Json::Value entry(Json::objectValue);
    entry["exerciseId"] = row["exercise_id"].template as<std::string>();
    if (row["rest_seconds_present"].template as<bool>()) entry["restSeconds"] = row["rest_seconds"].is_null() ? Json::Value() : Json::Value(row["rest_seconds"].template as<int>());
    const auto sets = sql.exec("select * from gym_routine_entry_sets where routine_id=$1 and position=$2 order by set_index", pqxx::params{id, row["position"].template as<int>()});
    if (row["sets_present"].template as<bool>()) {
      entry["sets"] = Json::Value(Json::arrayValue);
      for (const auto& set : sets) {
        Json::Value target(Json::objectValue);
        if (set["reps_present"].template as<bool>()) target["reps"] = set["reps"].is_null() ? Json::Value() : Json::Value(set["reps"].template as<int>());
        if (set["weight_kg_present"].template as<bool>()) target["weightKg"] = set["weight_kg"].is_null() ? Json::Value() : Json::Value(set["weight_kg"].template as<double>());
        entry["sets"].append(target);
      }
    }
    entries.append(entry);
  }
  return entries;
}

Json::Value readChanges(SyncTxn& txn, const std::string& id) {
  Json::Value changes(Json::arrayValue);
  for (const auto& row : sqlOf(txn).exec("select * from gym_proposal_changes where proposal_id=$1 order by position", pqxx::params{id})) {
    Json::Value change(Json::objectValue);
    change["kind"] = row["kind"].template as<std::string>();
    change["exerciseId"] = row["exercise_id"].template as<std::string>();
    for (const std::string side : {"before", "after"}) {
      if (!row[(side + "_present").c_str()].template as<bool>()) continue;
      change[side] = Json::Value(Json::objectValue);
      if (row[(side + "_sets_present").c_str()].template as<bool>()) change[side]["sets"] = row[(side + "_sets").c_str()].is_null() ? Json::Value() : parseJson(row[(side + "_sets").c_str()].template as<std::string>());
      if (row[(side + "_rest_present").c_str()].template as<bool>()) change[side]["restSeconds"] = row[(side + "_rest_seconds").c_str()].is_null() ? Json::Value() : Json::Value(row[(side + "_rest_seconds").c_str()].template as<int>());
    }
    changes.append(change);
  }
  return changes;
}

Json::Value readAliases(SyncTxn& txn, const ScopeKey& scope, const std::string& id) {
  Json::Value aliases(Json::arrayValue);
  std::map<int, std::string> positioned;
  for (const auto& row : sqlOf(txn).exec("select name,sync_positions from gym_exercise_aliases where user_id=$1::uuid and exercise_id=$2 order by created_at desc, name collate \"C\"", pqxx::params{scope.account().str(), id})) {
    const std::string name = row[0].template as<std::string>();
    if (row[1].is_null()) { aliases.append(name); continue; }
    for (const auto& position : parseJson(row[1].template as<std::string>())) positioned.emplace(position.asInt(), name);
  }
  for (const auto& [position, name] : positioned) aliases.append(name);
  return aliases;
}

std::optional<int> integer(const Json::Value& value) { return value.isNull() ? std::nullopt : std::optional(value.asInt()); }
std::optional<std::string> loadNumber(const Json::Value& value) { return value.isNull() ? std::nullopt : std::optional(jcs(value)); }
std::optional<std::string> json(const Json::Value& value) { return value.isNull() ? std::nullopt : std::optional(jcs(value)); }

void writeEntries(SyncTxn& txn, const std::string& id, const Json::Value& entries) {
  auto& sql = sqlOf(txn);
  sql.exec("delete from gym_routine_entries where routine_id=$1", pqxx::params{id});
  int position = 0;
  for (const Json::Value& entry : entries) {
    ++position;
    sql.exec("insert into gym_routine_entries(routine_id,position,exercise_id,rest_seconds,rest_seconds_present,sets_present) values($1,$2,$3,$4,$5,$6)",
             pqxx::params{id, position, entry["exerciseId"].asString(), integer(entry["restSeconds"]), entry.isMember("restSeconds"), entry.isMember("sets")});
    int index = 0;
    for (const Json::Value& set : entry["sets"]) {
      sql.exec("insert into gym_routine_entry_sets(routine_id,position,set_index,reps,weight_kg,reps_present,weight_kg_present) values($1,$2,$3,$4,$5,$6,$7)",
               pqxx::params{id, position, ++index, integer(set["reps"]), loadNumber(set["weightKg"]), set.isMember("reps"), set.isMember("weightKg")});
    }
  }
}

void writeChanges(SyncTxn& txn, const ScopeKey& scope, const std::string& id, const Json::Value& changes) {
  auto& sql = sqlOf(txn);
  sql.exec("delete from gym_proposal_changes where proposal_id=$1", pqxx::params{id});
  int position = 0;
  for (const Json::Value& change : changes) {
    const Json::Value& before = change["before"];
    const Json::Value& after = change["after"];
    sql.exec("insert into gym_proposal_changes(proposal_id,position,user_id,kind,exercise_id,before_sets,before_rest_seconds,after_sets,after_rest_seconds,"
             "before_present,after_present,before_sets_present,after_sets_present,before_rest_present,after_rest_present) "
             "values($1,$2,$3::uuid,$4,$5,$6::jsonb,$7,$8::jsonb,$9,$10,$11,$12,$13,$14,$15)",
             pqxx::params{id, ++position, scope.account().str(), change["kind"].asString(), change["exerciseId"].asString(), json(before["sets"]), integer(before["restSeconds"]), json(after["sets"]), integer(after["restSeconds"]),
                          change.isMember("before"), change.isMember("after"), before.isMember("sets"), after.isMember("sets"), before.isMember("restSeconds"), after.isMember("restSeconds")});
  }
}

// An id's aliases register lives on one row: a custom movement's exercise or a seed's exerciseName (GymRules).
bool holdsAliases(const Row& row) { return row.lattice.f.contains("aliases"); }

void writeAliases(SyncTxn& txn, const ScopeKey& scope, const Row& row) {
  auto& sql = sqlOf(txn);
  sql.exec("delete from gym_exercise_aliases where user_id=$1::uuid and exercise_id=$2", pqxx::params{scope.account().str(), row.id.column()});
  std::map<std::string, Json::Value> positions;
  int index = 0;
  for (const Json::Value& alias : value(&row, "aliases")) positions[alias.asString()].append(index++);
  for (const auto& [name, places] : positions) {
    const auto at = static_cast<std::int64_t>(row.ru) - places[0].asInt();
    sql.exec("insert into gym_exercise_aliases(user_id,exercise_id,name,created_at,sync_positions) values($1::uuid,$2,$3,to_timestamp($4::numeric/1000),$5::jsonb)",
             pqxx::params{scope.account().str(), row.id.column(), pgText(name), at, jcs(places)});
  }
}

std::string selectColumns(const TypeDef& type, const std::string& id) {
  std::string select = id == "" ? "'prefs'::text as sync_id" : id + "::text as sync_id";
  select += ", seq, rc, ru";
  if (type.identity == Identity::minted) select += ", born";
  if (type.life) select += ", life_stamp";
  for (const auto& [name, field] : type.fields) {
    const std::string col = column(type.name, name);
    if (field.kind == FieldKind::serial) { select += ", " + col; continue; }
    select += ", " + snake(name) + "_stamp";
    if (complex(type.name, name)) continue;
    select += instant(type.name, name) ? ", (extract(epoch from " + col + ") * 1000)::bigint as " + col : ", " + col;
  }
  return select;
}

template <typename R>
Row readRow(SyncTxn& txn, const ScopeKey& scope, const TypeDef& type, const R& result) {
  Row row{type.name, RecordId(result["sync_id"].template as<std::string>())};
  row.seq = result["seq"].template as<Seq>();
  row.rc = result["rc"].template as<Ms>();
  row.ru = result["ru"].template as<Ms>();
  if (type.identity == Identity::minted) row.lattice.born = stampOf(result["born"].template as<std::string>());
  if (type.life) row.lattice.life = Life(LifeState::alive, stampOf(result["life_stamp"].template as<std::string>()));
  for (const auto& [name, field] : type.fields) {
    const std::string col = column(type.name, name);
    if (field.kind == FieldKind::serial) {
      if (!result[col.c_str()].is_null()) row.v[name] = Json::Int64(result[col.c_str()].template as<std::int64_t>());
      continue;
    }
    if (result[(snake(name) + "_stamp").c_str()].is_null()) continue;
    Json::Value v;
    if (name == "entries") v = readEntries(txn, row.id.column());
    else if (name == "changes" && type.name == "proposal") v = readChanges(txn, row.id.column());
    else if (name == "aliases") v = readAliases(txn, scope, row.id.column());
    else if (!result[col.c_str()].is_null()) {
      if (instant(type.name, name) || name == "recordedAt") v = Json::Int64(result[col.c_str()].template as<std::int64_t>());
      else if (jsonColumn(type.name, field, name)) v = parseJson(result[col.c_str()].template as<std::string>());
      else if (field.domain && field.domain->type == Domain::Type::number) v = field.domain->integer ? Json::Value(Json::Int64(result[col.c_str()].template as<std::int64_t>())) : Json::Value(result[col.c_str()].template as<double>());
      else if (field.domain && field.domain->type == Domain::Type::boolean) v = result[col.c_str()].template as<bool>();
      else v = result[col.c_str()].template as<std::string>();
    }
    row.lattice.f.emplace(name, Reg(v, stampOf(result[(snake(name) + "_stamp").c_str()].template as<std::string>())));
  }
  return row;
}

// An unset register's column: a placeholder its stamp marks absent on the not-null columns older than the engine.
std::string fallback(const std::string& type, const std::string& name) {
  if (type == "thread" || type == "message" || type == "workoutProposal") return "null";
  if (type == "exerciseName" && (name == "name" || name == "equipment" || name == "loadCount")) return "null";
  if (name == "name" || name == "body" || name == "summary" || name == "connection" || name == "agent" || name == "proposedName" || name == "note") return "''";
  if (name == "revision" || name == "baseRevision") return "1";
  if (name == "baseName") return "''";
  if (name == "changeCount") return "0";
  if (name == "completedAt" || name == "startedAt" || name == "updatedAt") return "to_timestamp(0)";
  if (name == "title") return "'_'";
  if (name == "position" || name == "weightKg") return "0";
  if (name == "reps") return "1";
  if (name == "pattern") return "'isolation'";
  if (name == "equipment") return "'bodyweight'";
  if (name == "intent") return "'revise'";
  if (name == "door") return "'ask'";
  if (name == "state") return "'pending'";
  if (type == "prefs") {
    if (name == "units") return "'kg'";
    if (name == "confirmSound") return "false";
    if (name != "restSeconds") return "true";
  }
  return "null";
}

void bindValue(pqxx::params& params, const Json::Value& value) {
  if (value.isNull()) { params.append(); return; }
  if (value.isString()) { params.append(pgText(value.asString())); return; }
  if (value.isBool()) { params.append(value.asBool()); return; }
  if (value.isIntegral()) { params.append(value.asInt64()); return; }
  params.append(value.asDouble());
}

}

PgGymType::PgGymType(const TypeDef& type) : type_(type), owner_(type.name == "exercise" ? "created_by" : "user_id"), id_("id") {
  static const std::map<std::string, std::string> tables{{"routine","gym_routines"},{"routineCreation","gym_routine_creations"},{"exercise","gym_exercises"},{"exerciseName","gym_exercise_names"},{"session","gym_sessions"},{"set","gym_sets"},{"note","gym_notes"},{"weighin","gym_bodyweight"},{"prefs","gym_preferences"},{"proposal","gym_proposals"},{"workoutProposal","gym_workout_proposals"},{"thread","gym_threads"},{"message","gym_messages"}};
  table_ = tables.at(type.name);
  if (type.name == "routineCreation") id_ = "routine_id";
  if (type.name == "exerciseName") id_ = "exercise_id";
  if (type.name == "weighin") id_ = "date_local";
  if (type.name == "prefs") id_ = "";
  idOrder_ = idOrder(id_.empty() ? "'prefs'::text" : id_ + "::text", false);
  // §7.6 visible(r) where the rows sit. Every gym type with life drops its dead rows (deadRows spent), so each
  // stored row is alive; a lifeless keyed row is visible while it holds a register.
  if (!type.visibleWhen.empty()) throw std::logic_error("gym stores no visibleWhen type, and " + type.name + " declares one");
  if (type.life || type.identity == Identity::singleton) return;
  std::string anyRegister;
  for (const auto& [name, field] : type.fields) {
    if (field.kind != FieldKind::serial) anyRegister += (anyRegister.empty() ? "" : " or ") + snake(name) + "_stamp is not null";
  }
  visibleWhere_ = anyRegister.empty() ? " and false" : " and (" + anyRegister + ")";
}

std::string PgGymType::keysetWhere(pqxx::params& params, const ScopeKey& scope, const FeedQuery& query) const {
  params.append(scope.account().str());
  params.append(static_cast<std::int64_t>(query.afterSeq));
  params.append(query.afterKey);
  std::string where = " where " + owner_ + "=$1::uuid and seq is not null and (seq>$2 or (seq=$2 and " + idOrder_ + ">$3))";
  if (query.throughSeq) { params.append(static_cast<std::int64_t>(*query.throughSeq)); where += " and seq<=$4"; }
  if (query.visibleOnly) where += visibleWhere_;
  return where;
}

std::map<std::string, Row> PgGymType::rows(SyncTxn& txn, const ScopeKey& scope, const std::vector<RecordId>& ids, RowLock lock) {
  std::map<std::string, Row> rows;
  if (ids.empty()) return rows;
  pqxx::params params{scope.account().str()};
  std::string where = owner_ + "=$1::uuid and seq is not null";
  if (!id_.empty()) where += " and " + id_ + "::text in (" + idPlaceholders(params, ids, 2) + ")";
  const auto result = sqlOf(txn).exec("select " + selectColumns(type_, id_) + " from " + table_ + " where " + where + " order by " + (id_.empty() ? "user_id::text" : id_ + "::text") + " collate \"C\"" + lockClause(lock), params);
  for (const auto& row : result) {
    Row stored = readRow(txn, scope, type_, row);
    rows.emplace(stored.id.key(), std::move(stored));
  }
  return rows;
}

std::set<std::string> PgGymType::elsewhere(SyncTxn& txn, const ScopeKey& scope, const std::vector<RecordId>& ids) {
  std::set<std::string> found;
  if (ids.empty() || type_.idSpace != IdSpace::global) return found;
  pqxx::params params{scope.account().str()};
  const std::string list = idPlaceholders(params, ids, 2);
  for (const auto& row : sqlOf(txn).exec("select " + id_ + " from " + table_ + " where " + owner_ + " is distinct from $1::uuid and " + id_ + " in (" + list + ")", params)) found.insert(RecordId(row[0].template as<std::string>()).key());
  return found;
}

void PgGymType::apply(SyncTxn& txn, const ScopeKey& scope, const std::vector<RowWrite>& writes) {
  auto& sql = sqlOf(txn);
  std::vector<const RowWrite*> ordered;
  for (const RowWrite& write : writes) if (write.before) ordered.push_back(&write);
  for (const RowWrite& write : writes) if (!write.before) ordered.push_back(&write);
  for (const RowWrite* pointer : ordered) {
    const RowWrite& write = *pointer;
    if (type_.name == "set" && write.before) {
      sql.exec("insert into gym_set_revisions(set_id,session_id,user_id,exercise_id,set_number,weight_kg,reps,note,completed_at,deleted,replaced_at) "
               "select id,session_id,user_id,exercise_id,set_number,weight_kg,reps,note,completed_at,$3,to_timestamp($4::numeric/1000) from gym_sets where user_id=$1::uuid and id=$2",
               pqxx::params{scope.account().str(), write.id.column(), !write.after, static_cast<std::int64_t>(write.appliedAt.value_or(write.after ? write.after->ru : write.before->ru))});
    }
    if (!write.after) {
      std::string where = owner_ + "=$1::uuid";
      pqxx::params params{scope.account().str()};
      if (!id_.empty()) { where += " and " + id_ + "::text=$2"; params.append(write.id.column()); }
      if (write.before && holdsAliases(*write.before)) sql.exec("delete from gym_exercise_aliases where user_id=$1::uuid and exercise_id=$2", pqxx::params{scope.account().str(), write.id.column()});
      sql.exec("delete from " + table_ + " where " + where, params);
      continue;
    }
    const Row& row = *write.after;
    pqxx::params params;
    std::string columns, placeholders, updates;
    int index = 0;
    auto add = [&](const std::string& col, const std::string& expr, bool key = false) {
      columns += (columns.empty() ? "" : ",") + col;
      placeholders += (placeholders.empty() ? "" : ",") + expr;
      if (!key) updates += (updates.empty() ? "" : ",") + col + "=excluded." + col;
    };
    auto parameter = [&](const std::string& col, const auto& v, const std::string& suffix = "", bool key = false) {
      params.append(v); add(col, "$" + std::to_string(++index) + suffix, key);
    };
    parameter(owner_, scope.account().str(), "::uuid", true);
    if (!id_.empty()) parameter(id_, pgText(row.id.column()), type_.name == "weighin" ? "::date" : "", true);
    parameter("seq", static_cast<std::int64_t>(row.seq));
    parameter("rc", static_cast<std::int64_t>(row.rc));
    parameter("ru", static_cast<std::int64_t>(row.ru));
    if (type_.identity == Identity::minted) parameter("born", toString(*row.lattice.born));
    if (type_.life) parameter("life_stamp", toString(row.lattice.life->stamp));
    for (const auto& [name, field] : type_.fields) {
      const std::string col = column(type_.name, name);
      if (field.kind == FieldKind::serial) {
        const auto serial = row.v.find(name);
        parameter(col, serial == row.v.end() ? std::int64_t{1} : serial->second.asInt64());
        continue;
      }
      const auto reg = row.lattice.f.find(name);
      parameter(snake(name) + "_stamp", reg == row.lattice.f.end() ? std::optional<std::string>() : std::optional(toString(reg->second.stamp)));
      if (complex(type_.name, name)) continue;
      if (reg == row.lattice.f.end()) { add(col, fallback(type_.name, name)); continue; }
      if (type_.name == "set" && name == "weightKg") params.append(loadNumber(reg->second.value));
      else if (jsonColumn(type_.name, field, name)) params.append(json(reg->second.value));
      else bindValue(params, reg->second.value);
      const std::string p = "$" + std::to_string(++index);
      add(col, instant(type_.name, name) ? "to_timestamp(" + p + "::numeric/1000)" : p + (jsonColumn(type_.name, field, name) ? "::jsonb" : ""));
    }
    if (type_.name == "routine" || type_.name == "exercise" || type_.name == "proposal" || type_.name == "note") add("created_at", "to_timestamp(" + std::to_string(row.rc) + "::numeric/1000)");
    if (type_.name == "exerciseName" || type_.name == "weighin" || type_.name == "prefs") add("updated_at", "to_timestamp(" + std::to_string(row.ru) + "::numeric/1000)");
    if (type_.name == "note") add("position", "0");
    std::string target = "(" + id_ + ")";
    if (type_.name == "exerciseName" || type_.name == "weighin") target = "(user_id," + id_ + ")";
    if (type_.name == "prefs") target = "(user_id)";
    sql.exec("insert into " + table_ + "(" + columns + ") values(" + placeholders + ") on conflict " + target + " do update set " + updates, params);
    if (type_.name == "set" && !write.before) {
      Json::Value request(Json::objectValue);
      request["id"] = row.id.json();
      for (const char* field : {"exerciseId", "weightKg", "reps", "note", "completedAt"})
        if (!value(&row, field).isNull()) request[field] = value(&row, field);
      const std::string session = value(&row, "sessionId").asString();
      sql.exec("insert into gym_write_receipts(kind,id,user_id,session_id,request_hash) values('set',$1,$2::uuid,$3,$4) on conflict do nothing",
               pqxx::params{row.id.column(), scope.account().str(), session, gymSetRequestHash(request, session)});
    }
    if (type_.name == "routine") writeEntries(txn, row.id.column(), value(&row, "entries"));
    if (type_.name == "proposal") writeChanges(txn, scope, row.id.column(), value(&row, "changes"));
    if (holdsAliases(row)) writeAliases(txn, scope, row);
  }
  if (type_.name == "note") sql.exec("update gym_notes n set position=ranked.position from (select id,(row_number() over(order by ord collate \"C\" nulls first,id collate \"C\")-1)::int as position from gym_notes where user_id=$1::uuid) ranked where n.id=ranked.id", pqxx::params{scope.account().str()});
}

std::vector<Row> PgGymType::feed(SyncTxn& txn, const ScopeKey& scope, const FeedQuery& query) {
  pqxx::params params;
  std::string sql = "select " + selectColumns(type_, id_) + " from " + table_ + keysetWhere(params, scope, query) + " order by seq," + idOrder_;
  if (query.limit > 0) sql += " limit " + std::to_string(query.limit);
  std::vector<Row> rows;
  for (const auto& resultRow : sqlOf(txn).exec(sql, params)) rows.push_back(readRow(txn, scope, type_, resultRow));
  return rows;
}

std::uint64_t PgGymType::count(SyncTxn& txn, const ScopeKey& scope, const FeedQuery& query) {
  pqxx::params params;
  const std::string where = keysetWhere(params, scope, query);
  return countOf(txn, table_ + where, params, query.limit);
}

Tally PgGymType::tally(SyncTxn& txn, const ScopeKey& scope) {
  pqxx::params params;
  const std::string where = keysetWhere(params, scope, FeedQuery{.visibleOnly = true});
  return tallyOf(txn, table_ + where, params);
}

std::optional<std::int64_t> PgGymType::maxSerial(SyncTxn& txn, const ScopeKey& scope, const std::string& field, const std::map<std::string, Json::Value>& match) {
  if (type_.name != "set" || field != "setNumber") return std::nullopt;
  const auto result = sqlOf(txn).exec("select max(set_number) from gym_sets where user_id=$1::uuid and session_id=$2 and exercise_id=$3 and seq is not null", pqxx::params{scope.account().str(), match.at("sessionId").asString(), match.at("exerciseId").asString()});
  return result[0][0].is_null() ? std::nullopt : std::optional(result[0][0].as<std::int64_t>());
}

void PgGymType::purge(SyncTxn& txn, const ScopeKey& scope) {
  if (type_.name == "exercise" || type_.name == "exerciseName") sqlOf(txn).exec("delete from gym_exercise_aliases where user_id=$1::uuid", pqxx::params{scope.account().str()});
  sqlOf(txn).exec("delete from " + table_ + " where " + owner_ + "=$1::uuid", pqxx::params{scope.account().str()});
}

Json::Value PgGymState::load(SyncTxn& txn, const ScopeKey& scope) {
  Json::Value books(Json::objectValue);
  auto& sql = sqlOf(txn);
  const pqxx::params owner{scope.account().str()};
  for (const auto& row : sql.exec("select id,name,equipment,load_count from gym_exercises where created_by is null")) {
    Json::Value& seed = books["seeds"][row[0].template as<std::string>()];
    seed["name"] = row[1].template as<std::string>();
    seed["equipment"] = row[2].template as<std::string>();
    if (!row[3].is_null()) seed["loadCount"] = row[3].template as<int>();
  }
  for (const auto& row : sql.exec("select id,session_id,sync_kind,sync_args,request_hash from gym_write_receipts where user_id=$1::uuid and kind='session'", owner)) {
    const std::string id = row[0].template as<std::string>();
    if (row[2].is_null() || row[2].template as<std::string>() == "starts") books["starts"][id] = row[1].template as<std::string>();
    else {
      books["importHashes"][id] = row[3].is_null() ? row[4].template as<std::string>() : sha256(jcs(parseJson(row[3].template as<std::string>()))).hex();
      if (!row[3].is_null()) books["imports"][id] = parseJson(row[3].template as<std::string>());
    }
  }
  for (const auto& row : sql.exec("select id,session_id,sync_args,request_hash from gym_correction_receipts where user_id=$1::uuid", owner)) {
    const std::string id = row[0].template as<std::string>();
    books["correctionHashes"][id] = row[2].is_null() ? row[3].template as<std::string>() : sha256(jcs(parseJson(row[2].template as<std::string>()))).hex();
    books["corrections"][id]["sessionId"] = row[1].template as<std::string>();
    if (!row[2].is_null()) books["corrections"][id]["args"] = parseJson(row[2].template as<std::string>());
  }
  for (const auto& row : sql.exec("select id from gym_proposal_applies where user_id=$1::uuid", owner)) books["proposalApplies"][row[0].template as<std::string>()] = true;
  for (const auto& row : sql.exec("select id from gym_workout_proposal_applies where user_id=$1::uuid", owner)) books["workoutProposalApplies"][row[0].template as<std::string>()] = true;
  return books;
}

void PgGymState::receipt(SyncTxn& txn, const ScopeKey& scope, const std::string& kind, const std::string& id, const Json::Value& receipt) {
  auto& sql = sqlOf(txn);
  if (kind == "proposalApplies" || kind == "workoutProposalApplies") {
    const std::string table = kind == "proposalApplies" ? "gym_proposal_applies" : "gym_workout_proposal_applies";
    sql.exec("insert into " + table + "(id,user_id) values($1,$2::uuid) on conflict do nothing", pqxx::params{id, scope.account().str()});
    return;
  }
  const Json::Value args = kind == "corrections" ? receipt["args"] : receipt;
  const std::string hash = kind == "imports" ? gymImportRequestHash(args) : kind == "corrections" ? gymCorrectionRequestHash(args) : sha256(jcs(args)).hex();
  if (kind == "corrections") {
    sql.exec("insert into gym_correction_receipts(id,user_id,session_id,request_hash,sync_args) values($1,$2::uuid,$3,$4,$5::jsonb) on conflict do nothing", pqxx::params{id, scope.account().str(), receipt["sessionId"].asString(), hash, jcs(args)});
    return;
  }
  const std::string session = kind == "starts" ? receipt.asString() : id;
  sql.exec("insert into gym_write_receipts(kind,id,user_id,session_id,request_hash,sync_kind,sync_args) values('session',$1,$2::uuid,$3,$4,$5,$6::jsonb) on conflict do nothing", pqxx::params{id, scope.account().str(), session, hash, kind, kind == "starts" ? std::optional<std::string>() : std::optional(jcs(args))});
}

PgGym::PgGym(const Registry& registry) : product_(state_) {
  for (const TypeDef& type : registry.types())
    if (type.scope == RegistryScope{ScopeKind::product, "gym"}) stores_.push_back(std::make_unique<PgGymType>(type));
}

void PgGym::bindTo(SyncCatalog& catalog) {
  std::map<std::string, TypeStore*> stores;
  for (const auto& store : stores_) stores.emplace(store->def().name, store.get());
  product_.bindTo(catalog, stores);
}

}
