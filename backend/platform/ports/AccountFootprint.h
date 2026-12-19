#pragma once

#include "platform/domain/Ids.h"

namespace wm {

// Whether an account holds anything a merge would destroy. Every product must be represented — a
// product missing from the probe set reports an account empty that is not.
struct AccountFootprint {
  virtual ~AccountFootprint() = default;
  virtual bool anyData(const UserId& userId) = 0;
};

// An account's footprint another service keeps, asked over its doors (roadmap's, roadmap-service.md §8.5). One that
// gives no answer throws, so an account is never read as holding nothing there unless the service said so.
struct ServiceFootprint {
  virtual ~ServiceFootprint() = default;
  // Whether the account holds anything there, changing nothing: a link's pre-check.
  virtual bool anyData(const UserId& userId) = 0;
  // The same, asked once a link holds the account's row, and where the account holds nothing the service fences it:
  // every write of it is refused until the fence is released or the account erased.
  virtual bool anyDataElseFence(const UserId& userId) = 0;
};

}
