cmake_minimum_required(VERSION 3.20)
project(windmill_backend C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# GCC, which builds production, refuses designated initializers out of declaration order; clang only warns.
if(CMAKE_CXX_COMPILER_ID MATCHES "Clang")
  add_compile_options($<$<COMPILE_LANGUAGE:CXX>:-Werror=reorder-init-list>)
endif()

# An unset build type compiles unoptimized, unlike the Release image (backend/Dockerfile): a plain local
# `cmake -S . -B build` is RelWithDebInfo, optimized like production, with symbols.
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE RelWithDebInfo CACHE STRING "Build type (optimized like production, with symbols)" FORCE)
  message(STATUS "No CMAKE_BUILD_TYPE set — defaulting to RelWithDebInfo, optimized like production")
endif()

# The contract package (packages/api-contract): the vectors and fixtures the tests read at run time. The Docker build
# receives it as the named context `contract` and points this at it (Dockerfile).
set(WM_API_CONTRACT_DIR "${CMAKE_SOURCE_DIR}/../packages/api-contract" CACHE PATH "The api-contract package")
if(NOT EXISTS "${WM_API_CONTRACT_DIR}/subscriptions")
  message(FATAL_ERROR "No contract at ${WM_API_CONTRACT_DIR}: set WM_API_CONTRACT_DIR to the api-contract package")
endif()

# The vendor edges, every one required. Drogon is its pinned release with the patches in third_party/drogon (README.md
# there), and it brings Trantor and jsoncpp, which the application layer uses too: the heartbeats of the sweeps run on a
# trantor event loop (platform/application/Heartbeat.h).
include(third_party/drogon/drogon.cmake)
# The patched build's own package files, whatever an earlier configure cached: a changed patch builds a new prefix.
set(Drogon_DIR "${WM_DROGON_PREFIX}/lib/cmake/Drogon" CACHE PATH "The patched Drogon's package" FORCE)
set(Trantor_DIR "${WM_DROGON_PREFIX}/lib/cmake/Trantor" CACHE PATH "The patched Drogon's Trantor" FORCE)
find_package(Drogon ${WM_DROGON_VERSION} EXACT CONFIG REQUIRED)
# Ahead of every other include directory, so an unpatched Drogon installed beside the other vendor headers (Homebrew's,
# in /opt/homebrew/include) can never shadow the patched one: its HttpRequest has one virtual fewer.
include_directories(BEFORE SYSTEM "${WM_DROGON_PREFIX}/include")
find_package(libpqxx CONFIG REQUIRED)
find_package(OpenSSL REQUIRED)  # magic-link token entropy + digests (platform/adapters/crypto)
find_package(CURL REQUIRED)
if(NOT TARGET JsonCpp::JsonCpp)
  find_package(jsoncpp CONFIG REQUIRED)
endif()

# The whole server but its composition root: domain, application, ports and the vendor edges.
add_library(windmill_platform
  platform/ai_consent/AiConsent.cpp
  platform/ai_consent/AnswerAiFeature.cpp
  platform/ai_consent/PgAiConsent.cpp
  platform/ai_consent/AiConsentApi.cpp
  platform/ai_passes/AiPasses.cpp
  platform/ai_passes/SignServerPass.cpp
  platform/ai_passes/AiPassApi.cpp
  platform/ai_service/AiGrantsClient.cpp
  platform/ai_installations/AiInstallations.cpp
  platform/ai_installations/PgAiInstallations.cpp
  platform/ai_installations/AiInstallationApi.cpp
  platform/product_services/PgOwedCalls.cpp
  platform/product_services/PgServiceOwing.cpp
  platform/product_services/OwedCalls.cpp
  platform/product_services/CallAttempts.cpp
  platform/product_services/CallSweep.cpp
  platform/product_services/ServiceDoorsClient.cpp
  platform/product_services/ServiceSettings.cpp
  platform/product_services/RoadmapSignupFork.cpp
  platform/subscriptions/Feed.cpp
  platform/subscriptions/FeedFollower.cpp
  platform/subscriptions/GrantRecorder.cpp
  platform/subscriptions/GrantSweep.cpp
  platform/subscriptions/PeriodGrants.cpp
  platform/subscriptions/PgEntitlementCopy.cpp
  platform/subscriptions/PgLifecycleEvents.cpp
  platform/subscriptions/PgOwedUnbinds.cpp
  platform/subscriptions/PgPeriodGrants.cpp
  platform/subscriptions/SubscriptionApi.cpp
  platform/subscriptions/SubscriptionServiceClient.cpp
  platform/subscriptions/UnbindSweep.cpp
  platform/subscriptions/WindmillOne.cpp
  platform/domain/Auth.cpp
  platform/domain/ProductService.cpp
  platform/domain/OAuth.cpp
  platform/domain/McpResource.cpp
  platform/domain/Credentials.cpp
  platform/application/AppleRevokeSweep.cpp
  platform/application/AuthService.cpp
  platform/application/CredentialResolution.cpp
  platform/application/Entitlements.cpp
  platform/application/OAuthService.cpp
  platform/application/McpKeyService.cpp
  platform/application/WriteObservation.cpp
  platform/application/StatementLimits.cpp
  platform/application/WorkerPool.cpp
  platform/application/ProcessStop.cpp
  platform/application/ServerEventResender.cpp
  platform/adapters/json/JsonText.cpp
  platform/adapters/http/Caller.cpp
  platform/adapters/http/AuthApi.cpp
  platform/adapters/http/CarriedHttpAnswer.cpp
  platform/adapters/http/OAuthApi.cpp
  platform/adapters/http/McpKeyApi.cpp
  platform/adapters/http/EventsApi.cpp
  platform/adapters/http/FeedbackApi.cpp
  platform/adapters/http/InternalDoors.cpp
  platform/adapters/http/VendorCall.cpp
  platform/adapters/postgres/PgPool.cpp
  platform/adapters/postgres/PgAuthRepository.cpp
  platform/adapters/postgres/PgOwedAppleRevokes.cpp
  platform/adapters/postgres/PgAccountFootprint.cpp
  platform/adapters/postgres/PgOAuthRepository.cpp
  platform/adapters/postgres/PgMcpKeyRepository.cpp
  platform/adapters/postgres/ServiceOwing.cpp
  platform/adapters/postgres/PgEventRepository.cpp
  platform/adapters/postgres/PgFeedbackRepository.cpp
  platform/adapters/postgres/PgServerErrorRepository.cpp
  platform/adapters/crypto/OpenSslTokenGenerator.cpp
  platform/adapters/crypto/SecretSeal.cpp
  platform/adapters/crypto/Sha256.cpp
  platform/adapters/email/ResendClient.cpp
  platform/adapters/email/ResendEmailSender.cpp
  platform/adapters/oidc/IdToken.cpp
  platform/adapters/oidc/GoogleOAuthClient.cpp
  platform/adapters/oidc/AppleOAuthClient.cpp
  platform/adapters/sentry/SentryClient.cpp
  platform/adapters/sentry/LogTee.cpp
  platform/adapters/http/MutationPolicy.cpp
  platform/adapters/http/WriteRoutes.cpp
  platform/adapters/http/AccessLog.cpp
  platform/adapters/http/LogFormat.cpp
  platform/adapters/amplitude/AmplitudeClient.cpp)
target_include_directories(windmill_platform PUBLIC ${CMAKE_SOURCE_DIR})
target_link_libraries(windmill_platform PUBLIC
  Trantor::Trantor JsonCpp::JsonCpp Drogon::Drogon libpqxx::pqxx OpenSSL::Crypto CURL::libcurl)

add_executable(windmill_server platform/infra/main.cpp)
target_link_libraries(windmill_server PRIVATE windmill_platform)

add_executable(windmill_domain_tests
  test/main.cpp
  test/platform/ai_consent/AiConsentTest.cpp
  test/platform/ai_consent/AnswerAiFeatureTest.cpp
  test/platform/domain/CredentialsTest.cpp
  test/platform/domain/ToolScopeTest.cpp
  test/platform/domain/McpResourceTest.cpp
  test/platform/domain/AuthTest.cpp
  test/platform/domain/AppleTicketTest.cpp
  test/platform/domain/OAuthTest.cpp
  test/platform/subscriptions/FeedTest.cpp
  test/platform/subscriptions/PeriodGrantsTest.cpp
  test/platform/subscriptions/WindmillOneTest.cpp
  test/platform/application/AuthServiceTest.cpp
  test/platform/application/AppleLinkingTest.cpp
  test/platform/application/EntitlementsTest.cpp
  test/platform/application/OAuthServiceTest.cpp
  test/platform/application/McpKeyServiceTest.cpp
  test/platform/application/WorkerPoolTest.cpp
  test/platform/application/ObservabilityLifetimeTest.cpp
  test/platform/application/ProcessStopTest.cpp)
target_link_libraries(windmill_domain_tests PRIVATE windmill_platform)
target_compile_definitions(windmill_domain_tests PRIVATE
  WM_CREDENTIALS_CORPUS="${WM_API_CONTRACT_DIR}/sync/corpus/envelope/credentials.json"
  WM_SUBSCRIPTIONS_CONTRACT_DIR="${WM_API_CONTRACT_DIR}/subscriptions")

add_executable(windmill_adapters_tests
  test/http_main.cpp
  test/platform/adapters/http/AuthApiTest.cpp
  test/platform/adapters/http/CallerTest.cpp
  test/platform/adapters/http/AccountDeletionTest.cpp
  test/platform/adapters/http/AppleLinkingApiTest.cpp
  test/platform/adapters/http/OAuthApiTest.cpp
  test/platform/adapters/http/McpKeyApiTest.cpp
  test/platform/adapters/http/InternalDoorsTest.cpp
  test/platform/ai_passes/AiPassesTest.cpp
  test/platform/ai_passes/AiPassApiTest.cpp
  test/platform/ai_service/AiGrantsClientTest.cpp
  test/platform/product_services/PgOwedCallsTest.cpp
  test/platform/product_services/PgSeveralServicesTest.cpp
  test/platform/product_services/OwedCallsTest.cpp
  test/platform/ai_consent/AiConsentApiTest.cpp
  test/platform/ai_consent/PgAiConsentTest.cpp
  test/platform/ai_installations/AiInstallationApiTest.cpp
  test/platform/ai_installations/PgAiInstallationsTest.cpp
  test/platform/subscriptions/FeedFollowerTest.cpp
  test/platform/subscriptions/GrantSweepTest.cpp
  test/platform/subscriptions/PgEntitlementCopyTest.cpp
  test/platform/subscriptions/PgLifecycleEventsTest.cpp
  test/platform/subscriptions/SubscriptionApiTest.cpp
  test/platform/subscriptions/SubscriptionServiceClientTest.cpp
  test/platform/subscriptions/UnbindSweepTest.cpp
  test/platform/application/AppleRevokeSweepTest.cpp
  test/platform/application/RetentionSweepTest.cpp
  test/platform/adapters/json/JsonTextTest.cpp
  test/platform/adapters/http/EventsApiTest.cpp
  test/platform/adapters/http/FeedbackApiTest.cpp
  test/platform/adapters/http/RateLimiterTest.cpp
  test/platform/adapters/http/VendorCallTest.cpp
  test/platform/application/WriteObservationTest.cpp
  test/platform/application/ServerEventResenderTest.cpp
  test/platform/adapters/http/WriteRoutesTest.cpp
  test/platform/adapters/http/AccessLogTest.cpp
  test/platform/adapters/http/LogFormatTest.cpp
  test/third_party/drogon/PatchesTest.cpp
  test/platform/adapters/crypto/OpenSslTokenGeneratorTest.cpp
  test/platform/adapters/crypto/SecretSealTest.cpp
  test/platform/adapters/email/ResendEmailSenderTest.cpp
  test/platform/adapters/oidc/AppleOAuthClientTest.cpp
  test/platform/adapters/oidc/IdTokenTest.cpp
  test/platform/adapters/sentry/LogTeeTest.cpp
  test/platform/adapters/amplitude/AmplitudeClientTest.cpp
  test/platform/adapters/postgres/PgAuthRepositoryTest.cpp
  test/platform/adapters/postgres/PgAccountClosureTest.cpp
  test/platform/adapters/postgres/PgMcpKeyRepositoryTest.cpp
  test/platform/adapters/postgres/PgOAuthRepositoryTest.cpp
  test/platform/adapters/postgres/PgAppleLinkingTest.cpp
  test/platform/adapters/postgres/PgPoolTest.cpp)
target_link_libraries(windmill_adapters_tests PRIVATE windmill_platform)
target_compile_definitions(windmill_adapters_tests PRIVATE
  WM_API_CONTRACT_DIR="${WM_API_CONTRACT_DIR}"
  WM_SCHEMA_SQL="${CMAKE_SOURCE_DIR}/db/schema.sql"
  WM_SUBSCRIPTIONS_CONTRACT_DIR="${WM_API_CONTRACT_DIR}/subscriptions")

# The grants paid periods owe the AI service, over Postgres under WM_PG_TEST: followed into period_grants and brought by
# the grant sweep to a model of the service's ledger, or to the ledger of the windmill-ai WM_AI_GRANTS_URL names
# (RUNNING.md §7). A suite of its own, so a run against the service takes these cases alone. The model answers the
# sequences of the service's shared grant vectors (ai/grants/allocation.json), read at run time.
add_executable(windmill_period_grants_tests
  test/http_main.cpp
  test/platform/subscriptions/PgPeriodGrantsTest.cpp)
target_link_libraries(windmill_period_grants_tests PRIVATE windmill_platform)
target_compile_definitions(windmill_period_grants_tests PRIVATE
  WM_SUBSCRIPTIONS_CONTRACT_DIR="${WM_API_CONTRACT_DIR}/subscriptions"
  WM_AI_GRANTS_ALLOCATION="${WM_API_CONTRACT_DIR}/ai/grants/allocation.json")

# CarriedHttpAnswer's contract, in a process of its own: its last case stops the framework, as a server's stop does.
add_executable(windmill_carried_answer_tests
  test/http_main.cpp
  test/platform/adapters/http/CarriedHttpAnswerTest.cpp)
target_link_libraries(windmill_carried_answer_tests PRIVATE windmill_platform)

# A process that logs as the server does, for the log's lifecycle at stdin's end, a fatal signal and a stalled stdout.
add_executable(windmill_log_lifecycle_probe test/platform/adapters/sentry/log_lifecycle_probe.cpp)
target_link_libraries(windmill_log_lifecycle_probe PRIVATE windmill_platform)

enable_testing()
find_package(Python3 COMPONENTS Interpreter REQUIRED)

add_test(NAME domain COMMAND windmill_domain_tests)
add_test(NAME adapters COMMAND windmill_adapters_tests)
add_test(NAME period_grants COMMAND windmill_period_grants_tests)
add_test(NAME carried_answer COMMAND windmill_carried_answer_tests)
add_test(NAME log_lifecycle COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/adapters/sentry/log_lifecycle_test.py $<TARGET_FILE:windmill_log_lifecycle_probe>)

# One binary links every file, so no two of them define a class under one qualified name.
add_test(NAME one_definition COMMAND ${Python3_EXECUTABLE} ${CMAKE_SOURCE_DIR}/test/one_definition_test.py)
# Every file that writes a LOG_ line is one privacySafeLogBody keeps the lines of, and no other is.
add_test(NAME log_sources COMMAND ${Python3_EXECUTABLE} ${CMAKE_SOURCE_DIR}/test/platform/adapters/http/log_sources_test.py)

# The production edge forwards every credential line as received: its Caddyfile rewrites none of them.
add_test(NAME deploy COMMAND ${CMAKE_COMMAND} -DCADDYFILE=${CMAKE_SOURCE_DIR}/deploy/Caddyfile
                             -P ${CMAKE_SOURCE_DIR}/test/deploy/caddyfile_forwards_credentials.cmake)
# The time a deploy gives the server to stop is longer than the server may take (deploy/README.md).
add_test(NAME deploy_stop_grace COMMAND ${CMAKE_COMMAND} -DCOMPOSE=${CMAKE_SOURCE_DIR}/deploy/docker-compose.yml
                                        -DSTOP=${CMAKE_SOURCE_DIR}/platform/application/ProcessStop.h
                                        -P ${CMAKE_SOURCE_DIR}/test/deploy/server_stop_grace_covers_the_stop_budget.cmake)
# deploy-production.sh against a modeled Docker host, a class of cases at a time so they run side by side: promotion, the
# kept database password, Caddy's proof and refusals, then each service beside the backend.
add_test(NAME deploy_backend COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/deploy/deploy_production_test.py DeployBackendTest)
add_test(NAME deploy_ai COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/deploy/deploy_production_test.py DeployAiTest)
add_test(NAME deploy_analytics COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/deploy/deploy_production_test.py DeployAnalyticsTest)
add_test(NAME deploy_products COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/deploy/deploy_production_test.py DeployProductsTest)

# The real server told to stop, under WM_PG_TEST: its exit code, the deadline it exits by, and what it took after the
# signal (deploy/README.md, "What a deploy does to the running server").
add_test(NAME server_stop COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/infra/server_stop_test.py $<TARGET_FILE:windmill_server>)
set_tests_properties(server_stop PROPERTIES TIMEOUT 900 RUN_SERIAL TRUE)
# The real server with its internal listener on, under WM_PG_TEST: a door's request without the secret is answered
# before CORS, the rate limiter or a write's observation reads it, and each listener serves its own paths alone
# (roadmap-service.md §8.5).
add_test(NAME internal_listener COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/infra/internal_listener_test.py $<TARGET_FILE:windmill_server>)
set_tests_properties(internal_listener PROPERTIES TIMEOUT 300 RUN_SERIAL TRUE)
# The real server with a product service configured, under WM_PG_TEST: a sign-out owes the service its session's
# revocation, called with the service's secret until a 204 acknowledges it, across a restart (roadmap-service.md §8.5).
add_test(NAME service_calls COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/infra/service_calls_test.py $<TARGET_FILE:windmill_server>)
set_tests_properties(service_calls PROPERTIES TIMEOUT 300 RUN_SERIAL TRUE)
# The real server started with the product services' settings unset, in part, whole or equal.
add_test(NAME service_settings COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/infra/service_settings_test.py $<TARGET_FILE:windmill_server>)
set_tests_properties(service_settings PROPERTIES TIMEOUT 600 RUN_SERIAL TRUE)
# The real server with Sign in with Apple's settings malformed, which refuses to start naming the variable, and under
# WM_PG_TEST unset or in part, which starts and says in one line which is unset (AUTH.md, Apple's tokens).
add_test(NAME apple_settings COMMAND ${Python3_EXECUTABLE}
  ${CMAKE_SOURCE_DIR}/test/platform/infra/apple_settings_test.py $<TARGET_FILE:windmill_server>)
set_tests_properties(apple_settings PROPERTIES TIMEOUT 600)
