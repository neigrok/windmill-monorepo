#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ai_consent/AiConsent.h"

#include <memory>
#include <utility>

namespace wm {

// `ai_consent` (db/schema.sql), whose checks and key leave no row that says unasked: unasked is no row.
class PgAiConsent final : public AiConsentRepository {
public:
  explicit PgAiConsent(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

  AiConsent load(const UserId& account) override;
  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) override;
  std::vector<UserId> turnedOnSince(AiFeature feature, UnixMs sinceMs) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}
