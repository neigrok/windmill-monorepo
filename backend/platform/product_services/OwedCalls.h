#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"
#include "platform/domain/ProductService.h"
#include "platform/ports/AccountFootprint.h"  // FenceOrder

#include <array>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace wm::product_services {

// The doors on a product service the backend owes a call to (roadmap-service.md §8.5, journal-service.md §8.4).
enum class CallKind { putAccount, eraseAccount, revokeCredential, plantSignupFork, releaseFence, putEchoes };

std::string_view kindName(CallKind kind);
std::optional<CallKind> kindFrom(std::string_view name);

// A sweep's lanes, each on a thread of its own: a 2 s call never waits behind a plant's 5 s or an erasure's 30 s.
enum class Lane { prompt, plants, erasures };

inline constexpr std::array kLanes{Lane::prompt, Lane::plants, Lane::erasures};

// The kinds `lane` calls on `service`, none where the service takes none of the lane's: every service takes an account's
// name, erasure and fence release and a credential's revocation, roadmap alone the sign-up plant and journal alone the
// answer about Echoes. Over the lanes they are every kind this backend calls on the service.
std::vector<CallKind> calledKinds(ProductService service, Lane lane);

// What a door answered: its status and body once a whole answer came within the deadline, or else the fault that ended
// the call, a bounded word (`timeout`, `unreachable`, `cut`, `network`). Its word never carries the body.
struct DoorAnswer {
  std::optional<int> status;
  std::string fault;
  std::string body;

  static DoorAnswer answered(int status, std::string body = "") { return DoorAnswer{status, "", std::move(body)}; }
  static DoorAnswer unanswered(std::string fault) { return DoorAnswer{std::nullopt, std::move(fault), ""}; }

  // The status as text, or the fault.
  std::string word() const;
  // The service's code for its answer, a word of lowercase letters and hyphens, or empty where the body names none.
  std::string code() const;
};

// What an answer makes of the call that asked it, by §8.5's status classes: `done` ends it, `transient` and `fault` leave
// it owed (a fault reported), and `stopped` parks it, reported, for an operator: a retry answers the same.
enum class Verdict { done, transient, fault, stopped };

// One call the backend owes a product service, a row of owed_service_calls: retried from 1 s doubling to 5 min until an
// answer ends it. An ending, an account's erasure or a credential's revocation, is owed to several services as one call
// each, all of one kind and target, and a call its service acknowledged stands until the last of them is. Every change is
// a new value; the repository writes it only over the version it was read at.
struct OwedCall {
  static constexpr std::int64_t kFirstWaitMs = 1'000;
  static constexpr std::int64_t kLongestWaitMs = 300'000;
  // A claim holds the call past its deadline by this much, so a sweep that died mid-call leaves it due again once the
  // lease ends. The lease bounds the call, not the follow-up after it: one that outlasts the slack lets another sweep call
  // the door again, which every door takes as the same call.
  static constexpr std::int64_t kLeaseSlackMs = 10'000;
  // A plant's whole exchange, which a sign-in waits on at most.
  static constexpr std::int64_t kPlantDeadlineMs = 5'000;
  // How long after a link owes its fence's release the release comes due: past the commit of every healthy link.
  static constexpr std::int64_t kFenceHoldMs = 30'000;

  std::int64_t id = 0;
  ProductService service = ProductService::roadmap;
  CallKind kind = CallKind::putAccount;
  std::string target;
  std::string body;
  int attempts = 0;
  std::optional<std::int64_t> nextAtMs;
  std::string lastOutcome;
  std::int64_t version = 0;
  // Whether its service acknowledged this call of an ending that still waits for another service's.
  bool acknowledged = false;

  // The target of the plant of `source` into `account`, `<account>/<source>`: one owed plant an account and source.
  static std::string plantTarget(const UserId& account, const std::string& source);
  // What every plant target into `account` starts with, `<account>/`.
  static std::string plantTargetPrefix(const UserId& account);
  // The body of a link's fence and of its release at `order`, `{"order":N}`; every attempt of the release sends it as owed.
  static std::string fenceBody(FenceOrder order);

  // The body of the answer about Echoes, `{"answeredAt":T,"on":B}`.
  static std::string echoesBody(bool on, UnixMs answeredAtMs);

  // The order a fence's release carries in its body.
  FenceOrder fenceOrder() const;

  // The whole exchange's deadline: 30 s for an erasure's three acts a tree, 5 s for a plant, 2 s for every other.
  std::int64_t deadlineMs() const;

  // The call claimed at `nowMs` for one attempt: due again only once its lease ends.
  OwedCall claimed(std::int64_t nowMs) const;

  Verdict verdictOn(const DoorAnswer& answer) const;

  // Whether this call's acknowledgement is the last its ending waits for: `ending` is every service's call of the ending,
  // this one among them, and each other one is acknowledged.
  bool completes(const std::vector<OwedCall>& ending) const;

  // The call left owed by `answer` at `nowMs`: one attempt more, the next after a wait doubling from 1 s to 5 min.
  OwedCall retried(const DoorAnswer& answer, std::int64_t nowMs) const;

  // The call parked by `answer`, due never again until an operator moves it.
  OwedCall stopped(const DoorAnswer& answer) const;

  bool operator==(const OwedCall&) const = default;
};

// What an acknowledged call of an ending left. Last: every other service acknowledged its own before, so the platform may
// finish the ending, the call standing until it has. Awaited: the acknowledgement is recorded and another service's call
// stands. Moved: the row moved past the version it was called at, or is gone, and nothing was written.
enum class Acknowledgement { last, awaited, moved };

// owed_service_calls: each call owed in the transaction of the change that owes it; the sweeps read, claim and finish
// them here. A write lands only over the version the call was read at, so two sweeps never finish one call twice.
struct OwedCalls {
  virtual ~OwedCalls() = default;
  // At most `limit` calls of `service` of `lane`'s kinds due at `nowMs`, the earliest due first. An answer about Echoes
  // is not due while its account's name is owed to the same service, so it never reaches a service before the account.
  virtual std::vector<OwedCall> due(ProductService service, Lane lane, std::int64_t nowMs, int limit) = 0;
  // The kinds of `service`'s calls due at `nowMs` that this backend does not call: owed by a later backend, left for it.
  virtual std::vector<std::string> otherKindsDue(ProductService service, std::int64_t nowMs) = 0;
  // The plant of `source` into `account` claimed at `nowMs` in one write while no attempt has claimed it, else nullopt.
  virtual std::optional<OwedCall> claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                             std::int64_t nowMs) = 0;
  // `call` written over the row it was read from, at the next version; nullopt, with nothing written, where the row moved
  // past `call.version` or is gone.
  virtual std::optional<OwedCall> update(const OwedCall& call) = 0;
  // The row deleted while it is at `call.version`; false, with nothing deleted, where it moved or is gone.
  virtual bool remove(const OwedCall& call) = 0;
  // `call`, an ending's, acknowledged by its service. A service configured since the ending was owed is owed it now, so
  // an ending never finishes before every configured service has acknowledged it, nor while any other's call stands.
  virtual Acknowledgement acknowledge(const OwedCall& call) = 0;
  // `call` and every acknowledged call of its ending deleted while `call` is at its version; false, with nothing deleted,
  // where it moved or is gone. One a backend with more services owed since the last acknowledgement stands, for that
  // backend to finish.
  virtual bool removeEnding(const OwedCall& call) = 0;
};

// One product service's doors the backend calls under that service's secret. A call never throws: whatever kept an answer
// is the answer's fault.
struct ServiceDoors {
  virtual ~ServiceDoors() = default;
  virtual DoorAnswer call(const OwedCall& owed) = 0;
};

// Roadmap's door for a fork at sign-up, asked at the link's request and never owed.
struct SignupForkDoor {
  virtual ~SignupForkDoor() = default;
  // The words the magic-link mail shows of `source`.
  virtual DoorAnswer describe(const std::string& source) = 0;
};

}
