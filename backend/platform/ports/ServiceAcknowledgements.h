#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"

#include <string>

namespace wm {

// What the platform finishes of its own once every product service acknowledged the end of something here
// (roadmap-service.md §8.5, journal-service.md §8.4). Each is idempotent: an ending acknowledged twice finishes twice.
struct ServiceAcknowledgements {
  virtual ~ServiceAcknowledgements() = default;
  // Every service erased the account: the platform's own rows of it go, while its close is final at `nowMs`.
  virtual void accountErased(const UserId& account, UnixMs nowMs) = 0;
  // Every service dropped the credential: its revoked row goes, of whichever kind its id names.
  virtual void credentialRevoked(const std::string& id) = 0;
};

}
