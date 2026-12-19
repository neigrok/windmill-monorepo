#pragma once

#include "platform/ports/SignupFork.h"
#include "products/roadmap/ports/TreeForks.h"

#include <optional>
#include <string>

namespace wm {

class ForkSignup : public SignupFork {
public:
  explicit ForkSignup(TreeForks& fork);

  void describe(const std::string& source, Described described) override;
  void plant(const std::string& source, const UserId& user, Planted planted) override;

private:
  TreeForks& fork_;
};

}
