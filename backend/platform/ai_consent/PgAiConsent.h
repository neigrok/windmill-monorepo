#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ai_consent/AiConsent.h"

#include <memory>
#include <utility>

namespace wm {

// The account's answers in `ai_consent`, a row per answered feature (db/schema.sql). The table's checks hold every row to
// a known feature, an answer of on or off and a positive time, and its key to one row per feature, so a row cannot say
// unasked: unasked is no row. The account's erasure cascades to its rows.
class PgAiConsent final : public AiConsentRepository {
public:
  explicit PgAiConsent(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

  AiConsent load(const UserId& account) override;
  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}
