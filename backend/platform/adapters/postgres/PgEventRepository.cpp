#include "platform/adapters/postgres/PgEventRepository.h"

#include "platform/adapters/clock/SystemClock.h"
#include "platform/adapters/postgres/PgPool.h"
#include "platform/application/StatementLimits.h"

#include <pqxx/pqxx>

#include <algorithm>

namespace wm {

PgEventRepository::PgEventRepository(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

void PgEventRepository::append(const std::string& sessionKey, const std::optional<UserId>& user,
                               const std::vector<FunnelEvent>& events) {
  if (events.empty()) return;

  // One multi-row INSERT in one txn: the whole batch lands together or not at all.
  std::string sql = "INSERT INTO events (client_ms, session_key, user_id, name, props) VALUES ";
  pqxx::params params;
  int next = 1;
  for (const FunnelEvent& event : events) {
    if (next > 1) sql += ", ";
    sql += "($" + std::to_string(next) + ", $" + std::to_string(next + 1) + ", $" +
           std::to_string(next + 2) + "::uuid, $" + std::to_string(next + 3) + ", $" +
           std::to_string(next + 4) + "::jsonb)";
    next += 5;
    params.append(event.clientMs);
    params.append(sessionKey);
    if (user) params.append(user->str());
    else params.append();
    params.append(event.name);
    params.append(event.props);
  }

  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec(sql, params);
  txn.commit();
}

int PgEventRepository::countInLastDay(const std::string& sessionKey) {
  // An index range scan over one session (events_session_ts), never a scan of the stream: this
  // runs on the anonymous intake path, once per batch.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  return txn.exec_params("SELECT count(*)::int FROM events WHERE session_key = $1 "
                         "AND ts > now() - interval '1 day'",
                         sessionKey)[0][0].as<int>();
}

std::optional<ServerEvent> PgEventRepository::recordOnce(pqxx::work& txn, const ServerEvent& event) {
  // The key first: one already recorded inserts no key, and so no row. KEY SHARE holds the attributed account until the
  // commit, so an erasure waits for the row and then deletes it with the rest of the account's events.
  const std::optional<std::string> user = event.user ? std::optional<std::string>{event.user->str()} : std::nullopt;
  const pqxx::result stored = txn.exec(
      "WITH recorded AS (INSERT INTO server_event_keys (key) VALUES ($1) ON CONFLICT (key) DO NOTHING RETURNING key), "
      "held AS (SELECT id FROM users WHERE id = $4::uuid FOR KEY SHARE) "
      "INSERT INTO events (client_ms, session_key, user_id, name, props, server_key) "
      "SELECT $2, CASE WHEN held.id IS NULL THEN $3 END, held.id, $5, $6::jsonb, recorded.key "
      "FROM recorded LEFT JOIN held ON true "
      "RETURNING coalesce(session_key, ''), user_id::text",
      pqxx::params{event.event.id, event.event.clientMs, event.sessionKey, user, event.event.name, event.event.props});
  if (stored.empty()) return std::nullopt;
  ServerEvent recorded = event;
  recorded.sessionKey = stored[0][0].as<std::string>();
  recorded.user = stored[0][1].is_null() ? std::nullopt : std::optional<UserId>{UserId{stored[0][1].as<std::string>()}};
  return recorded;
}

std::vector<PendingServerEvent> PgEventRepository::unforwardedServerEvents(std::chrono::seconds minAge, int limit) {
  if (limit <= 0) return {};
  const double minAgeSecs = static_cast<double>(std::max<std::int64_t>(0, minAge.count()));
  PgLease conn{*pool_};
  pqxx::read_transaction txn{*conn};
  const pqxx::result rows = txn.exec(
      "SELECT coalesce(session_key, ''), user_id::text, name, coalesce(client_ms, 0), "
      "coalesce(props::text, '{}'), server_key, forward_attempts "
      "FROM events "
      "WHERE server_key IS NOT NULL AND forwarded_at IS NULL "
      "AND ts <= now() - make_interval(secs => $1::double precision) "
      "AND (next_forward_at IS NULL OR next_forward_at <= now()) "
      "ORDER BY coalesce(next_forward_at, ts), ts, id "
      "LIMIT $2",
      pqxx::params{minAgeSecs, limit});
  std::vector<PendingServerEvent> out;
  out.reserve(rows.size());
  for (pqxx::result::size_type i = 0; i < rows.size(); ++i) {
    PendingServerEvent item;
    item.event.sessionKey = rows[i][0].as<std::string>();
    item.event.user =
        rows[i][1].is_null() ? std::nullopt : std::optional<UserId>{UserId{rows[i][1].as<std::string>()}};
    item.event.event.name = rows[i][2].as<std::string>();
    item.event.event.clientMs = rows[i][3].as<std::int64_t>();
    item.event.event.props = rows[i][4].as<std::string>();
    item.event.event.id = rows[i][5].as<std::string>();
    item.attempts = rows[i][6].as<int>();
    out.push_back(std::move(item));
  }
  return out;
}

bool PgEventRepository::markForwarded(const std::string& serverKey) {
  if (serverKey.empty()) return false;
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result updated = txn.exec(
      "UPDATE events SET forwarded_at = now() WHERE server_key = $1 AND forwarded_at IS NULL",
      pqxx::params{serverKey});
  txn.commit();
  return updated.affected_rows() > 0;
}

bool PgEventRepository::tryMarkForwarded(const std::string& serverKey, std::chrono::milliseconds budget) {
  if (serverKey.empty()) return false;
  const auto clamped = std::max<std::int64_t>(1, budget.count());
  const auto lockWait = std::chrono::milliseconds(std::min<std::int64_t>(clamped, 250));
  SystemClock clock;
  StatementLimits limits{lockWait, clock, clock.nowMs() + static_cast<std::uint64_t>(clamped)};
  return markForwarded(serverKey);
}

void PgEventRepository::backoffForward(const std::string& serverKey, std::chrono::seconds delay) {
  if (serverKey.empty()) return;
  const double delaySecs = static_cast<double>(std::max<std::int64_t>(0, delay.count()));
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec("UPDATE events "
           "SET forward_attempts = forward_attempts + 1, "
           "    next_forward_at = now() + make_interval(secs => $2::double precision) "
           "WHERE server_key = $1 AND forwarded_at IS NULL",
           pqxx::params{serverKey, delaySecs});
  txn.commit();
}

}
