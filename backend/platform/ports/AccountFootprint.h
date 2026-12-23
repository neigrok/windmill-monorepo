#pragma once

#include "platform/domain/Ids.h"
#include "platform/domain/ProductService.h"

#include <cstdint>
#include <stdexcept>
#include <variant>

namespace wm {

// Whether an account holds anything a merge would destroy. Every product must be represented — a
// product missing from the probe set reports an account empty that is not.
struct AccountFootprint {
  virtual ~AccountFootprint() = default;
  virtual bool anyData(const UserId& userId) = 0;
};

// A link's place among every fence and release of an account at every product service (roadmap-service.md §8.5): drawn
// once a link from roadmap_fence_orders, carried by the link's fences and by their releases, so a call that lands late
// never undoes a later link's. Positive, and never above 2^53 - 1.
struct FenceOrder {
  std::int64_t value = 0;
};

// A footprint kept elsewhere that gave no answer at all, by its deadline or for want of a connection; its message words
// the door and the fault. Nothing was decided, so the same request may go through once the service answers.
struct FootprintUnanswered : std::runtime_error {
  using std::runtime_error::runtime_error;
};

// What a service answers a link's fence: the account holds data there; it holds none and is fenced; or the service keeps
// a fence order at or above the link's, so the link's fence never stood.
enum class FenceAnswer { holds, fenced, superseded };

// What a link learns of an account under its row's lock: it holds data; it holds none, and every service that keeps more
// of it fenced it; or `service` answered the link's fence superseded.
struct AccountHolds {};
struct AccountEmpty {};
struct FenceSuperseded {
  ProductService service = ProductService::roadmap;
};
using LockedFootprint = std::variant<AccountHolds, AccountEmpty, FenceSuperseded>;

// An account's footprint a product service keeps, asked over its doors (roadmap-service.md §8.5). One that gives no
// answer throws FootprintUnanswered, and any other answer but a footprint or a superseded fence throws, so an account is
// never read as holding nothing there unless the service said so.
struct ServiceFootprint {
  virtual ~ServiceFootprint() = default;
  virtual ProductService service() const = 0;
  // Whether the account holds anything there, changing nothing: a link's pre-check.
  virtual bool anyData(const UserId& userId) = 0;
  // The same, asked once a link holds the account's row, under the link's `order`; where the account holds nothing the
  // service fences it at that order: every write of it is refused until a release at that order or above, or the
  // account's erasure. Superseded where the service keeps an order at or above `order`, raising nothing.
  virtual FenceAnswer fenceUnlessHolding(const UserId& userId, FenceOrder order) = 0;
};

}
