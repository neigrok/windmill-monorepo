#include "platform/adapters/amplitude/AmplitudeClient.h"
#include "platform/adapters/clock/SystemClock.h"
#include "platform/adapters/oidc/AppleOAuthClient.h"
#include "platform/adapters/oidc/GoogleOAuthClient.h"
#include "platform/adapters/postgres/PgAccountFootprint.h"
#include "platform/ai_consent/AiConsentApi.h"
#include "platform/ai_consent/PgAiConsent.h"
#include "platform/ai_installations/AiInstallationApi.h"
#include "platform/ai_passes/AiPassApi.h"
#include "platform/ai_passes/SignServerPass.h"
#include "platform/ai_service/AiGrantsClient.h"
#include "platform/ai_installations/PgAiInstallations.h"
#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "platform/adapters/email/ResendClient.h"
#include "platform/adapters/email/ResendEmailSender.h"
#include "platform/adapters/http/AccessLog.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/application/WriteObservation.h"
#include "platform/adapters/sentry/LogTee.h"
#include "platform/adapters/sentry/SentryClient.h"
#include "platform/adapters/http/AuthApi.h"
#include "platform/adapters/http/EventsApi.h"
#include "platform/adapters/http/FeedbackApi.h"
#include "platform/adapters/http/InternalDoors.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/application/ProcessStop.h"
#include "platform/adapters/http/McpKeyApi.h"
#include "platform/adapters/http/OAuthApi.h"
#include "platform/adapters/http/RateLimiter.h"
#include "platform/adapters/http/ReplyWait.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgEventRepository.h"
#include "platform/adapters/postgres/PgFeedbackRepository.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "platform/adapters/postgres/PgOAuthRepository.h"
#include "platform/adapters/postgres/PgOwedAppleRevokes.h"
#include "platform/adapters/postgres/PgRetentionStore.h"
#include "platform/adapters/postgres/PgServerErrorRepository.h"
#include "platform/adapters/postgres/PgSweepMutex.h"
#include "platform/adapters/postgres/PgPool.h"
#include "platform/application/AuthService.h"
#include "platform/application/Entitlements.h"
#include "platform/application/CredentialResolution.h"
#include "platform/application/McpKeyService.h"
#include "platform/application/OAuthService.h"
#include "platform/application/AppleRevokeSweep.h"
#include "platform/application/ClosedAccountSweep.h"
#include "platform/application/RetentionSweep.h"
#include "platform/application/ServerEventResender.h"
#include "platform/application/ObservabilityLifetime.h"
#include "platform/application/WorkerPool.h"
#include "platform/infra/AppOrigin.h"
#include "platform/product_services/CallAttempts.h"
#include "platform/product_services/CallSweep.h"
#include "platform/product_services/PgOwedCalls.h"
#include "platform/product_services/PgServiceOwing.h"
#include "platform/product_services/RoadmapSignupFork.h"
#include "platform/product_services/ServiceDoorsClient.h"
#include "platform/product_services/ServiceSettings.h"
#include "platform/subscriptions/FeedFollower.h"
#include "platform/subscriptions/GrantRecorder.h"
#include "platform/subscriptions/GrantSweep.h"
#include "platform/subscriptions/PgEntitlementCopy.h"
#include "platform/subscriptions/PgLifecycleEvents.h"
#include "platform/subscriptions/PgOwedUnbinds.h"
#include "platform/subscriptions/PgPeriodGrants.h"
#include "platform/subscriptions/SubscriptionApi.h"
#include "platform/subscriptions/SubscriptionServiceClient.h"
#include "platform/subscriptions/UnbindSweep.h"

#include <curl/curl.h>
#include <drogon/drogon.h>

#include <algorithm>
#include <future>
#include <cstdio>
#include <cctype>
#include <cstdlib>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <vector>

namespace {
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

  // Also sizes the database pool.
  const unsigned int ioThreads = std::max(4u, std::thread::hardware_concurrency());

  const char* url = std::getenv("DATABASE_URL");
  std::string connString = url ? url : "postgresql://localhost/windmill";
  auto pool = std::make_shared<PgPool>(
      connString, std::min(PgPool::kMaxConnections, ioThreads + PgPool::kReservedConnections));

  // The session rides in an HttpOnly cookie whose Secure flag and scopes follow the deployment: the live Domain, and
  // every Domain it was set in before (AUTH.md).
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

  // The product services this backend works with (roadmap-service.md §8.5, gym-service.md §8.4, journal-service.md §8.4).
  // With a service's INTERNAL_URL and INTERNAL_SECRET set, every session, key and grant that ends is marked and its
  // revocation owed to it, each new account's name, rename and end are owed to it, and a link asks it for the account's
  // footprint; roadmap is owed the plant of a fork a sign-in followed too, and journal each answer about Echoes. Off while
  // neither is set for any: nothing is owed and every credential goes at once. One without the other refuses to start, and
  // so do two equal secrets. Which one of the two `owing` is, is decided here once.
  product_services::ServiceSettings serviceSettings;
  try {
    std::vector<product_services::ServiceVariables> variables;
    for (const ProductService service : kProductServices)
      variables.push_back({service, std::getenv(productServiceSetting(service, "INTERNAL_URL").c_str()),
                           std::getenv(productServiceSetting(service, "INTERNAL_SECRET").c_str()),
                           std::getenv(productServiceSetting(service, "PLATFORM_SECRET").c_str())});
    serviceSettings = product_services::ServiceSettings::from(variables);
  } catch (const std::invalid_argument& malformed) {
    std::fprintf(stderr, "refusing to start: %s\n", malformed.what());
    return 1;
  }
  std::map<ProductService, std::shared_ptr<product_services::ServiceDoorsClient>> serviceDoors;
  std::vector<std::shared_ptr<ServiceFootprint>> serviceFootprints;
  for (const auto& [service, address] : serviceSettings.addresses) {
    serviceDoors[service] = std::make_shared<product_services::ServiceDoorsClient>(service, address);
    serviceFootprints.push_back(serviceDoors[service]);
  }
  std::shared_ptr<product_services::PgOwedCalls> owedCalls;
  std::shared_ptr<ServiceOwing> owing = std::make_shared<OwingNothing>();
  if (!serviceDoors.empty()) {
    owedCalls = std::make_shared<product_services::PgOwedCalls>(pool, serviceSettings.called());
    owing = std::make_shared<product_services::PgServiceOwing>(owedCalls);
  }

  // Built before PgAuthRepository, which revokes an account's tools and keys through them when it closes.
  const char* apiUrlEnv = std::getenv("WINDMILL_API_URL");
  std::string apiBaseUrl = apiUrlEnv ? apiUrlEnv : "http://localhost:8088";
  auto oauthRepo = std::make_shared<PgOAuthRepository>(pool, owing);
  auto oauthService = std::make_shared<OAuthService>(*oauthRepo, *tokens, *systemClock);

  auto mcpKeyRepo = std::make_shared<PgMcpKeyRepository>(pool, owing);
  auto mcpKeyService = std::make_shared<McpKeyService>(*mcpKeyRepo, *tokens, *systemClock);

  // Does this account hold anything. Every table of the platform's own that a link would lose must appear: one missing
  // reports an account empty that is not, and the link door then deletes real data. Every product service configured is
  // asked for its product.
  auto accountFootprint = std::make_shared<PgAccountFootprint>(
      pool, std::vector<OwnedTable>{
                {"feedback", "user_id"},
                {"account_entitlements", "account_id"},
                {"period_grants", "account_id"},  // a fold would close its paid grants in the AI service
                {"mcp_keys", "user_id"},
                {"oauth_grants", "user_id"},
                {"oauth_codes", "user_id"},
                {"oauth_tokens", "user_id"},
            },
      serviceFootprints);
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
  // The public listener's port, and the internal listener the product services call the platform on (roadmap-service.md
  // §8.5): off while no service's PLATFORM_SECRET is set, which a set WINDMILL_INTERNAL_ADDRESS refuses. Its host is
  // resolved here, once, to the address it binds.
  const char* portEnv = std::getenv("PORT");
  const int port = portEnv ? std::atoi(portEnv) : 8080;
  std::optional<InternalListener> internalListener;
  try {
    internalListener = InternalListener::from(std::getenv("WINDMILL_INTERNAL_ADDRESS"), serviceSettings.platformSecrets,
                                              port);
  } catch (const std::invalid_argument& malformed) {
    std::fprintf(stderr, "refusing to start: %s\n", malformed.what());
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

  // Sign in with Apple (AUTH.md): the code door and Apple's tokens wait for the Sign in with Apple key, set whole — the
  // team, the key id and the .p8 key — and the tokens for the seal key too. A key set but malformed refuses to start.
  const auto setting = [](const char* name) {
    const char* value = std::getenv(name);
    return std::string(value ? value : "");
  };
  AppleSettings appleSettings{setting("APPLE_CLIENT_ID"), setting("APPLE_TEAM_ID"), setting("APPLE_KEY_ID"),
                              setting("APPLE_PRIVATE_KEY"), setting("APPLE_TOKEN_SEAL_KEY")};
  std::shared_ptr<AppleOAuthClient> appleClient;
  try {
    appleClient = AppleOAuthClient::configure(appleSettings);
  } catch (const std::invalid_argument& malformed) {
    std::fprintf(stderr, "refusing to start: %s\n", malformed.what());
    return 1;
  }
  lifetime.watch(appleClient);
  // With both keys, a sign-in that brings an authorization code keeps Apple's refresh token sealed beside its door, and
  // every door deleted while holding one owes Apple its revoke: recorded by a trigger in the deleting transaction, tried
  // once an erasure commits and every minute until Apple takes it. Without them a revoke owed from before waits.
  std::shared_ptr<AppleRevokeSweep> appleRevokeSweep;
  if (appleClient->keepsTokens()) {
    auto owedAppleRevokes = std::make_shared<PgOwedAppleRevokes>(pool);
    appleRevokeSweep = std::make_shared<AppleRevokeSweep>(*owedAppleRevokes, *appleClient, *systemClock);
    lifetime.watch(appleRevokeSweep, owedAppleRevokes, appleClient, systemClock);
  }

  // Once an erasure commits, the unbind it owes the subscription service and the revoke it owes Apple are tried at once.
  const auto tryOwedEnds = [unbindSweep, appleRevokeSweep] {
    if (appleRevokeSweep) appleRevokeSweep->soon();
    if (unbindSweep) {
      unbindSweep->soon();
      return;
    }
    LOG_WARN << "subscriptions: an erased account's unbind is owed to the subscription service and waits, since the "
                "unbind sweep is off while SUBSCRIPTIONS_INTERNAL_URL and SUBSCRIPTIONS_INTERNAL_TOKEN are unset";
  };
  // WINDMILL_OWNER_EMAILS, comma-separated addresses, hold Windmill One; unset means nobody.
  const EmailList owners{setting("WINDMILL_OWNER_EMAILS")};
  // The account a store's reviewer signs in to (AUTH.md, The reviewer's account): nobody's while both are unset. One alone,
  // a malformed one or an owner's address refuses to start, so a code that never changes opens no account that matters.
  const std::string reviewerEmail = setting("WINDMILL_REVIEWER_EMAIL");
  const std::string reviewerCode = setting("WINDMILL_REVIEWER_CODE");
  const std::optional<ReviewerSignIn> reviewer = ReviewerSignIn::parse(reviewerEmail, reviewerCode);
  const bool reviewerIsSet = !reviewerEmail.empty() || !reviewerCode.empty();
  if (reviewerIsSet && (!reviewer || owners.contains(reviewer->email.value))) {
    std::fprintf(stderr, "refusing to start: WINDMILL_REVIEWER_EMAIL must be an address no owner holds and "
                         "WINDMILL_REVIEWER_CODE its six digits, both set or neither\n");
    return 1;
  }
  auto authRepo =
      std::make_shared<PgAuthRepository>(pool, accountFootprint, tryOwedEnds, oauthRepo, mcpKeyRepo, owing);
  auto authService = std::make_shared<AuthService>(*authRepo, *emailSender, *tokens, *systemClock, *accountFootprint,
                                                   appBaseUrl, reviewer);
  // Empty client id/secret leaves configured() false and the routes bounce to the app. The redirect
  // URI must be registered verbatim in the Google Cloud console.
  const char* googleClientId = std::getenv("GOOGLE_CLIENT_ID");
  const char* googleClientSecret = std::getenv("GOOGLE_CLIENT_SECRET");
  auto googleClient = std::make_shared<GoogleOAuthClient>(googleClientId ? googleClientId : "",
                                                          googleClientSecret ? googleClientSecret : "",
                                                          apiBaseUrl + "/v1/auth/google/callback");
  // The native identity-token door: the bundle id the app ships and its flag.
  const char* appleNativeEnabledEnv = std::getenv("APPLE_NATIVE_ENABLED");
  auto appleNativeVerifier = std::make_shared<AppleIdentityTokenVerifier>(
      appleNativeEnabledEnv && std::string(appleNativeEnabledEnv) == "1", appleSettings.clientId, appleSettings.origin);
  lifetime.watch(googleClient);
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

  // Every paid feature gates through this one seam, which reads Windmill One from the backend's own copy of each
  // account's entitlement whether or not the follower below runs (docs/foundation/subscriptions.md §6.1).
  auto entitlementCopy = std::make_shared<subscriptions::PgEntitlementCopy>(pool);
  auto entitlements = std::make_shared<Entitlements>(*entitlementCopy, *systemClock, owners);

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
    const std::string path = matchedRoute(request);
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
  const subscriptions::PaidLine paidLine{purchasableStoresEnv ? purchasableStoresEnv : ""};
  if (paidLine.namesUnknownStore) {
    LOG_ERROR << "subscriptions: SUBSCRIPTIONS_PURCHASABLE_STORES names a store the paid line cannot open; it stays closed";
    sentry->report("config", "subscription.paid_line", "unknown_store");
  }

  const char* installationModeEnv = std::getenv("AI_INSTALLATIONS_ENABLED");
  const std::string installationMode = installationModeEnv ? installationModeEnv : "false";
  if (installationMode != "true" && installationMode != "1" && installationMode != "false" && installationMode != "0" && !installationMode.empty())
    throw std::runtime_error("AI_INSTALLATIONS_ENABLED must be true or false");
  const char* installationProxyEnv = std::getenv("AI_INSTALLATION_PROXY_MODE");
  const std::string installationProxyMode = installationProxyEnv ? installationProxyEnv : "direct";
  if (installationProxyMode != "direct" && installationProxyMode != "cloudflare")
    throw std::runtime_error("Invalid AI installation proxy mode");
  const AiInstallationProxy installationProxy = installationProxyMode == "cloudflare"
      ? AiInstallationProxy::Cloudflare : AiInstallationProxy::Direct;
  std::optional<std::string> installationNetworkKey;
  AiInstallationPolicy installationPolicy;
  if (installationMode == "true" || installationMode == "1") {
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
  auto aiInstallationRepo = std::make_shared<PgAiInstallations>(pool);
  auto aiInstallations = std::make_shared<AiInstallations>(*aiInstallationRepo, *tokens, *systemClock,
                                                           std::move(installationNetworkKey), installationPolicy);
  lifetime.watch(aiInstallations, aiInstallationRepo, tokens, systemClock);
  aiInstallations->start();
  auto aiInstallationApi = std::make_shared<AiInstallationApi>(aiInstallations, authService, sentry, installationProxy);
  auto aiInstallationWorkers = std::make_shared<WorkerPool>("ai-installation-http", 2, 16,
                                                           std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
  lifetime.onStop([aiInstallationWorkers] { aiInstallationWorkers->stopAndJoin(); }, aiInstallationApi, authService,
                  aiInstallations, sentry);

  // The backend's pass issuer, for the pass door (POST /v1/ai/passes) and for the passes a product service asks of the
  // internal doors. Without AI_PASS_PRIVATE_SEED there is neither.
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

  // Each account's answers about the AI services, one about Echoes owed to the journal service with the answer itself.
  auto aiConsent = std::make_shared<PgAiConsent>(pool, owing);
  auto aiConsentAnswering = std::make_shared<AnswerAiFeature>(*aiConsent, *systemClock);
  auto aiConsentApi = std::make_shared<AiConsentApi>(authService, aiConsent, aiConsentAnswering);

  // Calls owed to the product services, each service's on a sweep of its own, and a fork sign-up's steps, off every IO
  // thread, stopped at the signal in order. A sign-up's fork is the roadmap service's to describe and plant; without the
  // service there is none.
  std::shared_ptr<SignupFork> signupFork;
  std::vector<std::shared_ptr<product_services::CallSweep>> callSweeps;
  std::map<ProductService, std::shared_ptr<product_services::CallAttempts>> callAttempts;
  for (const auto& [service, doors] : serviceDoors) {
    callAttempts[service] =
        std::make_shared<product_services::CallAttempts>(*owedCalls, *doors, *authRepo, *systemClock);
    callSweeps.push_back(
        std::make_shared<product_services::CallSweep>(service, *owedCalls, *callAttempts[service], *systemClock));
  }
  std::vector<std::shared_ptr<WorkerPool>> forkWorkers;
  if (serviceDoors.contains(ProductService::roadmap)) {
    // Descriptions have workers of their own, so a fork link's mail never waits behind a plant's 5 s.
    auto descriptionWorkers = std::make_shared<WorkerPool>(
        "fork-descriptions", 4, 4, std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
    auto plantWorkers = std::make_shared<WorkerPool>("sign-in-plants", 4, 16,
                                                     std::make_shared<FailureWindow>(*sentry, "worker_pool.saturated"));
    forkWorkers = {descriptionWorkers, plantWorkers};
    signupFork = std::make_shared<product_services::RoadmapSignupFork>(
        *callAttempts[ProductService::roadmap], *serviceDoors[ProductService::roadmap], *descriptionWorkers,
        *plantWorkers, *drogon::app().getLoop(), std::chrono::milliseconds{product_services::OwedCall::kPlantDeadlineMs});
  }
  const std::function<void()> stopServiceCalls = [callSweeps, serviceDoors, forkWorkers] {
    for (const auto& sweep : callSweeps) sweep->close();
    for (const auto& workers : forkWorkers) workers->close();

    for (const auto& [service, doors] : serviceDoors) doors->stop();

    for (const auto& sweep : callSweeps) sweep->stop();
    for (const auto& workers : forkWorkers) workers->stopAndJoin();
  };
  if (!serviceDoors.empty())
    lifetime.onStop([stopServiceCalls, callAttempts] { stopServiceCalls(); }, signupFork, owedCalls, authRepo,
                    systemClock, sentry);
  auto authApi = std::make_shared<AuthApi>(authService, signupFork, secureCookies, *cookieScopes,
                                           googleClient, appBaseUrl, appleClient, appleNativeVerifier, allowedOrigins);

  // Accepted funnel events forward to Amplitude with the session-resolved user_id when
  // AMPLITUDE_API_KEY is set. AMPLITUDE_HOST overrides the region (api.eu.amplitude.com for EU).
  auto eventRepo = std::make_shared<PgEventRepository>(pool);
  const char* amplitudeKey = std::getenv("AMPLITUDE_API_KEY");
  const char* amplitudeHost = std::getenv("AMPLITUDE_HOST");
  auto amplitude = std::make_shared<AmplitudeClient>(
      amplitudeKey ? amplitudeKey : "",
      (amplitudeHost && *amplitudeHost) ? amplitudeHost : "api2.amplitude.com", sentry);  // set-but-empty → default
  lifetime.watch(amplitude, eventRepo);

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
    auto lifecycleEvents = std::make_shared<subscriptions::PgLifecycleEvents>(*eventRepo, *amplitude);
    auto feedFollower = std::make_shared<subscriptions::FeedFollower>(
        *subscriptionService, *entitlementCopy,
        std::vector<std::reference_wrapper<subscriptions::FeedEntryConsumer>>{*lifecycleEvents, *grantRecorder}, *sentry);
    lifetime.watch(feedFollower, subscriptionService, entitlementCopy, lifecycleEvents, eventRepo, amplitude, grantRecorder,
                   periodGrants, sentry);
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
  for (const auto& sweep : callSweeps) sweep->start();
  if (callSweeps.empty()) {
    LOG_INFO << "product services: off (no <SERVICE>_INTERNAL_URL and <SERVICE>_INTERNAL_SECRET set): every credential "
                "ends at once, nothing is owed, and a call owed from before waits until they are set";
  }
  if (appleRevokeSweep) {
    appleRevokeSweep->start();
  } else {
    const auto flag = [](const std::string& value) { return value.empty() ? "unset" : "set"; };
    LOG_INFO << "apple tokens: kept=no client_id=" << flag(appleSettings.clientId)
             << " sign_in_key=" << flag(appleSettings.teamId) << " seal_key=" << flag(appleSettings.tokenSealKey);
  }

  // The products an agent reaches over MCP, each at its own service: a credential bound to one is resolved for that
  // service alone, and the scopes this authorization server grants are theirs. Journal has none.
  const std::map<ProductService, std::string> mcpPaths{{ProductService::roadmap, "/roadmap/mcp"},
                                                       {ProductService::gym, "/gym/mcp"}};
  std::map<ProductService, std::string> mcpResources;
  for (const auto& [service, path] : mcpPaths) mcpResources.emplace(service, apiBaseUrl + path);
  auto oauthApi = std::make_shared<OAuthApi>(oauthService, authService, apiBaseUrl, appBaseUrl,
                                             "/#/oauth/authorize", mcpResources);

  WriteRoutes routes(app, "platform");
  // The stop of the process (ProcessStop), in this order. At the signal the product services' calls end while the
  // loops still run: a sign-in waiting on its plant is answered plain, and a fork link waiting on its description goes on to
  // its link and its plain mail. The mail is lost if Resend's loop stops before it leaves, and the answer if the mail
  // answers after the loops stop. Then every door stops taking writes: the framework closes its listener and its
  // connections and stops its loops, each once the request it is serving has been answered.
  // The rest follows as this function ends. When the budget passes with any of that still running — a request, a worker,
  // a join — the process stops waiting: it writes out its log and its failure reports within kExitFlushLimit, and ends.
  // A request cut there was never answered.
  ProcessStop stop{ProcessStop::kStopBudget, {
      .closeDoors = [&stopServiceCalls] {
        stopServiceCalls();
        drogon::app().getLoop()->queueInLoop([] { drogon::app().quit(); });
      },
      .giveUp = [&reporter] {
        LOG_WARN << "server_stop outcome=cut-at-deadline budget_ms=" << ProcessStop::kStopBudget.count();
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
  // Next, so each listener serves its own paths alone, and a door's request without its secret is answered before any
  // other advice reads it or a write's observation begins (roadmap-service.md §8.5). A service serves its MCP resource's
  // metadata itself: the authorization server binds a token to it as to any resource a client names, and resolution
  // answers a service only the tokens bound to its own.
  if (internalListener) {
    auto credentialResolution = std::make_shared<CredentialResolution>(*authService, *mcpKeyService, *oauthService,
                                                                       entitlements, mcpResources);
    auto serverPasses = aiPasses ? std::make_shared<SignServerPass>(*authRepo, *aiConsent, *aiPasses, *systemClock)
                                 : nullptr;
    registerInternalDoors(app, *internalListener,
                          std::make_shared<InternalDoorsApi>(credentialResolution, authService, serverPasses));
    lifetime.onStop([] {}, aiPasses, aiConsent, entitlements);
  }
  app.registerSyncAdvice([](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
    beginWriteRequest(req);
    return nullptr;
  });

  // The route is copied at pre-handling, which drogon runs after routing, before any handler or post-handling reader.
  keepMatchedRoutes(app);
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
  app.registerSyncAdvice([writeCors](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
    if (req->method() != drogon::Options) return nullptr;  // real requests are dressed on the way out
    auto resp = drogon::HttpResponse::newHttpResponse();
    resp->setStatusCode(drogon::k204NoContent);
    writeCors(req, resp);
    resp->addHeader("Access-Control-Allow-Methods", "GET, PUT, PATCH, POST, DELETE, OPTIONS");
    resp->addHeader("Access-Control-Allow-Headers", "content-type, authorization, x-windmill-installation");
    resp->addHeader("Access-Control-Max-Age", "600");
    return resp;
  });

  // Enforced at the sync join point so the 429 short-circuits. Keyed on the real visitor IP
  // (clientIp); internal traffic with no proxy header is never limited.
  auto apiLimiter = std::make_shared<RateLimiter>(25.0, 50.0);          // ~25 req/s/client, burst 50
  auto magicPerIp = std::make_shared<RateLimiter>(30.0 / 600.0, 30.0);  // ~30 links / 10 min / client
  auto magicGlobal = std::make_shared<RateLimiter>(0.5, 60.0);          // global email send ceiling
  auto codePerIp = std::make_shared<RateLimiter>(10.0 / 60.0, 10.0);    // ~10 code tries / min / client
  auto claimPerIp = std::make_shared<RateLimiter>(20.0 / 60.0, 10.0);  // ~20 App Store claims / min / client
  app.registerSyncAdvice(
      [apiLimiter, magicPerIp, magicGlobal, codePerIp, claimPerIp,
       writeCors](const drogon::HttpRequestPtr& req) -> drogon::HttpResponsePtr {
        if (req->method() == drogon::Options) return nullptr;  // preflight already answered above
        const std::string ip = clientIp(req);
        if (ip.empty()) return nullptr;  // internal / health-check traffic
        // Per-IP before global, so a hammering client never drains the shared ceiling. Drogon routes
        // case-insensitively while path() preserves casing, so compare lowercased or /V1/Auth/Magic-Link
        // walks past the send ceilings.
        std::string path = req->path();
        std::transform(path.begin(), path.end(), path.begin(),
                       [](unsigned char c) { return std::tolower(c); });
        bool ok = apiLimiter->allow(ip);
        if (ok && path == "/v1/auth/magic-link")
          ok = magicPerIp->allow(ip) && magicGlobal->allow("global");
        if (ok && path == "/v1/auth/verify-code") ok = codePerIp->allow(ip);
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
      [writeCors](const drogon::HttpRequestPtr& req, const drogon::HttpResponsePtr& resp) { writeCors(req, resp); });

  app.registerPreSendingAdvice([](const drogon::HttpRequestPtr& request, const drogon::HttpResponsePtr& response) {
    applyWriteResponsePolicy(request, response);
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

  // The bare RFC 8414 URL plus the shapes MCP clients probe before it (openid-configuration, and either with the path of
  // the MCP server they are pointed at). Each must answer JSON, or a client that tries one first reads another answer as
  // "no authorization support".
  std::vector<std::string> discoverySuffixes{""};
  for (const auto& [service, path] : mcpPaths) discoverySuffixes.push_back(path);
  for (const std::string document : {"/.well-known/oauth-authorization-server", "/.well-known/openid-configuration"})
    for (const std::string& suffix : discoverySuffixes)
      routes.registerHandler(
          document + suffix,
          [oauthApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { oauthApi->metadata(req, std::move(cb)); },
          {drogon::Get});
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

  routes.registerHandler(
      "/v1/me/ai-services",
      [aiConsentApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { aiConsentApi->get(req, std::move(cb)); },
      {drogon::Get});
  routes.registerWriteHandler(
      "ai.consent.answer", "/v1/me/ai-services/{feature}",
      [aiConsentApi](const drogon::HttpRequestPtr& req, HttpCallback&& cb, const std::string& feature) {
        aiConsentApi->put(req, std::move(cb), feature);
      },
      {drogon::Put});

  lifetime.onStop([] {}, authService, systemClock, authRepo, emailSender, resendClient, tokens, oauthService, oauthRepo,
                  accountFootprint);

  LOG_INFO << "windmill-backend listening on :" << port;
  // Backstop cap: above it Drogon answers a bare 413 before any handler runs.
  app.setClientMaxBodySize(8 * 1024 * 1024);
  app.setClientMaxMemoryBodySize(2 * 1024 * 1024);
  app.setMaxConnectionNum(20000);                    // global socket ceiling (all arrive via Caddy)
  // A connection waiting on its reply is idle to the framework, and is dropped with the reply at this limit (ReplyWait.h).
  app.setIdleConnectionTimeout(kIdleConnectionLimit);
  const char* listenHostEnv = std::getenv("WINDMILL_HOST");
  const std::string listenHost = listenHostEnv && *listenHostEnv ? listenHostEnv : "0.0.0.0";
  app.addListener(listenHost, port);
  if (internalListener) {
    LOG_INFO << "windmill-backend internal doors listening on " << internalListener->host() << " :"
             << internalListener->port();
    app.addListener(internalListener->host(), internalListener->port());
  }
  // The framework's handlers call into the stop and own nothing of ours: they are taken away as the loops return, so
  // nothing of this function lives in the framework once it has gone, and a signal after that changes nothing.
  app.setTermSignalHandler([&stop] { stop.signalled(); });
  app.setIntSignalHandler([&stop] { stop.signalled(); });
  app.setThreadNum(ioThreads).run();
  app.setTermSignalHandler([] {});
  app.setIntSignalHandler([] {});
  // The rest of the stop in order, inside the deadline's watch. The watch ends as the stops do, before the log and the
  // reports are written out, so a stop is cut only while the log still takes its line.
  lifetime.stop([&stop] { stop.finished(); });
  return 0;
}

int main() {
  using namespace wm;
  // libcurl's process-wide state, set up once before any thread can start a transfer (AiGrantsClient):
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
