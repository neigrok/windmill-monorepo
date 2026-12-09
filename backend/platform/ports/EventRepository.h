#pragma once

#include "platform/domain/Ids.h"

#include <chrono>
#include <cstdint>
#include <functional>
#include <optional>
#include <set>
#include <string>
#include <vector>

namespace wm {

// `props` is compact JSON text of the flat props object, stored verbatim as jsonb.
struct FunnelEvent {
  std::string name;
  std::int64_t clientMs = 0;
  std::string props = "{}";
  std::string id;
};

// What only the server records, never a client: the subscription follower's lifecycle events (§10), and the device keys
// they are told under. The intake refuses a client event of one of these names and a batch sent under one of these keys,
// so no client can forge a server event or take its insert_id.
// `ai_spend`, told under `windmill-backend`, is reserved too: its series holds only the server's events.
inline const std::set<std::string> kServerOriginEvents{
    "subscription_started", "subscription_renewed", "subscription_renewal_turned_off", "subscription_payment_failed",
    "subscription_expired", "subscription_revoked", "ai_spend"};
inline const std::string kSubscriptionDevicePrefix = "subscription-";
inline const std::string kServerDevice = "windmill-backend";

inline bool isServerOriginDevice(const std::string& sessionKey) {
  return sessionKey.rfind(kSubscriptionDevicePrefix, 0) == 0 || sessionKey == kServerDevice;
}

// A product event the server records itself, with no client present. It is told under the account it is attributed to
// alone, or, when it is no one's, under its device key, never both, so no server event ties a device to an account. Its
// event's `id` is its key, a digest that names no person: the store records each key once, however often it is told.
struct ServerEvent {
  std::string sessionKey;  // the device key; empty once the event is attributed to an account
  std::optional<UserId> user;
  FunnelEvent event;
};

// Append-only telemetry sink; nullopt user means a ghost session.
struct EventRepository {
  virtual ~EventRepository() = default;
  virtual void append(const std::string& sessionKey, const std::optional<UserId>& user,
                      const std::vector<FunnelEvent>& events) = 0;
  virtual int countInLastDay(const std::string& sessionKey) = 0;
};

// An unforwarded server-origin event due for resend, with how many resend failures it has already suffered.
struct PendingServerEvent {
  ServerEvent event;
  int attempts = 0;
};

// Durable forwarding state of server-origin events: rows with a server_key whose delivery to Amplitude has not yet been
// confirmed stay unforwarded until marked, or until account erasure or retention deletes the row.
struct ServerEventStore {
  virtual ~ServerEventStore() = default;
  virtual std::vector<PendingServerEvent> unforwardedServerEvents(std::chrono::seconds minAge, int limit) = 0;
  virtual bool markForwarded(const std::string& serverKey) = 0;
  virtual void backoffForward(const std::string& serverKey, std::chrono::seconds delay) = 0;
};

enum class ForwardOutcome { Delivered, TransientFailure, Rejected };

// Where stored events go next, Amplitude in production: the intake forwards a client batch it stored, the subscription
// follower each event the server recorded. A forward does not throw: a delivery that fails is the forwarder's to report.
struct EventForwarder {
  virtual ~EventForwarder() = default;
  virtual void forward(const std::string& sessionKey, const std::optional<UserId>& user,
                       const std::vector<FunnelEvent>& events, const std::string& idSeed = "") = 0;
  // Notifies `onComplete` once delivery finishes (Delivered on HTTP 2xx, Rejected on non-429 4xx, TransientFailure otherwise).
  virtual void forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                                   const std::vector<FunnelEvent>& events,
                                   std::function<void(ForwardOutcome)> onComplete,
                                   const std::string& idSeed = "") {
    forward(sessionKey, user, events, idSeed);
    if (onComplete) onComplete(ForwardOutcome::Delivered);
  }
};

}
