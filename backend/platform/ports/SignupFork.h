#pragma once

#include "platform/domain/Ids.h"  // UserId

#include <functional>
#include <optional>
#include <string>

namespace wm {

// Already rendered by the product that owns the words; the platform only prints them.
struct ForkDescription {
  std::string title;
  std::string meta;
};

// Plants a copy of a source when a fork link is followed. Injecting nothing no-ops both steps;
// the source id is an opaque string.
struct SignupFork {
  using Described = std::function<void(std::optional<ForkDescription>)>;
  using Planted = std::function<void(std::optional<std::string>)>;

  virtual ~SignupFork() = default;

  // The source's words handed to `described` once, on any thread, or empty if unreadable or not read in time.
  virtual void describe(const std::string& source, Described described) = 0;

  // The new id handed to `planted` once, on any thread, or empty if no copy was planted in time.
  virtual void plant(const std::string& source, const UserId& user, Planted planted) = 0;
};

}
