#include "platform/ai_consent/PgAiConsent.h"

#include "platform/application/WriteObservation.h"

#include <map>
#include <stdexcept>
#include <string>

namespace wm {

AiConsent PgAiConsent::load(const UserId& account) {
  PgLease connection{*pool_};
  pqxx::read_transaction txn{*connection};
  const pqxx::result rows = txn.exec("SELECT feature, answer, answered_at_ms FROM ai_consent WHERE user_id = $1::uuid",
                                     pqxx::params{account.str()});

  std::map<AiFeature, FeatureAnswer> answers;
  for (const auto& row : rows) {
    const std::string featureName = row[0].as<std::string>();
    const std::string answerName = row[1].as<std::string>();
    const std::optional<AiFeature> feature = parseAiFeature(featureName);
    const std::optional<AiAnswer> answer = parseAiAnswer(answerName);
    if (!feature || !answer)
      throw std::logic_error("ai_consent holds the row " + featureName + "=" + answerName + " its checks refuse");
    answers.emplace(*feature, FeatureAnswer{*answer, row[2].as<UnixMs>()});
  }
  return AiConsent{std::move(answers)};
}

bool PgAiConsent::save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) {
  PgLease connection{*pool_};
  pqxx::work txn{*connection};
  // The account's row first, which the insert's own key would hold after it: an account's end holds the row before it
  // deletes the answer or owes the erasure, so the two take their turns.
  txn.exec("SELECT 1 FROM users WHERE id = $1::uuid FOR KEY SHARE", pqxx::params{account.str()});

  const pqxx::result stored = txn.exec(
      "INSERT INTO ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) "
      "VALUES ($1::uuid, $2, $3, $4, $5) "
      "ON CONFLICT (user_id, feature) DO UPDATE SET answer = EXCLUDED.answer, answered_at_ms = EXCLUDED.answered_at_ms, "
      "stored_at_ms = EXCLUDED.stored_at_ms WHERE ai_consent.answered_at_ms < EXCLUDED.answered_at_ms",
      pqxx::params{account.str(), std::string(aiFeatureName(feature)), std::string(aiAnswerName(answer.answer)),
                   static_cast<long long>(answer.answeredAtMs), static_cast<long long>(storedAtMs)});
  if (stored.affected_rows() == 0) return false;
  if (feature == AiFeature::echoes) owing_->echoesAnswered(txn, account, answer);

  txn.commit();
  markCurrentWrite();
  return true;
}

std::vector<UserId> PgAiConsent::turnedOnSince(AiFeature feature, UnixMs sinceMs) {
  PgLease connection{*pool_};
  pqxx::read_transaction txn{*connection};
  const pqxx::result rows = txn.exec(
      "SELECT user_id::text FROM ai_consent WHERE feature = $1 AND answer = 'on' AND stored_at_ms >= $2 "
      "ORDER BY stored_at_ms, user_id",
      pqxx::params{std::string(aiFeatureName(feature)), static_cast<long long>(sinceMs)});

  std::vector<UserId> accounts;
  accounts.reserve(rows.size());
  for (const auto& row : rows) accounts.emplace_back(row[0].as<std::string>());
  return accounts;
}

}
