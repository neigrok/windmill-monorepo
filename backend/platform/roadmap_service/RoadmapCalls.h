#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"
#include "platform/ports/AccountFootprint.h"  // FenceOrder

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace wm::roadmap_service {

// The doors on the roadmap service the backend owes a call to (roadmap-service.md §8.5).
enum class CallKind { putAccount, eraseAccount, revokeCredential, plantSignupFork, releaseFence };

std::string_view kindName(CallKind kind);
std::optional<CallKind> kindFrom(std::string_view name);

// The sweep's lanes, each on a thread of its own: a 2 s call never waits behind a plant's 5 s or an erasure's 30 s.
enum class Lane { prompt, plants, erasures };

// The kinds a lane calls, which together are every kind this backend calls.
std::vector<CallKind> kindsOf(Lane lane);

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

// One call the backend owes the roadmap service, a row of owed_roadmap_calls: retried from 1 s doubling to 5 min until an
// answer ends it. Every change is a new value; the repository writes it only over the version it was read at.
struct OwedRoadmapCall {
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
  CallKind kind = CallKind::putAccount;
  std::string target;
  std::string body;
  int attempts = 0;
  std::optional<std::int64_t> nextAtMs;
  std::string lastOutcome;
  std::int64_t version = 0;

  // The target of the plant of `source` into `account`, `<account>/<source>`: one owed plant an account and source.
  static std::string plantTarget(const UserId& account, const std::string& source);
  // What every plant target into `account` starts with, `<account>/`.
  static std::string plantTargetPrefix(const UserId& account);
  // The body of a link's fence and of its release at `order`, `{"order":N}`; every attempt of the release sends it as owed.
  static std::string fenceBody(FenceOrder order);

  // The order a fence's release carries in its body.
  FenceOrder fenceOrder() const;

  // The whole exchange's deadline: 30 s for an erasure's three acts a tree, 5 s for a plant, 2 s for every other.
  std::int64_t deadlineMs() const;

  // The call claimed at `nowMs` for one attempt: due again only once its lease ends.
  OwedRoadmapCall claimed(std::int64_t nowMs) const;

  Verdict verdictOn(const DoorAnswer& answer) const;

  // The call left owed by `answer` at `nowMs`: one attempt more, the next after a wait doubling from 1 s to 5 min.
  OwedRoadmapCall retried(const DoorAnswer& answer, std::int64_t nowMs) const;

  // The call parked by `answer`, due never again until an operator moves it.
  OwedRoadmapCall stopped(const DoorAnswer& answer) const;

  bool operator==(const OwedRoadmapCall&) const = default;
};

// owed_roadmap_calls: each call owed in the transaction of the change that owes it; the sweep reads, claims and finishes
// them here. A write lands only over the version the call was read at, so two sweeps never finish one call twice.
struct OwedRoadmapCalls {
  virtual ~OwedRoadmapCalls() = default;
  // At most `limit` calls of `lane`'s kinds due at `nowMs`, the earliest due first.
  virtual std::vector<OwedRoadmapCall> due(Lane lane, std::int64_t nowMs, int limit) = 0;
  // The kinds of the calls due at `nowMs` that this backend does not call: owed by a later backend, left for it.
  virtual std::vector<std::string> otherKindsDue(std::int64_t nowMs) = 0;
  // The plant of `source` into `account` claimed at `nowMs` in one write while no attempt has claimed it, else nullopt.
  virtual std::optional<OwedRoadmapCall> claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                             std::int64_t nowMs) = 0;
  // `call` written over the row it was read from, at the next version; nullopt, with nothing written, where the row moved
  // past `call.version` or is gone.
  virtual std::optional<OwedRoadmapCall> update(const OwedRoadmapCall& call) = 0;
  // The row deleted while it is at `call.version`; false, with nothing deleted, where it moved or is gone.
  virtual bool remove(const OwedRoadmapCall& call) = 0;
};

// The roadmap service's doors the backend calls under ROADMAP_INTERNAL_SECRET. A call never throws: whatever kept an
// answer is the answer's fault.
struct RoadmapDoors {
  virtual ~RoadmapDoors() = default;
  virtual DoorAnswer call(const OwedRoadmapCall& owed) = 0;
  // The words the magic-link mail shows of `source`, asked at the link's request and never owed.
  virtual DoorAnswer describe(const std::string& source) = 0;
};

}
