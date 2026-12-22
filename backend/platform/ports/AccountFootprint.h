#pragma once

#include "platform/domain/Ids.h"

#include <cstdint>
#include <stdexcept>

namespace wm {

// Whether an account holds anything a merge would destroy. Every product must be represented — a
// product missing from the probe set reports an account empty that is not.
struct AccountFootprint {
  virtual ~AccountFootprint() = default;
  virtual bool anyData(const UserId& userId) = 0;
};

// A link's place among every fence and release of an account at the roadmap service (roadmap-service.md §8.5): drawn
// once a link from roadmap_fence_orders, carried by the link's fence and by its release, so a call that lands late never
// undoes a later link's. Positive, and never above 2^53 - 1.
struct FenceOrder {
  std::int64_t value = 0;
};

// A footprint kept elsewhere that gave no answer at all, by its deadline or for want of a connection; its message words
// the door and the fault. Nothing was decided, so the same request may go through once the service answers.
struct FootprintUnanswered : std::runtime_error {
  using std::runtime_error::runtime_error;
};

// What a link learns of an account under its row's lock: it holds data, or it holds none and is fenced wherever a
// service keeps more of it, or that service keeps a fence order at or above the link's, so the link's fence never
// stood.
enum class LockedFootprint { holds, empty, superseded };

// An account's footprint another service keeps, asked over its doors (roadmap's, roadmap-service.md §8.5). One that
// gives no answer throws FootprintUnanswered, and any other answer but a footprint or a superseded fence throws, so an
// account is never read as holding nothing there unless the service said so.
struct ServiceFootprint {
  virtual ~ServiceFootprint() = default;
  // Whether the account holds anything there, changing nothing: a link's pre-check.
  virtual bool anyData(const UserId& userId) = 0;
  // The same, asked once a link holds the account's row, under the link's `order`; where the account holds nothing the
  // service fences it at that order: every write of it is refused until a release at that order or above, or the
  // account's erasure. Superseded where the service keeps an order at or above `order`, raising nothing.
  virtual LockedFootprint fenceUnlessHolding(const UserId& userId, FenceOrder order) = 0;
};

}
