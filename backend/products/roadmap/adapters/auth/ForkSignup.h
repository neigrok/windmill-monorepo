#pragma once

#include "platform/ports/SignupFork.h"
#include "products/roadmap/ports/TreeForks.h"

#include <optional>
#include <string>

namespace wm {

class ForkSignup : public SignupFork {
public:
  explicit ForkSignup(TreeForks& fork);

  std::optional<ForkDescription> describe(const std::string& source) override;
  void plant(const std::string& source, const UserId& user, Planted planted) override;

private:
  TreeForks& fork_;
};

}
