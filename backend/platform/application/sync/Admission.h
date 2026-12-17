#pragma once

#include "platform/application/sync/SyncCatalog.h"
#include "platform/domain/Ids.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Wire.h"
#include "platform/ports/ChangeFeed.h"
#include "platform/ports/Clock.h"
#include "platform/ports/FailureReporter.h"
#include "platform/ports/ScopeReads.h"
#include "platform/ports/SyncStore.h"

#include <json/json.h>

#include <atomic>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <stdexcept>
#include <string>
#include <utility>
#include <variant>
#include <vector>

namespace wm::sync {

// §10.2: the server's one clock, actor `srv`. An admission mints on its own copy and folds the copy back
// when it commits, so a refused intent moves nothing. Admissions of one scope run one at a time under the
// scope's mutex, so each starts from its predecessor's stamps; admissions of different scopes may mint
// equal stamps, which never meet in one register.
class ServerClock {
public:
  explicit ServerClock(HlcClock::State state = {}) : state_(state) {}

  HlcClock copy() const;
  void fold(const HlcClock::State& state);
  HlcClock::State state() const;

private:
  mutable std::mutex mutex_;
  HlcClock::State state_;
};

// §10.2 physNow() on the server, the serverNow every push, pull and call reads: the wall clock, never below the
// greatest value it has returned in this process, so serverNow never steps back while the process runs.
class PhysicalClock final : public Clock {
public:
  explicit PhysicalClock(Clock& wall) : wall_(wall) {}
  std::uint64_t nowMs() override;

private:
  Clock& wall_;
  std::atomic<std::uint64_t> highest_{0};
};

// The in-process mutex of a scope (§6.1 step 3.4) not taken within LOCK_TIMEOUT_MS: transient (§6.6).
struct ScopeLockTimeout : std::runtime_error {
  using std::runtime_error::runtime_error;
};

// Scopes a build or an inverse's evidence read beside their heads that moved under each of its reads: transient (§6.6).
struct ScopeMoved : std::runtime_error {
  using std::runtime_error::runtime_error;
};

struct ServerBuildAborted {
  std::exception_ptr error;
  std::string outcome = "invalid";
};

// §6.3: the k-th admit of a server-origin call that carries a requestId, and the call's digest. `looksUp` marks
// the call's first admit to run, which looks the call up in its own transaction.
struct CallPart {
  std::string requestId;
  int k = 1;
  Digest256 digest;
  bool looksUp = true;
};

// D-23.
struct ReplicaOrigin {
  UserId account;
  std::string replica;
  std::uint64_t n = 0;
  Digest256 digest;
};
struct ServerOrigin {
  UserId account;
  std::optional<CallPart> call;
};
using Origin = std::variant<ReplicaOrigin, ServerOrigin>;

// Committed: an ok, or a refusal step R stored for the replica or the call.
struct Admitted {
  Json::Value result;
};
// §6.1 step 3.3: under the replica row's lock, n was not the replica's next, and nothing was admitted. The push
// answers the turn as §6.2 step 4 does: another push answered n, the row is bound to another account, or n is
// past the next.
struct OutOfTurn {
  Turn turn = Turn::answered;
};
// §6.6: transient, or a fault below K_POISON; nothing was admitted. A transient failure waits `kTransientMs`.
struct Retry {
  static constexpr std::uint32_t kTransientMs = 1000;
  std::uint32_t afterMs = 0;
};
// §6.3's lookup answered the whole call without admitting: request-conflict, request-running, or the
// call's stored final result.
struct CallAnswered {
  Json::Value result;
};
// §6.3 step 2: the call's part k was stored before; its result stands, and this admit wrote nothing.
struct Replayed {
  Json::Value result;
};
using AdmitOutcome = std::variant<Admitted, OutOfTurn, Retry, CallAnswered, Replayed>;

// A reading builder's run: the scopes it reads beside the locks as of one moment, and no transaction to leave a trace in.
class ReadingBuild {
public:
  explicit ReadingBuild(ScopeReads& reads) : reads_(reads) {}

  ScopeReads& reads() { return reads_; }
  // Run in the admit's transaction just before it commits, when this run is the one admitted; a later call replaces it.
  void beforeCommit(std::function<void(SyncTxn&)> step) { beforeCommit_ = std::move(step); }
  const std::function<void(SyncTxn&)>& stepBeforeCommit() const { return beforeCommit_; }

private:
  ScopeReads& reads_;
  std::function<void(SyncTxn&)> beforeCommit_;
};

// A locked builder's run: the admit's transaction, to read what the intent's locks hold and reserve spent ids on.
class LockedBuild {
public:
  explicit LockedBuild(SyncTxn& txn) : txn_(txn) {}

  SyncTxn& txn() { return txn_; }
  // Run in the admit's transaction just before it commits; a later call replaces it.
  void beforeCommit(std::function<void(SyncTxn&)> step) { beforeCommit_ = std::move(step); }
  const std::function<void(SyncTxn&)>& stepBeforeCommit() const { return beforeCommit_; }

private:
  SyncTxn& txn_;
  std::function<void(SyncTxn&)> beforeCommit_;
};

// §6.1: admits one intent atomically, whatever its origin, and publishes what it committed (§6.8).
class Admission {
public:
  // Run again, each run handed a build of its own, until no head it read beside the locks moved under it.
  using ReadingBuilder = std::function<std::optional<Json::Value>(ReadingBuild&)>;
  // Run once: what the intent's locks hold does not move before commit.
  using LockedBuilder = std::function<std::optional<Json::Value>(LockedBuild&)>;
  Admission(const SyncCatalog& catalog, SyncStore& store, ChangeFeed& feed, ServerClock& clock, FailureReporter& failures,
            Limits limits = {});

  // One wire intent at `serverNow`, which a push reads once for all its intents (§6.1 step 2). Runs only
  // on a blocking thread (§6).
  AdmitOutcome admit(const Origin& origin, const Json::Value& intent, Ms serverNow);
  // §6.3: builds after scope access and replay checks; the result keeps the scope and adds no tree
  // argument outside scopeIntent's ordered lock pass.
  AdmitOutcome admitBuilt(const ServerOrigin&, const Json::Value& scopeIntent, Ms serverNow, const ReadingBuilder&);
  AdmitOutcome admitBuilt(const ServerOrigin&, const Json::Value& scopeIntent, Ms serverNow, const LockedBuilder&);

  const Limits& limits() const { return limits_; }

private:
  class Attempt;

  // §6.1 step 3.4: the catalog's scope mutex, asked for only by who may write the scope and held across commit and
  // publish by every admission door.
  std::unique_lock<std::timed_mutex> takeStripe(const Writable& writes);
  std::unique_lock<std::timed_mutex> takeOwner(const UserId& owner);

  const SyncCatalog& catalog_;
  SyncStore& store_;
  ChangeFeed& feed_;
  ServerClock& clock_;
  FailureReporter& failures_;
  Limits limits_;
};

}
