#include "platform/adapters/amplitude/AmplitudeClient.h"
#include "platform/adapters/clock/SystemClock.h"
#include "platform/adapters/oidc/AppleOAuthClient.h"
#include "platform/adapters/oidc/GoogleOAuthClient.h"
#include "platform/adapters/postgres/PgAccountFootprint.h"
#include "platform/application/AiBudgetAlerts.h"
#include "platform/application/AiBudgetHoldSweep.h"
#include "platform/ai_installations/AiInstallationApi.h"
#include "platform/ai_passes/AiPassApi.h"
#include "platform/ai_service/AiGrantsClient.h"
#include "platform/ai_service/AiServiceClient.h"
#include "platform/ai_installations/PgAiInstallations.h"
#include "products/gym/onboarding/PgOnboardingRepository.h"
#include "products/gym/onboarding/OnboardingService.h"
#include "products/gym/coach/AnthropicCoachModel.h"
#include "products/gym/coach/CoachWords.h"
#include "products/gym/coach/TurnService.h"
#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "platform/adapters/email/ResendClient.h"
#include "platform/adapters/email/ResendEmailSender.h"
#include "platform/adapters/email/ResendWebhookApi.h"
#include "platform/adapters/http/AccessLog.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/application/WriteObservation.h"
#include "platform/adapters/sentry/LogTee.h"
#include "platform/adapters/sentry/ObservedTool.h"
#include "products/roadmap/adapters/ws/Collab.h"
#include "platform/adapters/sentry/SentryClient.h"
#include "platform/adapters/http/AuthApi.h"
#include "products/roadmap/adapters/auth/ForkSignup.h"
#include "platform/adapters/http/EventsApi.h"
#include "platform/adapters/http/FeedbackApi.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/application/ProcessStop.h"
#include "platform/adapters/http/McpKeyApi.h"
#include "platform/adapters/http/OAuthApi.h"
#include "platform/adapters/http/RateLimiter.h"
#include "platform/adapters/http/ReplyWait.h"
#include "products/roadmap/adapters/llm/AnthropicAgent.h"
#include "platform/adapters/mcp/CompositeToolHost.h"
#include "platform/adapters/mcp/McpHttpEndpoint.h"
#include "platform/adapters/mcp/McpServer.h"
#include "products/roadmap/adapters/mcp/RoadmapResources.h"
#include "products/roadmap/adapters/mcp/RoadmapDoorTools.h"
#include "products/roadmap/adapters/mcp/RoadmapTools.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/amplitude/AmplitudeUsageSink.h"
#include "platform/adapters/postgres/PgAiUsageRepository.h"
#include "platform/adapters/postgres/PgAiBudgetRepository.h"
#include "platform/adapters/llm/AiCallBudget.h"
#include "platform/adapters/http/AiAllowanceApi.h"
#include "platform/adapters/postgres/PgEventRepository.h"
#include "platform/adapters/postgres/PgFeedbackRepository.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "platform/adapters/postgres/PgOAuthRepository.h"
#include "products/roadmap/adapters/postgres/PgOgImageRepository.h"
#include "products/roadmap/adapters/postgres/PgOgVideoRepository.h"
#include "products/roadmap/adapters/postgres/PgOpLog.h"
#include "products/roadmap/adapters/postgres/PgRoadmapRecords.h"
#include "products/roadmap/adapters/postgres/PgProgressRepository.h"
#include "products/roadmap/adapters/email/ResendReminderSender.h"
#include "products/roadmap/adapters/postgres/PgReminderRepository.h"
#include "platform/adapters/postgres/PgRetentionStore.h"
#include "platform/adapters/postgres/PgServerErrorRepository.h"
#include "platform/adapters/postgres/PgSweepMutex.h"
#include "products/roadmap/adapters/postgres/PgTendRunRepository.h"
#include "platform/adapters/postgres/PgPool.h"
#include "products/roadmap/adapters/postgres/PgTreeRepository.h"
#include "products/roadmap/adapters/ws/PresenceHub.h"
#include "products/roadmap/adapters/ws/WsPresenceBus.h"
#include "platform/application/AuthService.h"
#include "platform/application/Entitlements.h"
#include "platform/application/LiveSessions.h"
#include "platform/domain/AiFuse.h"
#include "platform/domain/MailArming.h"
#include "products/roadmap/application/DoorForks.h"
#include "products/roadmap/application/ForkService.h"
#include "platform/application/McpKeyService.h"
#include "platform/application/OAuthService.h"
#include "products/roadmap/application/OwnerProgress.h"
#include "products/roadmap/application/NodeEdits.h"
#include "products/roadmap/application/ProgressService.h"
#include "products/roadmap/application/RoomRegistry.h"
#include "products/roadmap/application/TendingService.h"
#include "products/roadmap/application/TreeRegistry.h"
#include "platform/application/ClosedAccountSweep.h"
#include "platform/application/RetentionSweep.h"
#include "platform/application/ServerEventResender.h"
#include "products/roadmap/application/ReminderSweep.h"
#include "products/roadmap/application/RoadmapDoor.h"
#include "products/roadmap/routes.h"
#include "products/journal/adapters/email/ResendNudgeSender.h"
#include "platform/adapters/llm/AnthropicClient.h"
#include "products/journal/adapters/llm/AiServiceCurator.h"
#include "products/journal/adapters/llm/UnconfiguredModels.h"
#include "products/journal/adapters/llm/AiServiceSegmenter.h"
#include "products/journal/adapters/llm/HttpEmbedder.h"
#include "products/journal/adapters/llm/OpenAiTranscriber.h"
#include "products/journal/adapters/postgres/PgEchoRepository.h"
#include "products/journal/adapters/postgres/PgJournalRepository.h"
#include "products/journal/adapters/postgres/PgNudgeRepository.h"
#include "products/journal/application/EchoDerivations.h"
#include "products/journal/sync/JournalFeed.h"
#include "products/journal/application/WarmEchoRepository.h"
#include "products/journal/routes.h"
#include "products/gym/adapters/llm/AnthropicAsk.h"
#include "products/gym/adapters/mcp/GymToolCatalog.h"
#include "products/gym/adapters/mcp/GymTools.h"
#include "products/gym/adapters/postgres/PgAskThreadRepository.h"
#include "products/gym/adapters/postgres/PgBodyweightRepository.h"
#include "products/gym/adapters/postgres/PgCatalogRepository.h"
#include "products/gym/adapters/postgres/PgLogRepository.h"
#include "products/gym/adapters/postgres/PgNotesRepository.h"
#include "products/gym/adapters/postgres/PgPreferencesRepository.h"
#include "products/gym/adapters/postgres/PgProgramRepository.h"
#include "products/gym/application/AskService.h"
#include "products/gym/application/ThreadService.h"
#include "products/gym/application/TrainingService.h"
#include "products/gym/sync/GymDoor.h"
#include "platform/infra/AppOrigin.h"
#include "platform/infra/SyncProducts.h"
#include "products/gym/routes.h"
#include "platform/subscriptions/FeedFollower.h"
#include "platform/subscriptions/GrantRecorder.h"
#include "platform/subscriptions/GrantSweep.h"
#include "platform/subscriptions/PeriodFunding.h"
#include "platform/subscriptions/PgEntitlementCopy.h"
#include "platform/subscriptions/PgLifecycleEvents.h"
#include "platform/subscriptions/PgOwedUnbinds.h"
#include "platform/subscriptions/PgPeriodGrants.h"
#include "platform/subscriptions/SubscriptionApi.h"
#include "platform/subscriptions/SubscriptionServiceClient.h"
#include "platform/subscriptions/UnbindSweep.h"

#include "platform/adapters/http/SyncApi.h"
#include "platform/adapters/postgres/PgSyncStore.h"
#include "platform/adapters/ws/SyncSocket.h"
#include "platform/application/WorkerPool.h"
#include "platform/application/sync/Admission.h"
#include "platform/application/sync/SyncCatalog.h"
#include "platform/application/sync/SyncLive.h"
#include "platform/application/sync/SyncService.h"
#ifdef WM_SYNC_PROBE
#include "products/probe/ProbeRegistry.h"
#include "products/probe/adapters/http/DevApi.h"
#include "products/probe/adapters/postgres/PgProbe.h"
#endif

#include <curl/curl.h>
#include <drogon/drogon.h>

#include <algorithm>
#include <future>
#include <cstdio>
#include <cctype>
#include <cstdlib>
#include <memory>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>

namespace {
struct SyncChanges : wm::sync::ChangeFeed {
  explicit SyncChanges(std::shared_ptr<wm::sync::ChangeFeed> feed) : target(std::move(feed)) {}
  std::shared_ptr<wm::sync::ChangeFeed> target;
  void publish(const wm::sync::CommittedChange& change) override { target->publish(change); }
};

struct SyncEngine {
  SyncEngine(std::shared_ptr<wm::sync::SyncCatalog> catalog, std::shared_ptr<wm::PgPool> pool,
             wm::Clock& clock, wm::FailureReporter& errors, std::shared_ptr<wm::SessionReplicas> sessionReplicas,
             std::size_t workerCount, std::size_t queueCeiling)
      : catalog(std::move(catalog)), store(std::move(pool), limits.lockTimeoutMs),
        physicalClock(std::make_shared<wm::sync::PhysicalClock>(clock)),
        live(std::make_shared<wm::sync::SyncLive>(*this->catalog, store, limits)),
        changes{live}, admission(*this->catalog, store, changes, serverClock, errors, limits),
        service(std::make_shared<wm::sync::SyncService>(*this->catalog, store, admission, *physicalClock,
                                                        std::make_shared<wm::FailureWindow>(errors, "sync.push.bind_unavailable"),
                                                        std::move(sessionReplicas))),
        workers(std::make_shared<wm::WorkerPool>("sync", workerCount, queueCeiling,
                                                 std::make_shared<wm::FailureWindow>(errors, "worker_pool.saturated"))) {}

  ~SyncEngine() { stop(); }
  void stop() {
    wm::sync::uninstallSyncSocket();
    workers->stopAndJoin();
    changes.target = live;
    watcher.reset();
  }

  std::shared_ptr<wm::sync::SyncCatalog> catalog;
  wm::sync::Limits limits;
  wm::sync::PgSyncStore store;
  wm::sync::ServerClock serverClock;
  std::shared_ptr<wm::sync::PhysicalClock> physicalClock;
  std::shared_ptr<wm::PageWatcher> watcher;
  std::shared_ptr<wm::sync::SyncLive> live;
  SyncChanges changes;
  wm::sync::Admission admission;
  std::shared_ptr<wm::sync::SyncService> service;
  std::shared_ptr<wm::WorkerPool> workers;
};

// A retention window in days. Unset or unreadable keeps the built-in default; 0 or less means keep
// forever, which the sweep honours by skipping that table.
int envDays(const char* name, int fallback) {
  const char* value = std::getenv(name);
  if (!value || !*value) return fallback;
  try {
    return std::stoi(value);
  } catch (const std::exception&) {
    return fallback;
  }
}
}

// Whether the failure reports still to send were sent within `limit`. They are waited for on a thread of their own:
// the reporter's own wait, for a host it cannot reach, is longer than a stopping process may take.
static bool reportsSentWithin(std::shared_ptr<wm::SentryClient> reporter, std::chrono::milliseconds limit) {
  if (!reporter) return true;
  const auto sent = std::make_shared<std::promise<void>>();
  std::future<void> done = sent->get_future();
  std::thread([reporter = std::move(reporter), sent] {
    reporter->drain();
    sent->set_value();
  }).detach();
  return done.wait_for(limit) == std::future_status::ready;
}

// The two halves of ProcessStop::kExitFlushLimit: the log, then the reports.
static constexpr std::chrono::milliseconds kLogFlushLimit{1000};
static constexpr std::chrono::milliseconds kReportsFlushLimit = wm::ProcessStop::kExitFlushLimit - kLogFlushLimit;

static int runServer(wm::ObservabilityLifetime& lifetime, std::shared_ptr<wm::SentryClient>& reporter) {
  using namespace wm;

#ifdef WM_SYNC_PROBE
  // windmill_server_probe serves the probe, a test and dev product: never where the app is served over https.
  if (const char* appUrl = std::getenv("WINDMILL_APP_URL"); appUrl && std::string(appUrl).rfind("https://", 0) == 0) {
    std::fprintf(stderr, "windmill_server_probe refuses an https WINDMILL_APP_URL: the probe product never runs in production\n");
    return 1;
  }
#endif

  // Also sizes the database pool, with the sync engine's workers (engine.md §6) beside the IO threads.
  const unsigned int ioThreads = std::max(4u, std::thread::hardware_concurrency());
  constexpr std::size_t kSyncWorkers = 4;
  constexpr std::size_t kSyncQueueCeiling = 256;

  const char* url = std::getenv("DATABASE_URL");
  std::string connString = url ? url : "postgresql://localhost/windmill";
  auto pool = std::make_shared<PgPool>(
      connString, std::min(PgPool::kMaxConnections, ioThreads + kSyncWorkers + PgPool::kReservedConnections));
  const Hlc genesis{1, 0, "genesis"};

  auto trees = std::make_shared<PgTreeRepository>(pool);
  auto progress = std::make_shared<PgProgressRepository>(pool);
  auto progressService = std::make_shared<ProgressService>(*progress, *trees);

  auto oplog = std::make_shared<PgOpLog>(pool);
  auto bus = std::make_shared<WsPresenceBus>();
  auto registry = std::make_shared<RoomRegistry>(*trees, *oplog, *bus);
  lifetime.onStop([registry, bus] {
    registry->whenAccessChanges({});
    bus->setReadGate({});
    setCollab(nullptr);
  }, trees, oplog);
  lifetime.watch(registry, trees, oplog, bus);
  auto presence = std::make_shared<PresenceHub>(*bus);

  // The session rides in an HttpOnly cookie whose Secure flag and scopes follow the deployment: the live Domain, and
  // every Domain it was set in before (engine.md §9.1 Session cookie scopes).
  std::string appBaseUrl = appOriginFromEnvironment();
  const char* resendKey = std::getenv("RESEND_API_KEY");
  const char* resendFrom = std::getenv("RESEND_FROM");
  const char* resendBaseUrl = std::getenv("RESEND_BASE_URL");
  const char* cookieDomainEnv = std::getenv("WINDMILL_COOKIE_DOMAIN");
  const char* retiredCookieDomainsEnv = std::getenv("WINDMILL_COOKIE_RETIRED_DOMAINS");
  std::optional<SessionCookieScopes> cookieScopes;
  try {
    cookieScopes.emplace(cookieDomainEnv ? cookieDomainEnv : "", retiredCookieDomainsEnv ? retiredCookieDomainsEnv : "");
  } catch (const std::invalid_argument&) {
    std::fprintf(stderr, "refusing to start: invalid cookie domain configuration (WINDMILL_COOKIE_DOMAIN, WINDMILL_COOKIE_RETIRED_DOMAINS)\n");
    return 1;
  }
  bool secureCookies = appBaseUrl.rfind("https://", 0) == 0;

  auto resendClient = std::make_shared<ResendClient>(
      resendKey ? resendKey : "", resendFrom ? resendFrom : "Windmill <login@windmill.works>",
      resendBaseUrl ? resendBaseUrl : "https://api.resend.com");
  lifetime.watch(resendClient);
  auto emailSender = std::make_shared<ResendEmailSender>(*resendClient);
  auto tokens = std::make_shared<OpenSslTokenGenerator>();
  auto systemClock = std::make_shared<SystemClock>();
  auto ownerProgress = std::make_shared<OwnerProgress>(*progress, *trees, *systemClock);

  // Built before PgAuthRepository, which revokes an account's tools and keys through them when it closes.
  const char* apiUrlEnv = std::getenv("WINDMILL_API_URL");
  std::string apiBaseUrl = apiUrlEnv ? apiUrlEnv : "http://localhost:8088";
  auto oauthRepo = std::make_shared<PgOAuthRepository>(pool);
  auto oauthService = std::make_shared<OAuthService>(*oauthRepo, *tokens, *systemClock);

  auto mcpKeyRepo = std::make_shared<PgMcpKeyRepository>(pool);
  auto mcpKeyService = std::make_shared<McpKeyService>(*mcpKeyRepo, *tokens, *systemClock);

  // Does this account hold anything. EVERY product must appear: one missing reports an account
  // empty that is not, and the link door then deletes real data.
  auto accountFootprint = std::make_shared<PgAccountFootprint>(
      pool, std::vector<OwnedTable>{
                {"trees", "owner_id"},                // roadmap
                {"node_progress", "user_id", true},
                {"tend_runs", "user_id"},
                {"reminder_subscription", "user_id"},
                {"reminder_week", "user_id"},
                {"journal_page", "user_id"},          // journal
                {"journal_page_revision", "user_id"},
                {"journal_nudge", "user_id"},
                {"journal_nudge_day", "user_id"},
                {"journal_span", "user_id"},
                {"journal_echo", "user_id"},
                {"journal_echo_dismissal", "user_id"},
                {"journal_echo_signal", "user_id"},
                {"journal_echo_offer_dismissal", "user_id"},
                {"journal_page_curation", "user_id"},
                {"gym_sessions", "user_id"},          // gym
                {"gym_sets", "user_id"},              // gym
                {"gym_set_revisions", "user_id"},
                {"gym_write_receipts", "user_id"},     // gym
                {"gym_routines", "user_id"},          // gym
                {"gym_proposals", "user_id"},         // gym
                {"gym_proposal_applies", "user_id"},
                {"gym_proposal_changes", "user_id"},  // gym
                {"gym_workout_proposals", "user_id"},
                {"gym_workout_proposal_applies", "user_id"},
                {"gym_session_shares", "user_id"},
                {"gym_log_shares", "user_id"},
                {"gym_correction_receipts", "user_id"},    // gym
                {"gym_ask_generations", "user_id"},
                {"gym_ask_attachments", "user_id"},
                {"gym_ask_deleted_threads", "user_id"},
                {"gym_routine_creations", "user_id"},
                {"gym_ask_threads", "user_id"},       // gym
                {"gym_ask_turns", "user_id"},         // gym
                {"gym_threads", "user_id"},           // gym
                {"gym_messages", "user_id"},          // gym
                {"gym_note_saves", "user_id"},
                {"gym_notes", "user_id"},             // gym
                {"gym_bodyweight", "user_id"},        // gym
                // created_by is null on the catalog seeds, so they match no account.
                {"gym_exercises", "created_by"},
                {"gym_exercise_names", "user_id"},    // gym
                {"gym_exercise_aliases", "user_id"},  // gym
                {"gym_preferences", "user_id"},
                {"org_members", "user_id"},
                {"feedback", "user_id"},
                {"account_entitlements", "account_id"},
                {"period_grants", "account_id"},     // a fold would close its paid grants in the AI service
                {"mcp_keys", "user_id"},              // platform
                {"oauth_grants", "user_id"},          // platform
                {"oauth_codes", "user_id"},
                {"oauth_tokens", "user_id"},
                {"sync_scopes", "owner"},             // the sync engine
                {"sync_replicas", "account"},         // the sync engine
                {"sync_requests", "account"},         // the sync engine
            });
  // The subscription service's internal doors (docs/foundation/subscriptions.md §5.2), which the feed follower below and
  // an erasure's unbind call. Off while neither variable is set; one without the other refuses to start.
  std::shared_ptr<subscriptions::SubscriptionServiceClient> subscriptionService;
  try {
    if (const auto address = subscriptions::ServiceAddress::from(std::getenv("SUBSCRIPTIONS_INTERNAL_URL"),
                                                                 std::getenv("SUBSCRIPTIONS_INTERNAL_TOKEN"))) {
      subscriptionService = std::make_shared<subscriptions::SubscriptionServiceClient>(*address);
      lifetime.watch(subscriptionService);
    }
  } catch (const std::invalid_argument& missing) {
    std::fprintf(stderr, "refusing to start: %s\n", missing.what());
    return 1;
  }
  // The AI service's grants door (docs/foundation/ai-service.md §6.5), which the grant sweep below calls for each paid
  // period. Off while neither variable is set; one without the other refuses to start.
  std::optional<AiGrantsAddress> aiGrantsAddress;
  try {
    aiGrantsAddress = AiGrantsAddress::from(std::getenv("AI_INTERNAL_URL"), std::getenv("AI_FUNDING_SECRET"));
  } catch (const std::invalid_argument& missing) {
    std::fprintf(stderr, "refusing to start: %s\n", missing.what());
    return 1;
  }
  // Every delete of a users row owes the service the unbind of everything the account held (§6.4): recorded by a trigger in
  // the deleting transaction whether or not the service is reached, then repeated until the service takes it, at once
  // after an erasure and every minute once the sweep starts below.
  auto owedUnbinds = std::make_shared<subscriptions::PgOwedUnbinds>(pool);
  std::shared_ptr<subscriptions::UnbindSweep> unbindSweep;
  if (subscriptionService) {
    unbindSweep = std::make_shared<subscriptions::UnbindSweep>(*owedUnbinds, *subscriptionService, *systemClock);
    lifetime.watch(unbindSweep, owedUnbinds, subscriptionService, systemClock);
  }

  // Erasing a closed account takes, beside the platform's own rows, every product row that no foreign
  // key to users cascades from. Gym and journal rows all cascade; roadmap's trees do not, and their
  // live rooms are retired once the erasure commits, so no reader is served one and no save brings
  // one back. Once an erasure commits, the unbind it owes the subscription service is tried at once.
  AccountErasure roadmapErasure = roadmapAccountErasure();
  roadmapErasure.committed = [registry](const std::vector<std::string>& trees) { registry->retireErased(trees); };
  AccountErasure subscriptionErasure = subscriptions::unbindOnErasure([unbindSweep] {
    if (unbindSweep) {
      unbindSweep->soon();
      return;
    }
    LOG_WARN << "subscriptions: an erased account's unbind is owed to the subscription service and waits, since the "
                "unbind sweep is off while SUBSCRIPTIONS_INTERNAL_URL and SUBSCRIPTIONS_INTERNAL_TOKEN are unset";
  });
  auto authRepo = std::make_shared<PgAuthRepository>(
      pool, accountFootprint, std::vector<AccountErasure>{roadmapErasure, subscriptionErasure}, oauthRepo, mcpKeyRepo);
  // The sessions live sync sockets hold: every session AuthService revokes closes its sockets at once.
  auto liveSessions = std::make_shared<LiveSessions>();
  auto authService = std::make_shared<AuthService>(*authRepo, *emailSender, *tokens, *systemClock, *accountFootprint,
                                                   *liveSessions, appBaseUrl);
  auto forkService = std::make_shared<ForkService>(*registry, *trees, *tokens, *systemClock);
  // Empty client id/secret leaves configured() false and the routes bounce to the app. The redirect
  // URI must be registered verbatim in the Google Cloud console.
  const char* googleClientId = std::getenv("GOOGLE_CLIENT_ID");
  const char* googleClientSecret = std::getenv("GOOGLE_CLIENT_SECRET");
  auto googleClient = std::make_shared<GoogleOAuthClient>(googleClientId ? googleClientId : "",
                                                          googleClientSecret ? googleClientSecret : "",
                                                          apiBaseUrl + "/v1/auth/google/callback");
  // Apple sign-in: dark until all four land — the bundle id the app ships, the team, the key id,
  // and the .p8 key itself as PEM.
  const char* appleClientId = std::getenv("APPLE_CLIENT_ID");
  const char* appleTeamId = std::getenv("APPLE_TEAM_ID");
  const char* appleKeyId = std::getenv("APPLE_KEY_ID");
  const char* applePrivateKey = std::getenv("APPLE_PRIVATE_KEY");
  auto appleClient = std::make_shared<AppleOAuthClient>(
      appleClientId ? appleClientId : "", appleTeamId ? appleTeamId : "", appleKeyId ? appleKeyId : "",
      applePrivateKey ? applePrivateKey : "");
  const char* appleNativeEnabledEnv = std::getenv("APPLE_NATIVE_ENABLED");
  auto appleNativeVerifier = std::make_shared<AppleIdentityTokenVerifier>(
      appleNativeEnabledEnv && std::string(appleNativeEnabledEnv) == "1", appleClientId ? appleClientId : "");
  lifetime.watch(googleClient);
  lifetime.watch(appleClient);
  lifetime.watch(appleNativeVerifier);
  // The origins allowed to send credentialed (cookie-bearing) requests. The app is always trusted;
  // WINDMILL_ALLOWED_ORIGINS adds more, comma-separated. Anything else gets no CORS grant.
  std::set<std::string> allowedOrigins;
  allowedOrigins.insert(appBaseUrl);
  if (const char* extra = std::getenv("WINDMILL_ALLOWED_ORIGINS")) {
    std::string list = extra;
    std::size_t start = 0;
    while (start <= list.size()) {
      std::size_t comma = list.find(',', start);
      std::string origin = list.substr(start, comma - start);
      while (!origin.empty() && (origin.front() == ' ' || origin.back() == ' ' || origin.back() == '/')) {
        if (origin.front() == ' ') origin.erase(0, 1);
        else origin.pop_back();
      }
      if (!origin.empty()) allowedOrigins.insert(origin);
      if (comma == std::string::npos) break;
      start = comma + 1;
    }
  }

  auto mcpKeyApi = std::make_shared<McpKeyApi>(authService, mcpKeyService);

  auto ogImages = std::make_shared<PgOgImageRepository>(pool);

  // Built before the share page, which advertises og:video only for a tree that carries one.
  auto ogVideos = std::make_shared<PgOgVideoRepository>(pool);

  // The share page reads the built index.html from here. A private or absent tree gets the shell
  // verbatim, so the two stay indistinguishable.
  const char* webRootEnv = std::getenv("WINDMILL_WEB_ROOT");

  // Rename goes through RoomRegistry so a live room's title stays coherent with the column. A removal takes the steps
  // that open the tree from the owner's other trees through NodeEdits, the path MCP deletes nodes by.
  auto nodeEdits = std::make_shared<NodeEdits>(*registry, *progressService, *bus, *systemClock);
  auto treeRegistry =
      std::make_shared<TreeRegistry>(*trees, *progress, *tokens, genesis, *registry, *nodeEdits, *systemClock);
  // The spend ledger the ceilings read back; the Amplitude mirror below is only the eyes.
  auto aiUsageRepo = std::make_shared<PgAiUsageRepository>(pool);
  const char* aiAllowanceFlag = std::getenv("AI_ALLOWANCES_ENABLED");
  const std::string aiAllowanceMode = aiAllowanceFlag ? aiAllowanceFlag : "false";
  if (aiAllowanceMode != "true" && aiAllowanceMode != "1" && aiAllowanceMode != "false" &&
      aiAllowanceMode != "0" && !aiAllowanceMode.empty())
    throw std::runtime_error("AI_ALLOWANCES_ENABLED must be true or false");
  AiBudgetLimits aiLimits;
  std::shared_ptr<PgAiBudgetRepository> aiBudgetRepo;
  std::shared_ptr<AiBudgetService> aiBudgets;
  if (aiAllowanceMode == "true" || aiAllowanceMode == "1") {
    const auto readUsd = [](const char* name, long long fallback) -> long long {
      const char* value = std::getenv(name);
      if (!value || !*value) return fallback;
      const auto parsed = parseAiUsd(value);
      if (!parsed) throw std::runtime_error(std::string("invalid USD configuration: ") + name);
      return *parsed;
    };
    aiLimits.anonymousLifetimeNanos = readUsd("AI_ANONYMOUS_LIFETIME_USD", aiLimits.anonymousLifetimeNanos);
    aiLimits.loggedInMonthlyNanos = readUsd("AI_LOGGED_IN_MONTHLY_USD", aiLimits.loggedInMonthlyNanos);
    aiLimits.paidPeriodNanos = readUsd("AI_ONE_PERIOD_USD", aiLimits.paidPeriodNanos);
    aiLimits.freeMonthlyNanos = readUsd("AI_FREE_MONTHLY_USD", aiLimits.freeMonthlyNanos);
    aiLimits.freeDailyNanos = readUsd("AI_FREE_DAILY_USD", aiLimits.freeDailyNanos);
    if (!aiLimits.valid()) throw std::runtime_error("invalid AI allowance configuration");
    aiBudgetRepo = std::make_shared<PgAiBudgetRepository>(pool);
    aiBudgets = std::make_shared<AiBudgetService>(*aiBudgetRepo, [aiLimits] { return aiLimits; },
                                                 [systemClock] { return systemClock->nowMs(); });
  }
  // One in-process trailing-hour ceiling over every vendor call; holds no database, so it still
  // bounds spend when Postgres is down.
  auto aiFuse = std::make_shared<AiFuse>(kHourlyFuseNanos);

  // Every paid feature gates through this one seam, which reads Windmill One from the backend's own copy of each
  // account's entitlement whether or not the follower below runs (docs/foundation/subscriptions.md §6.1). Each list is
  // comma-separated addresses: WINDMILL_OWNER_EMAILS hold Windmill One, and WINDMILL_SANDBOX_EMAILS's sandbox purchases
  // count (§6.2). Unset means nobody.
  auto entitlementCopy = std::make_shared<subscriptions::PgEntitlementCopy>(pool);
  const char* ownerEmailsEnv = std::getenv("WINDMILL_OWNER_EMAILS");
  const char* sandboxEmailsEnv = std::getenv("WINDMILL_SANDBOX_EMAILS");
  auto entitlements = std::make_shared<Entitlements>(
      *entitlementCopy, *systemClock, *aiUsageRepo,
      Allowlists{EmailList{ownerEmailsEnv ? ownerEmailsEnv : ""}, EmailList{sandboxEmailsEnv ? sandboxEmailsEnv : ""}},
      aiBudgets);

  // An empty SENTRY_DSN leaves a no-op client.
  auto serverErrors = std::make_shared<PgServerErrorRepository>(pool);
  const char* sentryDsn = std::getenv("SENTRY_DSN");
  const char* sentryEnv = std::getenv("SENTRY_ENVIRONMENT");
  const char* sentryRelease = std::getenv("SENTRY_RELEASE");
  auto sentry = std::make_shared<SentryClient>(sentryDsn ? sentryDsn : "",
                                               sentryEnv ? sentryEnv : "production",
                                               sentryRelease ? sentryRelease : "");

  reporter = sentry;
  auto& app = drogon::app();
  configureJsonReplies(app);
  installPrivacySafeExceptionHandler(app, [serverErrors, sentry](const std::exception& error,
      const drogon::HttpRequestPtr& request) {
    const std::string method = loggableField(request->getMethodString());
    const std::string path = request->matchedPathPattern().empty() ? "unmatched" :
        std::string(request->matchedPathPattern());
    const std::string message = "unexpected request exception; type=" + std::string(typeid(error).name());
    try { serverErrors->insert(method, path, 500, message); }
    catch (...) { LOG_ERROR << "server_errors insert dropped"; }
    if (!beginWriteRequest(request)) sentry->captureException(typeid(error).name(), method, path, message);
  }, true);

  // Every LOG_* line teed to Sentry, installed before anything else logs so a failure during the
  // rest of this composition is already on the wire. SENTRY_LOG_LEVEL (default info) is the volume.
  installLogTee(sentry, logLevelFromEnv(std::getenv("SENTRY_LOG_LEVEL")));
  installWriteReporter(sentry);

  // The paid line, which GET /v1/subscription offers (§5.3): SUBSCRIPTIONS_PURCHASABLE_STORES names the stores it is open
  // on, comma-separated. Unset closes it on every store. A name the backend does not know stays closed and is reported
  // once, never refusing to start: a typo in a variable must not take the whole backend down at the next deploy.
  const char* purchasableStoresEnv = std::getenv("SUBSCRIPTIONS_PURCHASABLE_STORES");
  const subscriptions::PaidLine paidLine{purchasableStoresEnv ? purchasableStoresEnv : "", aiLimits.paidPeriodNanos};
  if (paidLine.namesUnknownStore) {
    LOG_ERROR << "subscriptions: SUBSCRIPTIONS_PURCHASABLE_STORES names a store the paid line cannot open; it stays closed";
    sentry->report("config", "subscription.paid_line", "unknown_store");
  }

  std::shared_ptr<AiBudgetAlerts> aiBudgetAlerts;
  if (aiBudgets) {
    const char* alertEmailEnv = std::getenv("AI_ALLOWANCE_ALERT_EMAIL");
    const auto alertEmail = parseEmail(alertEmailEnv ? alertEmailEnv : "");
    if (!alertEmail || !entitlements->isOwner(alertEmail->value))
      throw std::runtime_error("AI_ALLOWANCE_ALERT_EMAIL must name a configured Windmill owner");
    if (!resendKey || !*resendKey)
      throw std::runtime_error("RESEND_API_KEY is required for AI allowance alerts");
    aiBudgetAlerts = std::make_shared<AiBudgetAlerts>(aiBudgets, emailSender, systemClock, *alertEmail);
    lifetime.watch(aiBudgetAlerts, aiBudgets, aiBudgetRepo, emailSender, resendClient, systemClock);
    aiBudgetAlerts->start();
    auto aiBudgetHoldSweep = std::make_shared<AiBudgetHoldSweep>(aiBudgets);
    lifetime.watch(aiBudgetHoldSweep, aiBudgets, aiBudgetRepo, systemClock);
    aiBudgetHoldSweep->start();
  }

  std::shared_ptr<AiCallBudget> aiCallBudget;
  if (aiBudgets) aiCallBudget = std::make_shared<AiCallBudget>(aiBudgets, *entitlements, *authRepo, *sentry);
  auto aiAllowanceApi = std::make_shared<AiAllowanceApi>(authService, entitlements, sentry);
  const char* installationModeEnv = std::getenv("AI_INSTALLATIONS_ENABLED");
  const std::string installationMode = installationModeEnv ? installationModeEnv : "false";
  if (installationMode != "true" && installationMode != "1" && installationMode != "false" && installationMode != "0" && !installationMode.empty())
    throw std::runtime_error("AI_INSTALLATIONS_ENABLED must be true or false");
  std::shared_ptr<PgAiInstallations> aiInstallationRepo;
  std::shared_ptr<AiInstallations> aiInstallations;
  const char* installationProxyEnv = std::getenv("AI_INSTALLATION_PROXY_MODE");
  const std::string installationProxyMode = installationProxyEnv ? installationProxyEnv : "direct";
  if (installationProxyMode != "direct" && installationProxyMode != "cloudflare")
    throw std::runtime_error("Invalid AI installation proxy mode");
  const AiInstallationProxy installationProxy = installationProxyMode == "cloudflare"
      ? AiInstallationProxy::Cloudflare : AiInstallationProxy::Direct;
  std::optional<std::string> installationNetworkKey;
  AiInstallationPolicy installationPolicy;
  if (installationMode == "true" || installationMode == "1") {
    if (!aiBudgets) throw std::runtime_error("AI installations require enabled AI allowances");
    const char* networkKey = std::getenv("AI_INSTALLATION_IP_HMAC_KEY");
    if (secureCookies && installationProxy != AiInstallationProxy::Cloudflare)
      throw std::runtime_error("HTTPS AI installations require Cloudflare proxy mode");
    const auto readLimit = [](const char* name, int fallback) {
      const char* value = std::getenv(name);
      if (!value || !*value) return fallback;
      const std::string text(value);
      if (text.size() > 5 || text.find_first_not_of("0123456789") != std::string::npos)
        throw std::runtime_error("Invalid AI installation rate limit");
      return std::stoi(text);
    };
    installationNetworkKey = networkKey ? networkKey : "";
    installationPolicy.issuesPerDay = readLimit("AI_INSTALLATION_ISSUES_PER_DAY", installationPolicy.issuesPerDay);
    installationPolicy.generationsPerHour = readLimit("AI_INSTALLATION_GENERATIONS_PER_HOUR", installationPolicy.generationsPerHour);
  }
  if (aiBudgets) {
    aiInstallationRepo = std::make_shared<PgAiInstallations>(pool);
    aiInstallations = std::make_shared<AiInstallations>(*aiInstallationRepo, aiBudgets, *tokens, *systemClock,
                                                       std::move(installationNetworkKey), installationPolicy);
    lifetime.watch(aiInstallations, aiInstallationRepo, aiBudgets, aiBudgetRepo, tokens, systemClock);
    aiInstallations->start();
  }
  auto aiInstallationApi = std::make_shared<AiInstallationApi>(aiInstallations, authService, entitlements, sentry, installationProxy);
  auto aiInstallationWorkers = std::make_shared<WorkerPool>("ai-installation-http", 2, 16,
                                                           std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
  lifetime.onStop([aiInstallationWorkers] { aiInstallationWorkers->stopAndJoin(); }, aiInstallationApi, authService,
                  aiInstallations, entitlements, sentry);

  // The backend's pass issuer, for the pass door (POST /v1/ai/passes) and for the backend's own background calls to the
  // AI service. Without AI_PASS_PRIVATE_SEED there is neither.
  std::shared_ptr<AiPasses> aiPasses;
  std::shared_ptr<AiPassApi> aiPassApi;
  std::shared_ptr<WorkerPool> aiPassWorkers;
  if (const char* seed = std::getenv("AI_PASS_PRIVATE_SEED"); seed && *seed) {
    const auto configured = [](const char* key, const char* fallback) {
      const char* value = std::getenv(key);
      return std::string(value && *value ? value : fallback);
    };
    const std::string environment = configured("AI_PASS_ENVIRONMENT", secureCookies ? "production" : "development");
    if (secureCookies && environment != "production") throw std::runtime_error("HTTPS AI passes require production environment");
    aiPasses = std::make_shared<AiPasses>(seed, configured("AI_PASS_KID", ""), environment,
                                          configured("AI_PASS_MIN_VERSIONS", ""));
    aiPassApi = std::make_shared<AiPassApi>(aiPasses, authService, aiInstallations, entitlements,
        std::make_shared<RateLimiter>(30.0 / 60.0, 30.0), *systemClock, allowedOrigins, installationProxy);
    aiPassWorkers = std::make_shared<WorkerPool>("ai-pass-http", 2, 16,
                                                 std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
    lifetime.onStop([aiPassWorkers] { aiPassWorkers->stopAndJoin(); }, aiPassApi, authService, aiInstallations,
                    entitlements, systemClock, sentry);
  }

  lifetime.onStop([] {}, aiCallBudget, aiBudgets, aiBudgetRepo, entitlements, authRepo, sentry);

  // Roadmap's scopes are served through the engine only where ROADMAP_ENGINE_ENABLED is "true"/"1". Production reads it
  // from the host's roadmap-engine.env, which holds ROADMAP_ENGINE_ENABLED=1 (roadmap-on-the-engine.md §8.1).
  const char* roadmapEngineEnv = std::getenv("ROADMAP_ENGINE_ENABLED");
  const std::string roadmapEngineFlag = roadmapEngineEnv ? roadmapEngineEnv : "";
  const bool roadmapEngine = roadmapEngineFlag == "true" || roadmapEngineFlag == "1";
  auto productsCatalog = sync::productCatalog(roadmapEngine ? sync::RoadmapServing::served : sync::RoadmapServing::withheld);
  // Where the engine serves roadmap, its read models (the activity, the progress, the share page, the gallery and
  // reminders' readiness) read its records (roadmap-on-the-engine.md §7); elsewhere the rooms and roadmap's own tables.
  std::shared_ptr<RoadmapRecords> roadmapRecords;
  std::shared_ptr<EngineReadModels> engineReads;
  if (roadmapEngine) {
    roadmapRecords = std::make_shared<PgRoadmapRecords>(pool);
    engineReads = std::make_shared<EngineReadModels>(*roadmapRecords, *oplog, *systemClock);
  }
#ifdef WM_SYNC_PROBE
  auto syncCatalog = std::make_shared<sync::SyncCatalog>(probe::registry());
  probe::PgProbe probeTables(probe::registry());
  probeTables.bindTo(*syncCatalog);
  syncCatalog->seal();
#else
  auto syncCatalog = productsCatalog;
#endif
  auto syncEngine = std::make_shared<SyncEngine>(syncCatalog, pool, *systemClock, *sentry, authRepo, kSyncWorkers, kSyncQueueCeiling);
  lifetime.watch(syncEngine, systemClock, sentry);

  // Every server write for a person goes through roadmap's door where the engine serves roadmap's scopes (Roadmap on the
  // sync engine §7): MCP's tools, tending, the fork and the fork at sign-up, beside the engine's own admissions on its
  // store and clock. Elsewhere they write through roadmap's rooms.
  const bool roadmapOnEngine = productsCatalog->serves("roadmap");
  auto roadmapDoor = std::make_shared<roadmap::RoadmapDoor>(*productsCatalog, syncEngine->store, *syncEngine->live,
                                                           syncEngine->serverClock, *systemClock, *sentry);
  lifetime.watch(roadmapDoor, syncEngine, systemClock, sentry);
  std::shared_ptr<TreeForks> forks = forkService;
  if (roadmapOnEngine) forks = std::make_shared<DoorForks>(*roadmapDoor, *tokens);
  auto forkSignup = std::make_shared<ForkSignup>(*forks);
  auto authApi = std::make_shared<AuthApi>(authService, forkSignup, secureCookies, *cookieScopes,
                                           googleClient, appBaseUrl, appleClient, appleNativeVerifier, allowedOrigins);

  // Accepted funnel events forward to Amplitude with the session-resolved user_id when
  // AMPLITUDE_API_KEY is set. AMPLITUDE_HOST overrides the region (api.eu.amplitude.com for EU).
  auto eventRepo = std::make_shared<PgEventRepository>(pool);
  const char* amplitudeKey = std::getenv("AMPLITUDE_API_KEY");
  const char* amplitudeHost = std::getenv("AMPLITUDE_HOST");
  auto amplitude = std::make_shared<AmplitudeClient>(
      amplitudeKey ? amplitudeKey : "",
      (amplitudeHost && *amplitudeHost) ? amplitudeHost : "api2.amplitude.com", sentry);  // set-but-empty → default
  // What every LLM adapter is handed: the ledger, written first, mirrored to Amplitude.
  lifetime.watch(amplitude, eventRepo);
  std::shared_ptr<UsageSink> aiSpendSink =
      std::make_shared<AmplitudeUsageSink>(aiUsageRepo, amplitude);

  auto eventsApi = std::make_shared<EventsApi>(eventRepo, authService, amplitude, sentry);

  // Server-origin events (such as subscription lifecycle events) stay in `events` with `forwarded_at IS NULL` until
  // Amplitude confirms delivery; this pass resends any that missed initial delivery using the exact same `insert_id`.
  std::shared_ptr<ServerEventResender> serverEventResender;
  if (amplitude->configured()) {
    serverEventResender = std::make_shared<ServerEventResender>(*eventRepo, *amplitude, *sentry);
    lifetime.watch(serverEventResender, eventRepo, amplitude, sentry);
    serverEventResender->start();
  } else {
    LOG_INFO << "events: server-event resending is off (AMPLITUDE_API_KEY unset)";
  }

  // The grant each paid period owes the AI service (docs/foundation/ai-service.md I-7): recorded in the page that states
  // the period and brought to the service's grants door by the grant sweep, which only reports what waits while it is off.
  auto periodGrants = std::make_shared<subscriptions::PgPeriodGrants>(pool);
  std::shared_ptr<AiGrantsClient> aiGrants;
  if (aiGrantsAddress) aiGrants = std::make_shared<AiGrantsClient>(*aiGrantsAddress);
  else
    LOG_INFO << "subscriptions: the AI service's grants door is off (AI_INTERNAL_URL and AI_FUNDING_SECRET unset), and "
                "each paid period's grant is recorded owed and waits until they are set";
  auto grantLock = std::make_shared<PgSweepMutex>(pool, "hashtext('subscription_grants')::bigint", "subscription grants");
  auto grantSweep = std::make_shared<subscriptions::GrantSweep>(*periodGrants, aiGrants.get(), *grantLock, *systemClock);
  lifetime.watch(grantSweep, periodGrants, aiGrants, grantLock, systemClock);
  grantSweep->start();
  auto grantRecorder =
      std::make_shared<subscriptions::GrantRecorder>(*periodGrants, *systemClock, [grantSweep] { grantSweep->soon(); });

  // The subscription service's feed, followed into the backend's own copy of every Windmill One entitlement
  // (docs/foundation/subscriptions.md §6.1), its lifecycle events recorded into the events store (§10), and the claim
  // door's forwarding (§5.3). Off while the service's address is unset.
  std::optional<subscriptions::ClaimForwarding> claimForwarding;
  if (subscriptionService) {
    // Paid periods fund the AI allowance (§6.3): a copy followed without the ledger would pass periods it never funds.
    if (!aiBudgets) {
      std::fprintf(stderr, "refusing to start: SUBSCRIPTIONS_INTERNAL_URL needs AI_ALLOWANCES_ENABLED=true\n");
      return 1;
    }
    auto lifecycleEvents = std::make_shared<subscriptions::PgLifecycleEvents>(*eventRepo, *amplitude);
    auto periodFunding = std::make_shared<subscriptions::PeriodFunding>(*aiBudgets, aiLimits.paidPeriodNanos);
    auto feedFollower = std::make_shared<subscriptions::FeedFollower>(
        *subscriptionService, *entitlementCopy,
        subscriptions::FurtherConsumers{.inPage = {*lifecycleEvents, *grantRecorder}, .beside = {*periodFunding}}, *sentry);
    lifetime.watch(feedFollower, subscriptionService, entitlementCopy, lifecycleEvents, eventRepo, amplitude, periodFunding,
                   aiBudgets, aiBudgetRepo, grantRecorder, periodGrants, sentry);
    feedFollower->start();
    unbindSweep->start();
    // A device's App Store claim, forwarded to the service and answered once the follower brings the copy to it (§5.3).
    // The queue holds at most one claim per account, the others waiting behind it in the door.
    auto claimWorkers = std::make_shared<WorkerPool>("subscription-claim", 4, 32,
                                                     std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
    lifetime.onStop([claimWorkers] { claimWorkers->stopAndJoin(); }, feedFollower, subscriptionService, entitlements, sentry);
    claimForwarding = subscriptions::ClaimForwarding{subscriptionService, feedFollower, claimWorkers};
  } else {
    LOG_INFO << "subscriptions: the feed follower is off (SUBSCRIPTIONS_INTERNAL_URL and SUBSCRIPTIONS_INTERNAL_TOKEN unset), "
                "and an erased account's unbind waits, owed, until they are set";
  }

  auto feedbackRepo = std::make_shared<PgFeedbackRepository>(pool);
  auto feedbackApi = std::make_shared<FeedbackApi>(feedbackRepo, authService);

  // The sweep that deletes rows nobody owns; no product table is reachable from it. 0 or less on
  // any window means keep forever.
  RetentionWindows retention;
  retention.eventDays = envDays("WINDMILL_EVENTS_RETENTION_DAYS", retention.eventDays);
  retention.feedbackDays = envDays("WINDMILL_FEEDBACK_RETENTION_DAYS", retention.feedbackDays);
  retention.serverErrorDays = envDays("WINDMILL_SERVER_ERROR_RETENTION_DAYS", retention.serverErrorDays);
  auto retentionStore = std::make_shared<PgRetentionStore>(pool);
  auto retentionLock = std::make_shared<PgSweepMutex>(pool, "hashtext('retention_sweep')::bigint",
                                                       "retention");
  auto retentionSweep =
      std::make_shared<RetentionSweep>(*retentionStore, *retentionLock, *systemClock, retention);
  lifetime.watch(retentionSweep, retentionStore, retentionLock, systemClock);
  retentionSweep->start();

  // The close's promise: an account 30 days past its close is erased with all it holds.
  auto closedAccountSweep = std::make_shared<ClosedAccountSweep>(*authService);
  lifetime.watch(closedAccountSweep, authService, authRepo, systemClock);
  closedAccountSweep->start();

  // MCP runs in this process, so agent edits go through the same RoomRegistry as REST and the
  // socket. Tokens are audience-bound to the MCP resource URL, which defaults to this host.
  const char* mcpPathEnv = std::getenv("WINDMILL_MCP_PATH");
  const std::string mcpPath = mcpPathEnv ? mcpPathEnv : "/mcp";
  const char* mcpUserEnv = std::getenv("WINDMILL_MCP_USER");
  const UserId mcpFallbackUser{std::string(mcpUserEnv ? mcpUserEnv : "dev")};
  const char* mcpPublicEnv = std::getenv("WINDMILL_MCP_PUBLIC_URL");
  const std::string mcpPublicUrl = mcpPublicEnv ? mcpPublicEnv : apiBaseUrl;
  const std::string mcpResource = mcpPublicUrl + mcpPath;
  const std::string mcpResourceMetadataUrl = mcpPublicUrl + "/.well-known/oauth-protected-resource";
  const char* mcpTokenEnv = std::getenv("WINDMILL_MCP_TOKEN");
  const std::string mcpToken = mcpTokenEnv ? mcpTokenEnv : "";  // shared bearer fallback for CI/agents
  const char* mcpOriginsEnv = std::getenv("WINDMILL_MCP_ALLOWED_ORIGINS");
  const std::set<std::string> mcpOrigins = parseOriginList(mcpOriginsEnv ? mcpOriginsEnv : "");

  std::shared_ptr<ToolHost> mcpTools;
  if (roadmapOnEngine) mcpTools = std::make_shared<RoadmapDoorTools>(*roadmapDoor, *tokens, *systemClock, appBaseUrl);
  else mcpTools = std::make_shared<RoadmapTools>(*registry, *progressService, *ownerProgress, *systemClock, *treeRegistry,
                                                 *nodeEdits, appBaseUrl);
  // Who may write a tree, for a tend: from the engine's tables where it serves roadmap, from the rooms otherwise.
  TendingService::AccessOf treeAccess = [registry](const TreeId& tree) { return registry->accessOf(tree); };
  if (roadmapOnEngine) treeAccess = [roadmapDoor](const TreeId& tree) { return roadmapDoor->accessOf(tree); };

  // Tending runs a server-side agent over the same tools MCP drives, on ANTHROPIC_API_KEY.
  // TENDING_ENABLED must be "true"/"1" AND the agent configured to arm it.
  const char* anthropicKey = std::getenv("ANTHROPIC_API_KEY");
  const char* tendingEnabledEnv = std::getenv("TENDING_ENABLED");
  const std::string tendingEnabledFlag = tendingEnabledEnv ? tendingEnabledEnv : "";
  auto tendRuns = std::make_shared<PgTendRunRepository>(pool);
  // Runs before the server accepts traffic, so every `running` row is orphaned and safe to fail.
  {
    WriteObservation observation("roadmap.tend.reap", "roadmap", "background");
    WriteContext context(observation);
    try {
      const int reaped = tendRuns->failOrphanedRuns();
      if (reaped == 0) observation.skip();
      else {
        observation.wrote();
        observation.finish();
        LOG_INFO << "tending: reaped " << reaped << " run(s) stranded by a restart";
      }
    } catch (const std::exception& error) {
      observation.fail(error);
      throw;
    } catch (...) {
      observation.failUnknown();
      throw;
    }
  }
  auto tendingAgent = std::make_shared<AnthropicAgent>(anthropicKey ? anthropicKey : "", sentry, aiFuse, aiSpendSink, aiCallBudget);
  lifetime.watch(tendingAgent);
  const bool tendingEnabled =
      (tendingEnabledFlag == "true" || tendingEnabledFlag == "1") && tendingAgent->configured();
  auto tendingService = std::make_shared<TendingService>(*tendRuns, *tendingAgent, *mcpTools, treeAccess,
                                                         *systemClock, *tokens, *entitlements,
                                                         tendingEnabled);
  lifetime.watch(tendingService, tendRuns, tendingAgent, mcpTools, systemClock, tokens, entitlements,
                 entitlementCopy, aiUsageRepo, registry, progressService, progress, treeRegistry, trees, bus);

  // Weekly reminders, on a dedicated thread — never a drogon request loop, which must not block on
  // libpqxx. Dark twice over: REMINDERS_ENABLED must say so AND the user be named in
  // REMINDERS_ALLOWLIST. Both gates are read at send time, so the ledger keeps recording.
  const char* remindersEnabledEnv = std::getenv("REMINDERS_ENABLED");
  const std::string remindersEnabledFlag = remindersEnabledEnv ? remindersEnabledEnv : "";
  const char* remindersAllowlistEnv = std::getenv("REMINDERS_ALLOWLIST");
  const char* remindersAdminEnv = std::getenv("REMINDERS_ADMIN_TOKEN");
  auto reminderRepo = std::make_shared<PgReminderRepository>(pool, roadmapEngine ? RoadmapEdits::engine : RoadmapEdits::trees);
  MailArming reminderArming(remindersEnabledFlag == "true" || remindersEnabledFlag == "1",
                            remindersAllowlistEnv ? remindersAllowlistEnv : "");
  auto reminderMail = std::make_shared<ResendReminderSender>(*resendClient);
  auto reminderSweep = std::make_shared<ReminderSweep>(*reminderRepo, *reminderMail, *tokens,
                                                       *systemClock, reminderArming, appBaseUrl, engineReads.get());
  lifetime.watch(reminderSweep, reminderRepo, reminderMail, tokens, systemClock, resendClient, engineReads, roadmapRecords);
  reminderSweep->start();

  // Built here because its tools are part of the MCP surface below, constructed once before the
  // server takes traffic. It takes appBaseUrl and NOT apiBaseUrl: a share is a link a human opens.
  auto gymLog = std::make_shared<gym::PgLogRepository>(pool);
  auto gymCatalog = std::make_shared<gym::PgCatalogRepository>(pool);
  auto gymProgram = std::make_shared<gym::PgProgramRepository>(pool);
  auto gymThreads = std::make_shared<gym::PgAskThreadRepository>(pool);
  auto gymPreferences = std::make_shared<gym::PgPreferencesRepository>(pool);
  auto gymNotes = std::make_shared<gym::PgNotesRepository>(pool);
  auto gymBodyweight = std::make_shared<gym::PgBodyweightRepository>(pool);
  auto gymDoor = std::make_shared<gym::GymDoor>(pool, *systemClock, *sentry, *gymLog, *gymProgram,
      *gymCatalog, productsCatalog, *syncEngine->live);
  auto gymTrainingService = std::make_shared<gym::TrainingService>(*gymLog, *systemClock, *tokens, *gymDoor);
  auto gymThreadService = std::make_shared<gym::ThreadService>(*gymThreads, *systemClock, *gymDoor);
  auto gymTools = std::make_shared<gym::GymTools>(*gymTrainingService, *gymDoor, *gymCatalog,
                                                  *gymProgram, *gymNotes,
                                                  *gymBodyweight, appBaseUrl);

  // AskService retains Stop/recovery without a vendor key; only new asks require configuration.
  auto gymAskAgent = std::make_shared<gym::AnthropicAsk>(anthropicKey ? anthropicKey : "", sentry, aiFuse, aiSpendSink,
      std::getenv("COACH_ANTHROPIC_BASE_URL") ? std::getenv("COACH_ANTHROPIC_BASE_URL") : kAnthropicBaseUrl, aiCallBudget,
      gym::coachMaxOutputTokens(std::getenv("COACH_MAX_OUTPUT_TOKENS")));
  auto gymAsk = std::make_shared<gym::AskService>(*gymTrainingService, *gymThreads, *systemClock, *gymAskAgent,
                                               *gymTools, *entitlements, sentry);
  lifetime.watch(gymAsk, gymTrainingService, gymThreads, systemClock, gymAskAgent, gymTools, entitlements,
                 entitlementCopy, aiUsageRepo, gymLog, gymProgram, gymCatalog, gymNotes, gymBodyweight, tokens, gymDoor, gymPreferences);

  // The words Coach's model reads parse here, and Ask's prompts with them, so a malformed contract
  // file stops the start rather than a turn.
  gym::coach::CoachWords::shipped();
  gym::coachSystemPrompt(gym::CoachRoutineRule::drafts);
  gym::coachSystemPrompt(gym::CoachRoutineRule::unavailable);

  // The phone Coach's turn wire shares Ask's key, endpoint, fuse, sink and budget; its routes are
  // mounted under the same condition as Ask's.
  const std::string coachBaseUrl = std::getenv("COACH_ANTHROPIC_BASE_URL") ? std::getenv("COACH_ANTHROPIC_BASE_URL") : kAnthropicBaseUrl;
  auto gymCoachModel = std::make_shared<gym::coach::AnthropicCoachModel>(anthropicKey ? anthropicKey : "", coachBaseUrl,
                                                                         sentry, aiFuse, aiSpendSink, aiCallBudget);
  auto gymTurns = std::make_shared<gym::coach::TurnService>(gymCoachModel, gym::coach::gymCatalogs(), *gymTools, *gymDoor,
                                                            *entitlements, aiInstallations, *systemClock,
                                                            gym::coachMaxOutputTokens(std::getenv("COACH_MAX_OUTPUT_TOKENS")), sentry);
  gymTurns->start();
  lifetime.onStop([gymTurns] { gymTurns->stop(); }, gymCoachModel, gymTools, gymDoor, entitlements, aiInstallations, systemClock,
                  sentry, aiFuse, aiSpendSink, aiCallBudget);

  std::shared_ptr<gym::OnboardingService> gymOnboarding;
  if (aiInstallations) {
    auto repository = std::make_shared<gym::PgOnboardingRepository>(pool);
    auto messages = std::make_shared<AnthropicClient>(anthropicKey ? anthropicKey : "",
        std::getenv("COACH_ANTHROPIC_BASE_URL") ? std::getenv("COACH_ANTHROPIC_BASE_URL") : kAnthropicBaseUrl);
    auto model = std::make_shared<gym::AnthropicOnboarding>(messages, aiCallBudget, aiSpendSink, sentry);
    gymOnboarding = std::make_shared<gym::OnboardingService>(repository, model, gymCatalog, aiInstallations,
                                                            *tokens, *systemClock, sentry);
    lifetime.watch(gymOnboarding, repository, model, messages, gymCatalog, aiInstallations, tokens, systemClock,
                   sentry, aiCallBudget, aiSpendSink);
    gymOnboarding->startRetention();
  }

  // Every product's module behind one host, filtered by the grant the credential carries. A
  // duplicate tool name across two products refuses to boot. Tending is deliberately NOT given this
  // host — it keeps *mcpTools directly, so an agent reading node text cannot reach another product.
  const std::vector<ToolModule> mcpModules{{*mcpTools, roadmapInstructions()},
                                           {*gymTools, gym::gymInstructions()}};
  auto mcpComposite = std::make_shared<CompositeToolHost>(mcpModules);

  // The shared bearer and the no-auth local door carry the account-wide grant.
  McpAuth mcpAuth{oauthService.get(), mcpResource,     mcpResourceMetadataUrl,   mcpToken,
                  mcpFallbackUser,    mcpKeyService.get(), ToolScope::everything()};
  auto mcpServer = std::make_shared<McpServer>(
      *mcpComposite, windmillServerInfo(*mcpComposite, sentryRelease ? sentryRelease : ""),
      roadmapResources());
  auto mcpEndpoint = std::make_shared<McpHttpEndpoint>(*mcpServer, mcpOrigins, mcpAuth);

  // After the composite, so `scopes_supported` is derived from the tool surface.
  auto oauthApi = std::make_shared<OAuthApi>(oauthService, authService, apiBaseUrl, appBaseUrl,
                                             "/#/oauth/authorize", supportedScopes(mcpComposite->products()));

  WriteRoutes routes(app, "platform");
  WriteRoutes mcpRoutes(app, "platform", "mcp");
  // The stop of the process (ProcessStop), in this order. At the signal every door stops taking writes: the registry's
  // one budget for every save still to run begins, the tree socket takes no frame and opens no connection (Collab asks
  // the registry), every tree socket is closed, so a tab keeps what it was not acked for the next server, and the
  // framework closes its listener and its connections and stops its loops, each once the request it is serving has
  // been answered. The rest follows as this function ends. When the budget passes with any of that still running —
  // a request, a worker, a join — the process stops waiting: it says what is lost as the rooms stand, writes out its
  // log and its failure reports within kExitFlushLimit, and ends. A request cut there was never answered.
  ProcessStop stop{RoomRegistry::kShutdownSaveBudget, {
      .closeDoors = [registry, bus] {
        registry->beginStopping();
        drogon::app().getLoop()->queueInLoop([bus] {
          bus->closeEvery();
          drogon::app().quit();
        });
      },
      .giveUp = [registry, &reporter] {
        LOG_WARN << "server_stop outcome=cut-at-deadline budget_ms=" << RoomRegistry::kShutdownSaveBudget.count();
        registry->reportLost();
        drainLogTee(kLogFlushLimit);
        reportsSentWithin(reporter, kReportsFlushLimit);
        std::_Exit(0);
      }}};
  // A claim still queued when the process is told to stop answers at once, so the framework is not held past its budget.
  if (claimForwarding) claimForwarding->stopping = [stopping = stop.stopping()] { return stopping->load(); };
  auto subscriptionApi = std::make_shared<subscriptions::SubscriptionApi>(authService, entitlements, paidLine, sentry,
                                                                          claimForwarding);
  // Ahead of every other advice. A request that reaches the server once it is stopping — on a connection the
  // framework has not closed yet, or read together with one still being served — is not served: it is answered a bare
  // 503, what an edge with no upstream answers, on a connection the framework is closing. Closing it here with no
  // answer would also drop the answer of a request ahead of it on that connection, which the framework sends together
  // with this one.
  app.registerSyncAdvice([stopping = stop.stopping()](const drogon::HttpRequestPtr&) -> drogon::HttpResponsePtr {
    if (!stopping->load()) return nullptr;
    const auto unavailable = drogon::HttpResponse::newHttpResponse();
    unavailable->setStatusCode(drogon::k503ServiceUnavailable);
    unavailable->setCloseConnection(true);
    return unavailable;
  });
  app.registerSyncAdvice([](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
    beginWriteRequest(req);
    return nullptr;
  });

  // Registered first, so it wraps everything registered after it.
  installAccessLog(app);

  // Allow-Credentials only ever rides an allow-listed Origin, never a reflected one.
  auto writeCors = [allowedOrigins](const drogon::HttpRequestPtr& req, const drogon::HttpResponsePtr& resp) {
    const std::string& origin = req->getHeader("origin");
    if (!origin.empty() && allowedOrigins.count(origin)) {
      resp->addHeader("Access-Control-Allow-Origin", origin);
      resp->addHeader("Access-Control-Allow-Credentials", "true");
    }
    resp->addHeader("Vary", "Origin");
  };

  // CORS preflight must be answered at the sync join point: it is ahead of Drogon's own OPTIONS
  // responder, and only that hook short-circuits on its return value — a pre-routing lambda of this
  // shape binds to the void(req) observer overload and its response is dropped.
  app.registerSyncAdvice([writeCors, mcpPath](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
    if (req->method() != drogon::Options) return nullptr;  // real requests are dressed on the way out
    if (req->path() == mcpPath) return nullptr;            // the MCP endpoint answers its own preflight
    auto resp = drogon::HttpResponse::newHttpResponse();
    resp->setStatusCode(drogon::k204NoContent);
    writeCors(req, resp);
    resp->addHeader("Access-Control-Allow-Methods", "GET, PUT, PATCH, POST, DELETE, OPTIONS");
    resp->addHeader("Access-Control-Allow-Headers", "content-type, authorization, sync-schema, x-windmill-installation");
    resp->addHeader("Access-Control-Max-Age", "600");
    return resp;
  });

  // Enforced at the sync join point so the 429 short-circuits. Keyed on the real visitor IP
  // (clientIp); internal traffic with no proxy header is never limited.
  auto apiLimiter = std::make_shared<RateLimiter>(25.0, 50.0);          // ~25 req/s/client, burst 50
  auto magicPerIp = std::make_shared<RateLimiter>(30.0 / 600.0, 30.0);  // ~30 links / 10 min / client
  auto magicGlobal = std::make_shared<RateLimiter>(0.5, 60.0);          // global email send ceiling
  auto codePerIp = std::make_shared<RateLimiter>(10.0 / 60.0, 10.0);    // ~10 code tries / min / client
  auto tendPerIp = std::make_shared<RateLimiter>(5.0 / 600.0, 3.0);   // ~5 runs / 10 min / client
  auto tendGlobal = std::make_shared<RateLimiter>(0.2, 8.0);          // global agent-spend ceiling
  auto claimPerIp = std::make_shared<RateLimiter>(20.0 / 60.0, 10.0);  // ~20 App Store claims / min / client
  app.registerSyncAdvice(
      [apiLimiter, magicPerIp, magicGlobal, codePerIp, tendPerIp,
       tendGlobal, claimPerIp, writeCors](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
        if (req->method() == drogon::Options) return nullptr;  // preflight already answered above
        if (retiredRoute(req)) return nullptr;
        const std::string ip = clientIp(req);
        if (ip.empty()) return nullptr;  // internal / health-check traffic
        // Per-IP before global, so a hammering client never drains the shared ceiling. Drogon routes
        // case-insensitively while path() preserves casing, so compare lowercased or /V1/Auth/Magic-Link
        // walks past the send ceilings.
        std::string path = req->path();
        std::transform(path.begin(), path.end(), path.begin(),
                       [](unsigned char c) { return std::tolower(c); });
        // The vendor webhook verifies an HMAC first and bursts from a small egress pool onto one bucket
        // here: a 429 burns a retry.
        if (path == "/v1/resend/webhook") return nullptr;
        bool ok = apiLimiter->allow(ip);
        if (ok && path == "/v1/auth/magic-link")
          ok = magicPerIp->allow(ip) && magicGlobal->allow("global");
        if (ok && path == "/v1/auth/verify-code") ok = codePerIp->allow(ip);
        // Only the POST that starts a run carries the agent cost; the GET catch-up is a plain read.
        if (ok && path.rfind("/v1/trees/", 0) == 0 && path.size() >= 5 &&
            path.compare(path.size() - 5, 5, "/tend") == 0)
          ok = tendPerIp->allow(ip) && tendGlobal->allow("global");
        // Each claim waits on the service and the follower, so one address cannot keep every account's waiting.
        if (ok && path == "/v1/subscription/app-store/claims") ok = claimPerIp->allow(ip);
        if (ok) return nullptr;
        Json::Value body(Json::objectValue);
        body["error"] = "rate limited";
        body["code"] = "rate_limited";
        auto resp = drogon::HttpResponse::newHttpJsonResponse(body);
        resp->setStatusCode(drogon::k429TooManyRequests);
        writeCors(req, resp);  // short-circuits post-handling, so dress the 429 for CORS here
        finishWriteRequest(req, resp);
        return resp;
      });

  app.registerPostHandlingAdvice(
      [writeCors, mcpPath](const drogon::HttpRequestPtr& req, const drogon::HttpResponsePtr& resp) {
        if (req->path() == mcpPath) return;  // MCP responses carry their own origin policy (below)
        writeCors(req, resp);
      });

  app.registerPreSendingAdvice([](const drogon::HttpRequestPtr& request, const drogon::HttpResponsePtr& response) {
    applyWriteResponsePolicy(request, response);
  });

  // Token auth, not cookies, so no Allow-Credentials.
  app.registerPostHandlingAdvice(
      [mcpOrigins, mcpPath](const drogon::HttpRequestPtr& req, const drogon::HttpResponsePtr& resp) {
        if (req->path() != mcpPath) return;
        const std::string origin = req->getHeader("Origin");
        if (origin.empty()) return;
        if (!mcpOrigins.count("*") && !mcpOrigins.count(origin)) return;
        resp->addHeader("Access-Control-Allow-Origin", mcpOrigins.count("*") ? "*" : origin);
        resp->addHeader("Access-Control-Expose-Headers", "Mcp-Session-Id");
        resp->addHeader("Vary", "Origin");
      });

  routes.registerHandler(
      "/v1/auth/magic-link",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->requestLink(req, std::move(cb));
      },
      {drogon::Post});
  routes.registerHandler(
      "/v1/auth/verify",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->verify(req, std::move(cb));
      },
      {drogon::Post});
  routes.registerHandler(
      "/v1/auth/verify-code",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->verifyCode(req, std::move(cb));
      },
      {drogon::Post});
  if (aiPassApi) {
    routes.registerWriteHandler("ai.pass.sign", "/v1/ai/passes",
        [aiPassApi, aiPassWorkers](const drogon::HttpRequestPtr& request, HttpCallback&& reply) {
          auto callback = std::make_shared<HttpCallback>(std::move(reply));
          if (aiPassWorkers->post([aiPassApi, request, callback] {
            observeHttpWork(request, [&] { aiPassApi->sign(request, std::move(*callback)); });
          })) return;
          const auto response = error(drogon::k503ServiceUnavailable, "AI access is busy.", "unavailable");
          (*callback)(response);
        }, {drogon::Post}, kAiPassRoutePolicy);
  }
  const auto installationHandler = [aiInstallationApi, aiInstallationWorkers](auto action) {
    return [aiInstallationApi, aiInstallationWorkers, action](const drogon::HttpRequestPtr& request, HttpCallback&& reply) {
      auto callback = std::make_shared<HttpCallback>(std::move(reply));
      if (aiInstallationWorkers->post([aiInstallationApi, request, callback, action] {
        observeHttpWork(request, [&] { ((*aiInstallationApi).*action)(request, std::move(*callback)); });
      })) return;
      const auto response = error(drogon::k503ServiceUnavailable, "Anonymous AI access is busy.", "unavailable");
      response->addHeader("Cache-Control", "no-store");
      (*callback)(response);
    };
  };
  routes.registerWriteHandler("ai.installation.issue", "/v1/ai/installations",
      installationHandler(&AiInstallationApi::issue), {drogon::Post});
  routes.registerHandler("/v1/ai/installations/current", installationHandler(&AiInstallationApi::current), {drogon::Get});
  routes.registerWriteHandler("ai.installation.bind", "/v1/ai/installations/bind",
      installationHandler(&AiInstallationApi::bind), {drogon::Post});
  routes.registerHandler(
      "/v1/ai/allowance",
      [aiAllowanceApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        aiAllowanceApi->get(req, std::move(cb));
      }, {drogon::Get});

  routes.registerHandler(
      "/v1/subscription",
      [subscriptionApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        subscriptionApi->get(req, std::move(cb));
      },
      {drogon::Get});
  routes.registerWriteHandler(
      "subscription.claim", "/v1/subscription/app-store/claims",
      [subscriptionApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        subscriptionApi->claimAppStore(req, std::move(cb));
      },
      {drogon::Post});

  // Redirects, not fetches, so no CORS.
  routes.registerWriteHandler("auth.google.start",
      "/v1/auth/google/start",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->googleStart(req, std::move(cb));
      },
      {drogon::Get});
  routes.registerWriteHandler("auth.google.callback",
      "/v1/auth/google/callback",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->googleCallback(req, std::move(cb));
      },
      {drogon::Get});
  // Called while already signed in, this attaches the door instead of resolving an account.
  routes.registerHandler(
      "/v1/auth/apple",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->apple(req, std::move(cb)); },
      {drogon::Post});
  if (appleNativeVerifier->configured()) {
    routes.registerHandler(
        "/v1/auth/apple/native",
        [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->appleNative(req, std::move(cb)); },
        {drogon::Post});
  }
  routes.registerHandler(
      "/v1/auth/apple/create",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->appleCreate(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      "/v1/me/sign-in-methods/apple",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->removeApple(req, std::move(cb)); },
      {drogon::Delete});
  // Folds this (empty) account into the one the magic link names.
  routes.registerHandler(
      "/v1/auth/link",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->link(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      "/v1/auth/logout",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        authApi->logout(req, std::move(cb));
      },
      {drogon::Post});
  routes.registerHandler(
      "/v1/me",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->me(req, std::move(cb)); },
      {drogon::Get});

  routes.registerHandler(
      "/v1/me",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->patchMe(req, std::move(cb)); },
      {drogon::Patch});
  routes.registerHandler(
      "/v1/me",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->deleteMe(req, std::move(cb)); },
      {drogon::Delete});
  routes.registerHandler(
      "/v1/sessions",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->listSessions(req, std::move(cb)); },
      {drogon::Get});
  routes.registerWriteHandler("auth.account.closure.read", "/v1/account-deletion/result",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->deletionResult(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      "/v1/sessions",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { authApi->signOutEverywhere(req, std::move(cb)); },
      {drogon::Delete});
  routes.registerHandler(
      "/v1/sessions/{id}",
      [authApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb, const std::string& id) {
        authApi->revokeSession(req, std::move(cb), id);
      },
      {drogon::Delete});

  // Mint returns the secret once; list is metadata only.
  routes.registerHandler(
      "/v1/mcp-keys",
      [mcpKeyApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { mcpKeyApi->createKey(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      "/v1/mcp-keys",
      [mcpKeyApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { mcpKeyApi->listKeys(req, std::move(cb)); },
      {drogon::Get});
  routes.registerHandler(
      "/v1/mcp-keys/{id}",
      [mcpKeyApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb, const std::string& id) {
        mcpKeyApi->revokeKey(req, std::move(cb), id);
      },
      {drogon::Delete});

  // The bare RFC 8414 URL plus the shapes MCP clients probe before it (the path-aware variant and
  // openid-configuration, with and without the path). Each must answer JSON, or a client that tries
  // one first gets the SPA's index.html through Caddy and reads it as "no authorization support".
  for (const char* asMetadataPath : {"/.well-known/oauth-authorization-server",
                                     "/.well-known/oauth-authorization-server/mcp",
                                     "/.well-known/openid-configuration",
                                     "/.well-known/openid-configuration/mcp"}) {
    routes.registerHandler(
        asMetadataPath,
        [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->metadata(req, std::move(cb)); },
        {drogon::Get});
  }
  routes.registerHandler(
      "/oauth/register",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->registerClient(req, std::move(cb)); },
      {drogon::Post});
  routes.registerWriteHandler("oauth.authorize",
      "/oauth/authorize",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->authorize(req, std::move(cb)); },
      {drogon::Get});
  routes.registerHandler(
      "/oauth/token",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->token(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      "/v1/oauth/client",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->clientInfo(req, std::move(cb)); },
      {drogon::Get});
  routes.registerHandler(
      "/v1/oauth/decision",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->decision(req, std::move(cb)); },
      {drogon::Post});

  // Separate from the session list above, so pulling a tool never signs a device out.
  routes.registerHandler(
      "/v1/oauth/grants",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->listGrants(req, std::move(cb)); },
      {drogon::Get});
  routes.registerHandler(
      "/v1/oauth/grants/{clientId}",
      [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb, const std::string& clientId) {
        oauthApi->disconnectGrant(req, std::move(cb), clientId);
      },
      {drogon::Delete});

  routes.registerHandler(
      "/v1/events",
      [eventsApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { eventsApi->ingest(req, std::move(cb)); },
      {drogon::Post});

  // Anonymous allowed.
  routes.registerHandler(
      "/v1/feedback",
      [feedbackApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { feedbackApi->submit(req, std::move(cb)); },
      {drogon::Post});

  // Its own preflight, advertising the MCP headers the generic one skips.
  mcpRoutes.registerWriteHandler("mcp.transport",
      mcpPath,
      [mcpEndpoint](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { mcpEndpoint->handlePost(req, std::move(cb)); },
      {drogon::Post});
  routes.registerHandler(
      mcpPath,
      [mcpEndpoint](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { mcpEndpoint->handleGet(req, std::move(cb)); },
      {drogon::Get});
  mcpRoutes.registerWriteHandler("mcp.session.delete",
      mcpPath,
      [mcpEndpoint](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { mcpEndpoint->handleDelete(req, std::move(cb)); },
      {drogon::Delete});
  routes.registerHandler(
      mcpPath,
      [](const drogon::HttpRequestPtr&, HttpCallback&& cb) {
        auto resp = drogon::HttpResponse::newHttpResponse();
        resp->setStatusCode(drogon::k204NoContent);
        resp->addHeader("Access-Control-Allow-Methods", "POST, GET, DELETE, OPTIONS");
        resp->addHeader("Access-Control-Allow-Headers",
                        "content-type, mcp-session-id, mcp-protocol-version, authorization");
        resp->addHeader("Access-Control-Max-Age", "86400");
        cb(resp);
      },
      {drogon::Options});

  // RFC 9728. Public, unauthenticated. Served at both the bare URL the 401 challenge points at and
  // the path-aware variant §3.1 derives, which is the one MCP 2025-06-18 clients probe first.
  auto protectedResourceMetadata = [mcpResource, apiBaseUrl](const drogon::HttpRequestPtr&, HttpCallback&& cb) {
    Json::Value metadata(Json::objectValue);
    metadata["resource"] = mcpResource;
    Json::Value servers(Json::arrayValue);
    servers.append(apiBaseUrl);
    metadata["authorization_servers"] = servers;
    Json::Value methods(Json::arrayValue);
    methods.append("header");
    metadata["bearer_methods_supported"] = methods;
    cb(drogon::HttpResponse::newHttpJsonResponse(metadata));
  };
  routes.registerHandler("/.well-known/oauth-protected-resource", protectedResourceMetadata, {drogon::Get});
  routes.registerHandler("/.well-known/oauth-protected-resource/mcp", protectedResourceMetadata, {drogon::Get});

  RoadmapDeps roadmapDeps{
      .registry = registry, .trees = trees, .progressService = progressService, .ownerProgress = ownerProgress,
      .oplog = oplog, .bus = bus, .presence = presence,
      .authService = authService, .forkService = forks, .treeRegistry = treeRegistry,
      .ogImages = ogImages, .ogVideos = ogVideos, .webRoot = webRootEnv ? webRootEnv : "", .appBaseUrl = appBaseUrl,
      .tendingService = tendingService, .reminderSweep = reminderSweep, .reminderRepo = reminderRepo,
      .tokens = tokens, .clock = systemClock,
      .remindersAdminToken = remindersAdminEnv ? remindersAdminEnv : "",
      .engineReads = engineReads, .allowedOrigins = allowedOrigins};
  lifetime.onStop([] { stopCollab(); }, registry, oplog, bus, progressService, ownerProgress, progress, authService,
                  presence, systemClock, authRepo, emailSender, resendClient, tokens, oauthService, oauthRepo,
                  accountFootprint, liveSessions, engineReads, roadmapRecords);
  registerRoutes(app, roadmapDeps);

  auto journalPages = std::make_shared<PgJournalRepository>(pool);
  // JOURNAL_NUDGE_ENABLED must say so AND the user be named in JOURNAL_NUDGE_ALLOWLIST before any
  // mail leaves; both gates are read at send time.
  const char* journalNudgeEnabledEnv = std::getenv("JOURNAL_NUDGE_ENABLED");
  const std::string journalNudgeEnabledFlag = journalNudgeEnabledEnv ? journalNudgeEnabledEnv : "";
  const char* journalNudgeAllowlistEnv = std::getenv("JOURNAL_NUDGE_ALLOWLIST");
  const char* journalNudgeAdminEnv = std::getenv("JOURNAL_NUDGE_ADMIN_TOKEN");
  auto journalNudges = std::make_shared<PgNudgeRepository>(pool);
  MailArming journalNudgeArming(journalNudgeEnabledFlag == "true" || journalNudgeEnabledFlag == "1",
                                journalNudgeAllowlistEnv ? journalNudgeAllowlistEnv : "");
  auto journalNudgeMail = std::make_shared<ResendNudgeSender>(*resendClient);
  auto journalNudgeSweep = std::make_shared<NudgeSweep>(*journalNudges, *journalNudgeMail, *tokens,
                                                        *systemClock, journalNudgeArming, appBaseUrl);
  lifetime.watch(journalNudgeSweep, journalNudges, journalNudgeMail, tokens, systemClock, resendClient);
  journalNudgeSweep->start();
  // Any boundary unwired makes an echo pass a no-op: NullEmbedder and NullCurator answer
  // configured() false. No vector reaches a client: the browser embeds page bodies on the device.
  const char* embedderUrlEnv = std::getenv("JOURNAL_EMBEDDER_URL");
  std::shared_ptr<Embedder> journalEmbedder;
  if (embedderUrlEnv && *embedderUrlEnv) {
    auto transport = std::make_shared<HttpEmbedder>(embedderUrlEnv);
    lifetime.watch(transport);
    journalEmbedder = transport;
  } else
    journalEmbedder = std::make_shared<NullEmbedder>();

  // Echoes' two model calls go to the AI service's text door (AI_SERVICE_URL) as each writer's background work, under a
  // pass the backend signs for the writer's account (docs/foundation/echoes-on-ai-service.md). Without the pass signer
  // or the address, the line-and-sentence rule cuts the page and no curator is configured, so no echo pass runs.
  const char* aiServiceUrlEnv = std::getenv("AI_SERVICE_URL");
  std::shared_ptr<Curator> journalCurator = std::make_shared<NullCurator>();
  std::shared_ptr<Segmenter> journalSegmenter = std::make_shared<RuleSegmenter>();
  if (aiPasses && aiServiceUrlEnv && *aiServiceUrlEnv) {
    auto aiService = std::make_shared<AiServiceClient>(aiServiceUrlEnv, aiPasses, *systemClock, *sentry);
    journalCurator = std::make_shared<AiServiceCurator>(aiService);
    journalSegmenter = std::make_shared<AiServiceSegmenter>(aiService);
  }
  auto journalSpans = std::make_shared<PgEchoRepository>(pool);
  // The live path, the repair pass and the read layer must all hold this one object, or one of them
  // reads a staler copy.
  auto journalEchoes = std::make_shared<WarmEchoRepository>(*journalSpans, *systemClock);
  const char* journalEchoAdminEnv = std::getenv("JOURNAL_ECHO_ADMIN_TOKEN");
  auto journalEchoSweep = std::make_shared<EchoSweep>(*journalEchoes, *journalSegmenter, *journalEmbedder,
                                                      *journalCurator, *systemClock, SelectionRules{}, SweepBudget{});
  lifetime.watch(journalEchoSweep, journalEchoes, journalSpans, journalSegmenter, journalEmbedder, journalCurator,
                 systemClock, sentry);
  journalEchoSweep->start();
  // Derives on its own thread, never a drogon request thread: a curator call is seconds long.
  auto journalEchoDerivations =
      std::make_shared<EchoDerivations>(*journalEchoSweep, *systemClock, LiveDerivationRules{});
  lifetime.watch(journalEchoDerivations, journalEchoSweep, systemClock);
  journalEchoDerivations->start();
  syncEngine->watcher = journalEchoDerivations;
  syncEngine->changes.target = std::make_shared<journal::engine::JournalFeed>(
      *journalEchoDerivations, *syncEngine->live);
  // Writes nothing; holds the same corpus, embedder and curator the live path does.
  auto journalEchoExplainer = std::make_shared<EchoExplainer>(
      *journalEchoes, *journalSegmenter, *journalEmbedder, *journalCurator, *journalPages);
  lifetime.watch(journalEchoExplainer, journalEchoes, journalSegmenter, journalEmbedder, journalCurator,
                 journalPages, systemClock, sentry);
  // Without OPENAI_API_KEY the transcriber is null and the endpoint answers 503. OPENAI_BASE_URL points it at another
  // origin speaking the same protocol, a local stub in tests.
  const char* openaiKeyEnv = std::getenv("OPENAI_API_KEY");
  const char* openaiBaseUrlEnv = std::getenv("OPENAI_BASE_URL");
  std::shared_ptr<Transcriber> journalTranscriber;
  if (openaiKeyEnv && *openaiKeyEnv) {
    auto transport = std::make_shared<OpenAiTranscriber>(openaiKeyEnv, "gpt-transcribe", aiFuse, aiSpendSink,
        aiCallBudget, openaiBaseUrlEnv && *openaiBaseUrlEnv ? openaiBaseUrlEnv : kOpenAiBaseUrl);
    lifetime.watch(transport);
    journalTranscriber = transport;
  } else journalTranscriber = std::make_shared<NullTranscriber>();
  journal::JournalDeps journalDeps{.pages = journalPages, .authService = authService,
                                   .nudges = journalNudges, .nudgeSweep = journalNudgeSweep,
                                   .tokens = tokens, .clock = systemClock,
                                   .nudgeAdminToken = journalNudgeAdminEnv ? journalNudgeAdminEnv : "",
                                   .echoes = journalEchoes, .echoSweep = journalEchoSweep,
                                   .echoExplainer = journalEchoExplainer,
                                   .echoAdminToken = journalEchoAdminEnv ? journalEchoAdminEnv : "",
                                   .transcriber = journalTranscriber, .entitlements = entitlements};
  journal::registerRoutes(app, journalDeps);

  gym::GymDeps gymDeps{.trainingService = gymTrainingService,
                       .door = gymDoor,
                       .catalog = gymCatalog,
                       .program = gymProgram,
                       .threadService = gymThreadService,
                       .notes = gymNotes,
                       .preferences = gymPreferences,
                       .bodyweight = gymBodyweight,
                       .authService = authService,
                       .askService = gymAsk,
                       .appBaseUrl = appBaseUrl,
                       .onShutdown = [&lifetime](std::function<void()> stop) { lifetime.onStop(std::move(stop)); },
                       .onboarding = gymOnboarding, .installations = aiInstallationApi, .turns = gymTurns, .failures = sentry};
  gym::registerRoutes(app, gymDeps);

  const auto& syncRegistry = syncCatalog->registry();
  const std::string syncEpoch = [&] {
    const auto txn = syncEngine->store.begin(sync::TxnMode::snapshot);
    return syncEngine->store.epoch(*txn);
  }();
  sync::registerSyncRoutes(app, std::make_shared<sync::SyncApi>(sync::SyncDeps{.service = syncEngine->service,
                                                                             .auth = authService,
                                                                             .workers = syncEngine->workers,
                                                                             .clock = syncEngine->physicalClock,
                                                                             .minSchema = syncRegistry.minVersion(),
                                                                             .epoch = syncEpoch,
                                                                             .limits = syncEngine->limits}));
  sync::installSyncSocket(sync::SyncSocketDeps{.live = syncEngine->live,
                                             .workers = syncEngine->workers,
                                             .auth = authService,
                                             .sessions = liveSessions,
                                             .clock = syncEngine->physicalClock,
                                             .allowedOrigins = allowedOrigins,
                                             .minSchema = syncRegistry.minVersion(),
                                             .epoch = syncEpoch});
#ifdef WM_SYNC_PROBE
  probe::registerDevRoutes(app, std::make_shared<probe::DevApi>(*authService, *authRepo, *tokens, *systemClock, syncEngine->store));
#endif

  // EVERY product that sends mail must appear in this list, or it keeps mailing an address the
  // provider has already called dead. An empty secret refuses every delivery (Svix retries): set
  // the secret FIRST, then register the endpoint in Resend, or every genuine delivery burns a retry.
  const char* resendWebhookSecretEnv = std::getenv("RESEND_WEBHOOK_SECRET");
  auto resendWebhookApi = std::make_shared<ResendWebhookApi>(
      std::vector<MailStream>{{"roadmap reminder", reminderRepo}, {"journal nudge", journalNudges}},
      systemClock, resendWebhookSecretEnv ? resendWebhookSecretEnv : "");
  routes.registerHandler(
      "/v1/resend/webhook",
      [resendWebhookApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
        resendWebhookApi->webhook(req, std::move(cb));
      },
      {drogon::Post});

  const char* portEnv = std::getenv("PORT");
  int port = portEnv ? std::atoi(portEnv) : 8080;
  LOG_INFO << "windmill-backend listening on :" << port;
  // Backstop cap; a posted document can be large. Above it Drogon answers a bare 413 before any handler runs,
  // which engine.md §9.1 allows a transport: it sits above PUSH_MAX_BYTES and PULL_MAX_BYTES.
  app.setClientMaxBodySize(8 * 1024 * 1024);
  app.setClientMaxMemoryBodySize(2 * 1024 * 1024);
  // The framework holds one inbound limit for every socket and drops the connection of a larger message with no word
  // to the handler. The tree socket's frames set it; the sync live channel's messages are far smaller.
  app.setClientMaxWebSocketMessageSize(kMaxSocketMessageBytes);
  app.setMaxConnectionNum(20000);                    // global socket ceiling (all arrive via Caddy)
  // A connection waiting on its reply is idle to the framework, and is dropped with the reply at this limit (ReplyWait.h).
  app.setIdleConnectionTimeout(kIdleConnectionLimit);
  const char* listenHostEnv = std::getenv("WINDMILL_HOST");
  const std::string listenHost = listenHostEnv && *listenHostEnv ? listenHostEnv : "0.0.0.0";
  app.addListener(listenHost, port);
  // The framework's handlers call into the stop and own nothing of ours: they are taken away as the loops return, so
  // nothing of this function lives in the framework once it has gone, and a signal after that changes nothing.
  app.setTermSignalHandler([&stop] { stop.signalled(); });
  app.setIntSignalHandler([&stop] { stop.signalled(); });
  app.setThreadNum(ioThreads).run();
  app.setTermSignalHandler([] {});
  app.setIntSignalHandler([] {});
  // The rest of the stop in order, inside the deadline's watch: the registry's last tries and its count of what was
  // lost among it. The watch ends as the stops do, before the log and the reports are written out, so a stop is cut
  // only while the log still takes its line.
  lifetime.stop([&stop] { stop.finished(); });
  return 0;
}

int main() {
  using namespace wm;
  // libcurl's process-wide state, set up once before any thread can start a transfer (AnthropicStream, AiServiceClient):
  // the libcurl the image carries does not set it up safely from two threads at once.
  if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) {
    std::fprintf(stderr, "refusing to start: libcurl could not be initialised\n");
    return 1;
  }
  std::shared_ptr<SentryClient> reporter;
  int code = 1;
  bool reportsSent = true;
  {
    // The log and then the reports are written out within ProcessStop::kExitFlushLimit, however the process ends.
    ObservabilityLifetime lifetime([&reporter, &reportsSent] {
      stopLogTee(kLogFlushLimit);
      installWriteReporter({});
      reportsSent = reportsSentWithin(reporter, kReportsFlushLimit);
    });
    WriteContext context(writeRequestId());
    try {
      code = runServer(lifetime, reporter);
    } catch (const std::exception& error) {
      WriteObservation observation("server.lifecycle", "platform", "background");
      observation.fail(error);
    } catch (...) {
      WriteObservation observation("server.lifecycle", "platform", "background");
      observation.failUnknown();
    }
  }
  // Reports that could not be sent in time are left with the thread still waiting for them: the process ends here,
  // destroying nothing under it.
  if (!reportsSent) std::_Exit(code);
  return code;
}
