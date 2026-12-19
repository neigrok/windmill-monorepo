#include "products/roadmap/adapters/auth/ForkSignup.h"

#include <trantor/utils/Logger.h>
#include "platform/application/WriteObservation.h"

namespace wm {

ForkSignup::ForkSignup(TreeForks& fork) : fork_(fork) {}

void ForkSignup::describe(const std::string& source, Described described) {
  const std::optional<TreeForks::Description> found = fork_.describe(TreeId{source});
  if (!found) {
    described(std::nullopt);
    return;
  }

  const std::string meta = found->steps == 1 ? "1 step" : std::to_string(found->steps) + " steps";
  described(ForkDescription{found->title, meta});
}

void ForkSignup::plant(const std::string& source, const UserId& user, Planted planted) {
  std::optional<std::string> copy;
  {
    WriteObservation observation("roadmap.signup.fork", "roadmap", "server-origin");
    WriteContext context(observation);
    try {
      // One sign-up plants one copy of its source, however often its answer is asked for again.
      TreeForks::Result r = fork_.fork(TreeId{source}, "", "", user, "signup-" + source);
      if (r.outcome == TreeForks::Outcome::forked) {
        observation.finish();
        copy = r.data.id.str();
      } else {
        observation.finish("source-missing-or-id-taken");
        LOG_WARN << "pending signup fork refused";
      }
    } catch (const std::exception& e) {
      observation.fail(e);
      LOG_ERROR << "pending signup fork failed";
    }
  }

  planted(copy);
}

}
