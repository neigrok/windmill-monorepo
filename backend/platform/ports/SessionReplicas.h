#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"
#include "platform/domain/ProductService.h"

#include <string>

namespace wm {

// The replica each session last pushed each product for (web-device-parity.md §7, Cleared): the product's service reports
// it, and GET /v1/me answers it, so a browser that arrives under the same session with another replica can tell its store
// was cleared. Whoever keeps sessions keeps their replicas, and a session's deletion takes its replicas with it.
struct SessionReplicas {
  virtual ~SessionReplicas() = default;
  // The session whose id is `sessionId` last pushed `service`'s product for `replica`, as the service reports it
  // (roadmap-service.md §8.2). True when a session live at `now` holds it now, the same replica again included; false,
  // with nothing written, when no live session has that id.
  virtual bool recordServiceReplica(ProductService service, const std::string& sessionId, const std::string& replica,
                                    UnixMs now) = 0;
};

}
