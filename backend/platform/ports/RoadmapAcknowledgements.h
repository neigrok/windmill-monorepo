#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"

#include <string>

namespace wm {

// What the platform finishes of its own once the roadmap service acknowledged a call that ends something here
// (roadmap-service.md §8.5). Each is idempotent: a call answered twice finishes twice.
struct RoadmapAcknowledgements {
  virtual ~RoadmapAcknowledgements() = default;
  // The service erased the account: the platform's own rows of it go, while its close is final at `nowMs`.
  virtual void accountErased(const UserId& account, UnixMs nowMs) = 0;
  // The service dropped the credential: its revoked row goes, of whichever kind its id names.
  virtual void credentialRevoked(const std::string& id) = 0;
};

}
