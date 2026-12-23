#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/ServiceOwing.h"
#include "platform/ai_consent/AiConsent.h"

#include <memory>
#include <utility>

namespace wm {

// `ai_consent` (db/schema.sql), whose checks and key leave no row that says unasked: unasked is no row. An answer about
// Echoes is told to `owing` in the transaction that stores it; left out, OwingNothing.
class PgAiConsent final : public AiConsentRepository {
public:
  explicit PgAiConsent(std::shared_ptr<PgPool> pool, std::shared_ptr<ServiceOwing> owing = nullptr)
      : pool_(std::move(pool)), owing_(owing ? std::move(owing) : std::make_shared<OwingNothing>()) {}

  AiConsent load(const UserId& account) override;
  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) override;
  std::vector<UserId> turnedOnSince(AiFeature feature, UnixMs sinceMs) override;

private:
  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<ServiceOwing> owing_;
};

}
