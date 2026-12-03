#pragma once

#include "platform/adapters/http/Caller.h"
#include "platform/application/AuthService.h"
#include "platform/application/LiveSessions.h"
#include "platform/application/WorkerPool.h"
#include "platform/application/sync/SyncLive.h"
#include "platform/application/sync/SyncService.h"
#include "platform/domain/sync/Credentials.h"
#include "platform/ports/Clock.h"

#include <drogon/HttpFilter.h>
#include <drogon/WebSocketController.h>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <set>
#include <string>

namespace wm::sync {

// The most bytes one inbound message on the live channel carries. The framework holds one inbound limit for every socket
// and drops the connection of a larger message with no word to the handler, and main.cpp sets it to this.
constexpr std::size_t kMaxLiveMessageBytes = 1024 * 1024;

struct SyncSocketDeps {
  std::shared_ptr<SyncLive> live;
  std::shared_ptr<WorkerPool> workers;
  std::shared_ptr<AuthService> auth;
  // The registry AuthService tells its revocations to, so a revoked session's socket closes at once.
  std::shared_ptr<LiveSessions> sessions;
  std::shared_ptr<Clock> clock;
  // The set main.cpp composes for CORS, so the socket and the JSON API agree on who may call from a browser.
  std::set<std::string> allowedOrigins;
  // The registry's minVersion, and the epoch a refused upgrade carries (§9.1), as SyncDeps holds them.
  std::int64_t minSchema = 1;
  std::string epoch;
};

// Makes the controller live at /v1/sync/live and starts the session re-proof heartbeat. Call once, before app().run().
void installSyncSocket(SyncSocketDeps deps);
// Stop the session heartbeat and release its dependencies after the app's IO loops stop.
void uninstallSyncSocket();

// The gate's step 3 on a worker: whom the upgrade's credentials serve it as now, and the refusal it answers — 401 for
// credentials that fail, a WARN line under `sync.live.upgrade`, and 503 for ones that cannot be read, which names no caller
// and reports there as a failure.
struct UpgradeProof {
  std::optional<SentCaller> caller;
  std::optional<SyncReply> refusal;
};
UpgradeProof proveUpgrade(AuthService& auth, const SentCredentials& sent, const Json::Value& envelope);

// The upgrade to /v1/sync/live?schema=<version>, before the connection upgrades, in this order:
// 1. a stated origin off the allow-list → 403, since a WebSocket upgrade gets no CORS preflight;
// 2. §9.1's version, the query parameter `schema` alone (a browser WebSocket cannot send headers) as Drogon presents
//    it (the last value of a repeated one): missing or not a decimal integer → 400 malformed, below minSchema → 426;
// 3. §9.1's credentials, from every header line the upgrade was received with (SentCredentials::fromOccurrences),
//    resolved on a worker: ones that fail → 401 unauthenticated, never an anonymous socket.
// Each refusal writes one WARN line under `sync.live.upgrade`, which no access line follows. The answer returns to the
// connection's own loop, on which it is called, which leaves the caller for the upgrade's access line, and Drogon upgrades
// it served as the credential's account.
void admitUpgrade(const SyncSocketDeps& deps, const drogon::HttpRequestPtr& req, drogon::FilterCallback&& refuse,
                  drogon::FilterChainCallback&& pass);

// admitUpgrade over the installed socket's deps. Drogon creates the gate by the name SyncSocket's path list gives.
class SyncUpgradeGate : public drogon::HttpFilter<SyncUpgradeGate> {
public:
  void doFilter(const drogon::HttpRequestPtr& req, drogon::FilterCallback&& refuse, drogon::FilterChainCallback&& pass) override;
};

// §9.5 WebSocket /v1/sync/live: a thin door onto SyncLive, which decides everything. Only ping is answered on the
// IO thread; the open, sub, unsub and close run on the connection's strand of the worker pool. A socket keeps the
// principal its upgrade was served as, and closes, never going on as anonymous, when its session stops resolving.
class SyncSocket : public drogon::WebSocketController<SyncSocket, false> {
public:
  void handleNewConnection(const drogon::HttpRequestPtr& req, const drogon::WebSocketConnectionPtr& conn) override;
  void handleNewMessage(const drogon::WebSocketConnectionPtr& conn, std::string&& message, const drogon::WebSocketMessageType& type) override;
  void handleConnectionClosed(const drogon::WebSocketConnectionPtr& conn) override;

  WS_PATH_LIST_BEGIN
  WS_PATH_ADD("/v1/sync/live", "wm::sync::SyncUpgradeGate");
  WS_PATH_LIST_END
};

}
