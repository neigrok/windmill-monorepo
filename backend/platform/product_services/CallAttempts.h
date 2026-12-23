#pragma once

#include "platform/domain/Ids.h"
#include "platform/ports/Clock.h"
#include "platform/ports/ServiceAcknowledgements.h"
#include "platform/product_services/OwedCalls.h"

#include <optional>
#include <string>

namespace wm::product_services {

// One attempt at a call owed to a product service, its sweep's and a sign-in's alike: claimed, called through the
// service's own doors, then finished. An ending is finished by the last service that acknowledges it, and the platform
// finishes its own part of it only then.
class CallAttempts {
public:
  CallAttempts(OwedCalls& calls, ServiceDoors& doors, ServiceAcknowledgements& acknowledgements, Clock& clock);

  // `due` claimed over the version it was read at, else nullopt; throws where the store failed, leaving it to its lease.
  std::optional<DoorAnswer> attempt(const OwedCall& due);
  // A sign-in's plant claimed only while no attempt has, else nullopt; throws where the store failed, leaving it owed.
  std::optional<DoorAnswer> attemptUnclaimedPlant(const UserId& account, const std::string& source);

private:
  // `claimed` called and finished at the version it was claimed at, in one line naming its kind, answer and outcome.
  DoorAnswer made(const OwedCall& claimed);
  // `call`, its service having answered it done, ended here: the word of how, `done`, `acknowledged` while another
  // service's call of the same ending stands, or `done-moved` where the row moved past the version it was called at.
  const char* finished(const OwedCall& call);
  // An ending's call the same, the platform's own part of the ending finished once every service acknowledged it.
  const char* finishedEnding(const OwedCall& call);

  OwedCalls& calls_;
  ServiceDoors& doors_;
  ServiceAcknowledgements& acknowledgements_;
  Clock& clock_;
};

}
