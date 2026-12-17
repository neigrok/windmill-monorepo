#include "platform/ai_consent/PgAiConsent.h"

#include "test/PgTestPool.h"
#include "test/testing.h"

#include <cstdlib>
#include <string>
#include <vector>

using namespace wm;

namespace {

// The account's answers as `feature=answer@ms`, an unasked feature as `feature=unasked`.
std::string shown(const AiConsent& consent) {
  std::string shown;
  for (const AiFeature feature : kAiFeatures) {
    const std::optional<FeatureAnswer> answer = consent.answer(feature);
    shown += std::string(aiFeatureName(feature)) + "=" +
             (answer ? std::string(aiAnswerName(answer->answer)) + "@" + std::to_string(answer->answeredAtMs) : "unasked") +
             " ";
  }
  return shown;
}

// The constraint Postgres refuses `insert` by, or `stored` when it takes it.
std::string violatedConstraint(const std::string& insert) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  try {
    txn.exec(insert);
    return "stored";
  } catch (const pqxx::check_violation&) {
    return "check";
  } catch (const pqxx::unique_violation&) {
    return "unique";
  } catch (const pqxx::foreign_key_violation&) {
    return "foreign-key";
  }
}

}

TEST(pg_ai_consent_keeps_one_answer_per_feature_and_never_an_older_over_a_newer) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  const UserId account{"a1c0de00-0000-4000-8000-00000000c0de"};
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{account.str()});
    txn.exec("INSERT INTO users (id, email) VALUES ($1::uuid, 'ai-consent-pgtest@example.test')", pqxx::params{account.str()});
    txn.commit();
  }
  PgAiConsent consent{pgTestPool()};

  const std::string unasked = shown(consent.load(account));
  const bool first = consent.save(account, AiFeature::echoes, {AiAnswer::on, 1'000}, 9'000'000);
  const bool sameTime = consent.save(account, AiFeature::echoes, {AiAnswer::off, 1'000}, 9'000'100);
  const bool older = consent.save(account, AiFeature::echoes, {AiAnswer::off, 500}, 9'000'200);
  const bool newer = consent.save(account, AiFeature::echoes, {AiAnswer::off, 2'000}, 9'000'300);
  const bool talk = consent.save(account, AiFeature::talk, {AiAnswer::on, 1'500}, 9'000'400);
  const std::string answered = shown(consent.load(account));

  CHECK_EQ(unasked, std::string("coach=unasked talk=unasked echoes=unasked "));
  CHECK_EQ(std::to_string(first) + std::to_string(sameTime) + std::to_string(older) + std::to_string(newer) +
               std::to_string(talk),
           std::string("10011"));
  CHECK_EQ(answered, std::string("coach=unasked talk=on@1500 echoes=off@2000 "));

  const std::string row =
      "INSERT INTO ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES ('" + account.str() + "', ";
  CHECK_EQ(violatedConstraint(row + "'journal', 'on', 1, 1)"), std::string("check"));
  CHECK_EQ(violatedConstraint(row + "'coach', 'unasked', 1, 1)"), std::string("check"));
  CHECK_EQ(violatedConstraint(row + "'coach', 'on', 0, 1)"), std::string("check"));
  CHECK_EQ(violatedConstraint(row + "'coach', 'on', 9007199254740992, 1)"), std::string("check"));
  CHECK_EQ(violatedConstraint(row + "'coach', 'on', 1, 0)"), std::string("check"));
  CHECK_EQ(violatedConstraint(row + "'echoes', 'on', 3000, 1)"), std::string("unique"));
  CHECK_EQ(violatedConstraint("INSERT INTO ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES "
                              "('a1c0de00-0000-4000-8000-0000000dead0', 'coach', 'on', 1, 1)"),
           std::string("foreign-key"));

  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{account.str()});
    txn.commit();
  }
  CHECK_EQ(shown(consent.load(account)), unasked);
}

TEST(pg_ai_consent_names_the_accounts_that_turned_a_feature_on_since_a_time) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  const UserId early{"a1c0de00-0000-4000-8000-0000000000e1"};
  const UserId late{"a1c0de00-0000-4000-8000-0000000000e2"};
  const UserId off{"a1c0de00-0000-4000-8000-0000000000e3"};
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    for (const UserId& account : {early, late, off}) {
      txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{account.str()});
      txn.exec("INSERT INTO users (id, email) VALUES ($1::uuid, $2)",
               pqxx::params{account.str(), "ai-consent-" + account.str() + "@example.test"});
    }
    txn.commit();
  }
  PgAiConsent consent{pgTestPool()};

  consent.save(early, AiFeature::echoes, {AiAnswer::on, 1'000}, 8'000'000);
  consent.save(late, AiFeature::echoes, {AiAnswer::on, 1'000}, 9'000'000);
  consent.save(late, AiFeature::talk, {AiAnswer::on, 1'000}, 9'000'000);
  consent.save(off, AiFeature::echoes, {AiAnswer::on, 1'000}, 9'000'000);
  consent.save(off, AiFeature::echoes, {AiAnswer::off, 2'000}, 9'100'000);

  std::vector<std::string> turnedOn;
  for (const UserId& account : consent.turnedOnSince(AiFeature::echoes, 8'500'000)) turnedOn.push_back(account.str());

  CHECK_EQ(turnedOn, std::vector<std::string>{late.str()});

  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    for (const UserId& account : {early, late, off})
      txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{account.str()});
    txn.commit();
  }
}
