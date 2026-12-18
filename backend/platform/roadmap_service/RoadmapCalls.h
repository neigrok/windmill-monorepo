#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace wm::roadmap_service {

// The doors on the roadmap service the backend owes a call to (roadmap-service.md §8.5).
enum class CallKind { putAccount, eraseAccount, revokeCredential };

std::string_view kindName(CallKind kind);
std::optional<CallKind> kindFrom(std::string_view name);

// What a door answered: its status once a whole answer came within the deadline, or else the fault that ended the call,
// a bounded word (`timeout`, `unreachable`, `cut`, `network`). Never a body.
struct DoorAnswer {
  std::optional<int> status;
  std::string fault;

  static DoorAnswer answered(int status) { return DoorAnswer{status, ""}; }
  static DoorAnswer unanswered(std::string fault) { return DoorAnswer{std::nullopt, std::move(fault)}; }

  // The status as text, or the fault.
  std::string word() const;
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
  // lease ends, and one that lives finishes it first.
  static constexpr std::int64_t kLeaseSlackMs = 10'000;

  std::int64_t id = 0;
  CallKind kind = CallKind::putAccount;
  std::string target;
  std::string body;
  int attempts = 0;
  std::optional<std::int64_t> nextAtMs;
  std::string lastOutcome;
  std::int64_t version = 0;

  // The whole exchange's deadline: 30 s for an erasure, whose three acts take a transaction a tree; 2 s for every other.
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

// owed_roadmap_calls: each call written by the repository whose change owes it, in that change's transaction; the sweep
// reads, claims and finishes them here. A write lands only over the version the call was read at, so two sweeps never
// finish one call twice.
struct OwedRoadmapCalls {
  virtual ~OwedRoadmapCalls() = default;
  // At most `limit` calls due at `nowMs`, the earliest due first.
  virtual std::vector<OwedRoadmapCall> due(std::int64_t nowMs, int limit) = 0;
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
};

// The footprint door (§8.5), asked inside a link's request and never owed: whether the service holds anything of the
// account. It throws where the door gave no `200` with an answer, which fails the link: a footprint that did not answer
// is never read as holding nothing.
struct RoadmapFootprints {
  virtual ~RoadmapFootprints() = default;
  virtual bool holds(const UserId& account) = 0;
};

// What the platform finishes once the service acknowledged a call that ends something of the platform's own. Each is
// idempotent: a call answered twice finishes twice.
struct Acknowledgements {
  virtual ~Acknowledgements() = default;
  // The service erased the account: the platform's own rows of it go, while its close is final at `nowMs`.
  virtual void accountErased(const UserId& account, UnixMs nowMs) = 0;
  // The service dropped the credential: its revoked row goes, of whichever kind its id names.
  virtual void credentialRevoked(const std::string& id) = 0;
};

}
