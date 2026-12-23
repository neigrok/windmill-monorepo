#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"
#include "platform/domain/ProductService.h"

#include <string>

namespace wm {

// The replica each session last pushed for (web-device-parity.md §7, Cleared): the sync push records it, and GET /v1/me
// answers it, so a browser that arrives under the same session with another replica can tell its store was cleared.
// Whoever keeps sessions keeps their replicas, and a session's deletion takes its replica with it.
struct SessionReplicas {
  // What recording a replica did to the session.
  enum class Recorded {
    // The session holds the replica now.
    changed,
    // It held the replica already, and nothing was written.
    unchanged,
    // No session of the account has the digest: it is gone, or it is another account's. Nothing was written.
    absent,
  };

  virtual ~SessionReplicas() = default;
  // `account`'s session whose token's digest is `sessionDigest` last pushed for `replica`.
  virtual Recorded recordSyncReplica(const std::string& sessionDigest, const UserId& account, const std::string& replica) = 0;
  // The session whose id is `sessionId` last pushed `service`'s product for `replica`, as the service reports it
  // (roadmap-service.md §8.2). Gym's service takes over the platform's sync, so its report is the sync replica
  // (gym-service.md §8.1). True when a session live at `now` holds it now, the same replica again included; false, with
  // nothing written, when no live session has that id.
  virtual bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica,
                                    UnixMs now) = 0;
};

}
