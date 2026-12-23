#include "platform/ai_consent/PgAiConsent.h"
#include "platform/product_services/CallAttempts.h"
#include "platform/product_services/CallSweep.h"

#include "test/platform/product_services/PgOwedCallsFixture.h"
#include "test/testing.h"

#include <atomic>
#include <cstdlib>
#include <functional>
#include <future>
#include <latch>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

// The calls the platform owes several product services at once under WM_PG_TEST (RUNNING.md §7), each service played over
// its doors: what each is owed, an ending that waits for every one of them, one that is down beside one that answers, a
// link's fences over several, and the answer about Echoes that journal alone is owed.
using namespace wm;
using namespace wm::product_services;
using namespace wm::product_services::fixture;

namespace {

// One service over its doors, answering each call as `answer` says, 204 until a case says otherwise, and keeping each
// call's kind and body.
struct PlayedService : ServiceDoors {
  std::function<DoorAnswer(const OwedCall&)> answer = [](const OwedCall&) { return DoorAnswer::answered(204); };
  std::vector<std::string> asked;
  DoorAnswer call(const OwedCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + (owed.body.empty() ? "" : " " + owed.body));
    return answer(owed);
  }
};

// The platform's rows whose follow-ups ran, beside what the repository itself does, which fails while `failing`; `before`
// runs ahead of an account's.
struct CountedAcknowledgements : ServiceAcknowledgements {
  explicit CountedAcknowledgements(PgAuthRepository& repository) : repo(repository) {}
  PgAuthRepository& repo;
  std::atomic<int> erased = 0;
  bool failing = false;
  std::function<void()> before = [] {};
  void accountErased(const UserId& account, UnixMs now) override {
    before();
    if (failing) throw std::runtime_error("the store is gone");
    ++erased;
    repo.accountErased(account, now);
  }
  void credentialRevoked(const std::string& id) override { repo.credentialRevoked(id); }
};

// A backend with `services` configured over the tables of these cases, and each of its services played.
struct Backend {
  WallClock clock;
  std::shared_ptr<PgServiceOwing> owed;
  PgAuthRepository repo;
  CountedAcknowledgements acknowledgements{repo};
  PgAiConsent consent;
  PgOwedCalls calls;
  std::map<ProductService, PlayedService> played;

  explicit Backend(const std::vector<ProductService>& services)
      : owed(owing(services)),
        repo(pgTestPool(), nullptr, {}, nullptr, nullptr, owed),
        consent(pgTestPool(), owed),
        calls(pgTestPool(), services) {
    for (const ProductService service : services) played[service];
  }

  void pass(ProductService service, Lane lane) {
    CallAttempts attempts{calls, played.at(service), acknowledgements, clock};
    CallSweep{service, calls, attempts, clock}.pass(lane);
  }

  // A new account whose close is final now, its erasure owed.
  User ending(const std::string& email) {
    const User account = repo.createUser(Email{email}, "Ada");
    repo.closeAccount(account.id, clock.now - 60'000, clock.now);
    if (repo.endAccount(account.id, clock.now) != AuthRepository::AccountEnd::owed)
      throw std::runtime_error("the account's erasure was not owed");
    return account;
  }

  bool stands(const User& account) { return repo.findUserById(account.id).has_value(); }
};

// Every owed call as its service, kind, whose target, its body where it has one and its attempts or that it was
// acknowledged, ordered by service and then as they were owed.
std::vector<std::string> owedToEach(const std::map<std::string, std::string>& names) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  std::vector<std::string> text;
  for (const auto& row : txn.exec("SELECT service, kind, target, body, attempts, acknowledged FROM owed_service_calls "
                                  "ORDER BY array_position(ARRAY['roadmap', 'gym', 'journal'], service), id")) {
    const std::string target = row["target"].as<std::string>();
    const auto named = names.find(target);
    const std::string body = row["body"].as<std::string>();
    text.push_back(row["service"].as<std::string>() + " " + row["kind"].as<std::string>() + " " +
                   (named == names.end() ? target : named->second) + (body.empty() ? "" : " " + body) +
                   (row["acknowledged"].as<bool>() ? " acknowledged" : " attempts=" + row["attempts"].as<std::string>()));
  }
  return text;
}

}

// A name goes to every service under one order, so it ranks alike at each; the copy a sign-up asked for is roadmap's.
TEST(pg_owed_calls_a_sign_up_owes_its_name_to_every_service_and_its_plant_to_roadmap_alone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::roadmap, ProductService::gym, ProductService::journal}};

  const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
  backend.repo.insertForkedSession("pg-owed-calls-forked", ada.id, backend.clock.now + 3'600'000, "", backend.clock.now,
                                   "t_0000000000000001");

  CHECK_EQ(owedToEach({{ada.id.str(), "ada"}, {ada.id.str() + "/t_0000000000000001", "ada/t1"}}),
           (std::vector<std::string>{
               R"(roadmap put-account ada {"name":"Ada","order":1} attempts=0)",
               R"(roadmap plant-signup-fork ada/t1 {"account":")" + ada.id.str() +
                   R"(","source":"t_0000000000000001"} attempts=0)",
               R"(gym put-account ada {"name":"Ada","order":1} attempts=0)",
               R"(journal put-account ada {"name":"Ada","order":1} attempts=0)"}));
  fresh();
}

TEST(pg_owed_calls_an_account_is_erased_only_once_every_service_acknowledged_whichever_is_first) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::roadmap, ProductService::gym, ProductService::journal}};
  const auto erased = [&backend](const std::vector<ProductService>& order) {
    const User ada = backend.ending("pg-owed-calls-ada@example.com");
    std::vector<std::string> after;
    for (const ProductService service : order) {
      backend.pass(service, Lane::erasures);
      std::string left = backend.stands(ada) ? "standing" : "erased";
      for (const std::string& call : owedToEach({{ada.id.str(), "ada"}})) left += ", " + call;
      after.push_back(left);
    }
    return after;
  };

  const std::vector<std::string> roadmapFirst =
      erased({ProductService::roadmap, ProductService::gym, ProductService::journal});
  const std::vector<std::string> journalFirst =
      erased({ProductService::journal, ProductService::gym, ProductService::roadmap});

  CHECK_EQ(roadmapFirst, (std::vector<std::string>{
                             "standing, roadmap erase-account ada acknowledged, gym erase-account ada attempts=0, "
                             "journal erase-account ada attempts=0",
                             "standing, roadmap erase-account ada acknowledged, gym erase-account ada acknowledged, "
                             "journal erase-account ada attempts=0",
                             "erased"}));
  CHECK_EQ(journalFirst, (std::vector<std::string>{
                             "standing, roadmap erase-account ada attempts=0, gym erase-account ada attempts=0, "
                             "journal erase-account ada acknowledged",
                             "standing, roadmap erase-account ada attempts=0, gym erase-account ada acknowledged, "
                             "journal erase-account ada acknowledged",
                             "erased"}));
  fresh();
}

// Both services answer at one moment, so their acknowledgements meet in the store: one of the two is the last, and it
// alone ends the account, or the session.
TEST(pg_owed_calls_two_services_acknowledging_one_ending_at_once_end_it_once) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::gym, ProductService::journal}};
  const auto passTogether = [&backend](Lane lane) {
    std::latch bothAsked{2};
    const auto answerTogether = [&bothAsked](const OwedCall&) {
      bothAsked.arrive_and_wait();
      return DoorAnswer::answered(204);
    };
    backend.played.at(ProductService::gym).answer = answerTogether;
    backend.played.at(ProductService::journal).answer = answerTogether;

    auto gym = std::async(std::launch::async, [&] { backend.pass(ProductService::gym, lane); });
    auto journal = std::async(std::launch::async, [&] { backend.pass(ProductService::journal, lane); });
    gym.get();
    journal.get();
  };

  std::vector<std::string> erasures;
  for (int round = 0; round < 20; ++round) {
    const User ada = backend.ending("pg-owed-calls-ada@example.com");
    backend.acknowledgements.erased = 0;
    passTogether(Lane::erasures);
    erasures.push_back(std::string(backend.stands(ada) ? "standing" : "erased") + " " +
                       std::to_string(backend.acknowledgements.erased) + " time, " +
                       std::to_string(owedToEach({}).size()) + " calls left");
  }

  const User bo = backend.repo.createUser(Email{"pg-owed-calls-bo@example.com"}, "Bo");
  owe([](PgOwedCalls&, pqxx::work& txn) { txn.exec("DELETE FROM owed_service_calls"); });
  std::vector<std::string> revocations;
  for (int round = 0; round < 20; ++round) {
    backend.repo.insertSession("pg-owed-calls-out", bo.id, backend.clock.now + 7'200'000, "", backend.clock.now);
    backend.repo.deleteSession("pg-owed-calls-out");
    passTogether(Lane::prompt);
    revocations.push_back(std::to_string(marks("sessions", bo.id).size()) + " sessions, " +
                          std::to_string(owedToEach({}).size()) + " calls left");
  }

  CHECK_EQ(erasures, std::vector<std::string>(20, "erased 1 time, 0 calls left"));
  CHECK_EQ(revocations, std::vector<std::string>(20, "0 sessions, 0 calls left"));
  fresh();
}

// Gym hears every change as it comes while roadmap is down for an hour, and nothing it acknowledged is asked of it again;
// a session that ended stands marked until roadmap acknowledged its end too, which it does once it is back.
TEST(pg_owed_calls_a_service_down_for_an_hour_holds_back_no_other_and_is_owed_all_it_missed) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::roadmap, ProductService::gym}};
  PlayedService& roadmap = backend.played.at(ProductService::roadmap);
  PlayedService& gym = backend.played.at(ProductService::gym);
  roadmap.answer = [](const OwedCall&) { return DoorAnswer::unanswered("unreachable"); };
  const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
  backend.repo.insertSession("pg-owed-calls-out", ada.id, backend.clock.now + 7'200'000, "", backend.clock.now);
  const std::map<std::string, std::string> names{{ada.id.str(), "ada"}, {sessionId(backend.repo, "pg-owed-calls-out"), "out"}};
  const auto passEach = [&backend] {
    backend.pass(ProductService::roadmap, Lane::prompt);
    backend.pass(ProductService::gym, Lane::prompt);
  };

  passEach();
  backend.repo.deleteSession("pg-owed-calls-out");
  passEach();
  for (int minutes = 0; minutes < 60; ++minutes) {
    if (minutes == 30) backend.repo.updateName(ada.id, "Ada Lovelace");
    backend.clock.now += 60'000;
    passEach();
  }

  CHECK_EQ(gym.asked, (std::vector<std::string>{R"(put-account {"name":"Ada","order":1})", "revoke-credential",
                                                R"(put-account {"name":"Ada Lovelace","order":2})"}));
  CHECK_EQ(marks("sessions", ada.id), (std::vector<std::string>{"revoked"}));
  CHECK_EQ(scalar("SELECT string_agg(service || ' ' || kind || CASE WHEN acknowledged THEN ' acknowledged' ELSE ' owed' END, "
                  "', ' ORDER BY id) FROM owed_service_calls"),
           std::string("roadmap put-account owed, roadmap revoke-credential owed, gym revoke-credential acknowledged"));

  roadmap.asked.clear();
  roadmap.answer = [](const OwedCall&) { return DoorAnswer::answered(204); };
  backend.clock.now += OwedCall::kLongestWaitMs;
  passEach();

  CHECK_EQ(std::multiset<std::string>(roadmap.asked.begin(), roadmap.asked.end()),
           (std::multiset<std::string>{R"(put-account {"name":"Ada Lovelace","order":2})", "revoke-credential"}));
  CHECK_EQ(gym.asked.size(), std::size_t{3});
  CHECK(owedToEach(names).empty());
  CHECK(marks("sessions", ada.id).empty());
  fresh();
}

// Once one service has erased the account there is no way back: a sign-in to it is told it is being erased while the
// other's call still stands, and the hourly sweep that finds it closed asks nothing twice.
TEST(pg_owed_calls_a_sign_in_between_two_services_acknowledgements_revives_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::gym, ProductService::journal}};
  const User ada = backend.ending("pg-owed-calls-ada@example.com");
  backend.played.at(ProductService::journal).answer = [](const OwedCall&) { return DoorAnswer::answered(503); };
  backend.pass(ProductService::gym, Lane::erasures);
  backend.pass(ProductService::journal, Lane::erasures);

  const AuthRepository::Revival revival = backend.repo.reviveUser(ada.id, backend.clock.now - 1);
  const AuthRepository::AccountEnd endedAgain = backend.repo.endAccount(ada.id, backend.clock.now);
  backend.pass(ProductService::gym, Lane::erasures);

  CHECK(revival == AuthRepository::Revival::erasureOwed);
  CHECK(endedAgain == AuthRepository::AccountEnd::owed);
  CHECK(backend.repo.findUserById(ada.id)->deletedAt.has_value());
  CHECK_EQ(backend.played.at(ProductService::gym).asked, (std::vector<std::string>{"erase-account"}));
  CHECK_EQ(owedToEach({{ada.id.str(), "ada"}}), (std::vector<std::string>{"gym erase-account ada acknowledged",
                                                                          "journal erase-account ada attempts=1"}));

  backend.played.at(ProductService::journal).answer = [](const OwedCall&) { return DoorAnswer::answered(204); };
  backend.clock.now += OwedCall::kFirstWaitMs;
  backend.pass(ProductService::journal, Lane::erasures);

  CHECK(!backend.stands(ada));
  CHECK(owedToEach({}).empty());
  CHECK(backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada").id != ada.id);
  fresh();
}

// An ending is over once every service configured now has acknowledged it, one configured after it was owed among them,
// and no call of it stands unanswered, one to a service no longer configured among them.
TEST(pg_owed_calls_an_ending_waits_for_a_service_configured_since_and_for_one_configured_no_longer) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend before{{ProductService::roadmap}};
  Backend since{{ProductService::roadmap, ProductService::gym}};
  const User ada = before.ending("pg-owed-calls-ada@example.com");
  since.pass(ProductService::roadmap, Lane::erasures);
  const std::vector<std::string> owedToTheNewOne = owedToEach({{ada.id.str(), "ada"}});
  since.pass(ProductService::gym, Lane::erasures);

  CHECK_EQ(owedToTheNewOne, (std::vector<std::string>{"roadmap erase-account ada acknowledged",
                                                      "gym erase-account ada attempts=0"}));
  CHECK(!since.stands(ada));

  const User bo = since.ending("pg-owed-calls-bo@example.com");
  before.pass(ProductService::roadmap, Lane::erasures);
  const std::vector<std::string> owedToTheOldOne = owedToEach({{bo.id.str(), "bo"}});
  since.pass(ProductService::gym, Lane::erasures);

  CHECK_EQ(owedToTheOldOne, (std::vector<std::string>{"roadmap erase-account bo acknowledged",
                                                      "gym erase-account bo attempts=0"}));
  CHECK(!since.stands(bo));
  CHECK(owedToEach({}).empty());

  const User cy = before.repo.createUser(Email{"pg-owed-calls-cy@example.com"}, "Cy");
  before.repo.insertSession("pg-owed-calls-out", cy.id, before.clock.now + 7'200'000, "", before.clock.now);
  before.repo.deleteSession("pg-owed-calls-out");
  since.pass(ProductService::roadmap, Lane::prompt);
  const std::vector<std::string> untilTheNewOne = marks("sessions", cy.id);
  since.pass(ProductService::gym, Lane::prompt);

  CHECK_EQ(untilTheNewOne, (std::vector<std::string>{"revoked"}));
  CHECK(marks("sessions", cy.id).empty());
  CHECK_EQ(since.played.at(ProductService::gym).asked,
           (std::vector<std::string>{"erase-account", "erase-account", "revoke-credential"}));
  CHECK(owedToEach({}).empty());
  fresh();
}

// A service that takes longer than its claim is asked again, and its first answer may come once the ending is over: that
// answer finds its call gone and owes nobody the account's erasure a second time.
TEST(pg_owed_calls_an_acknowledgement_late_to_its_finished_ending_owes_nothing_again) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::gym, ProductService::journal}};
  const User ada = backend.ending("pg-owed-calls-ada@example.com");
  const std::vector<OwedCall> due = backend.calls.due(ProductService::gym, Lane::erasures, backend.clock.now, 10);
  REQUIRE_EQ(due.size(), std::size_t{1});

  const std::optional<OwedCall> slow = backend.calls.update(due[0].claimed(backend.clock.now));
  REQUIRE(slow.has_value());
  backend.clock.now = static_cast<std::uint64_t>(*slow->nextAtMs);
  backend.pass(ProductService::gym, Lane::erasures);
  backend.pass(ProductService::journal, Lane::erasures);
  const Acknowledgement late = backend.calls.acknowledge(*slow);

  CHECK(late == Acknowledgement::moved);
  CHECK(!backend.stands(ada));
  CHECK(owedToEach({}).empty());
  fresh();
}

// The last call goes only after the platform's own rows, so a failure to delete them, or a stop between the two, leaves it
// due again, and the repeat ends it: the service answers a second erasure of nothing 204, and the platform finds the
// account gone.
TEST(pg_owed_calls_an_ending_cut_short_after_its_last_acknowledgement_is_finished_by_the_next_sweep) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::gym, ProductService::journal}};
  const User ada = backend.ending("pg-owed-calls-ada@example.com");
  backend.pass(ProductService::gym, Lane::erasures);
  backend.acknowledgements.failing = true;
  backend.pass(ProductService::journal, Lane::erasures);
  const std::vector<std::string> leftByTheFailure = owedToEach({{ada.id.str(), "ada"}});
  const bool stoodAfterTheFailure = backend.stands(ada);

  backend.acknowledgements.failing = false;
  backend.clock.now += 40'000;
  const std::vector<OwedCall> due = backend.calls.due(ProductService::journal, Lane::erasures, backend.clock.now, 10);
  REQUIRE_EQ(due.size(), std::size_t{1});

  const std::optional<OwedCall> claimed = backend.calls.update(due[0].claimed(backend.clock.now));
  REQUIRE(claimed.has_value());
  const Acknowledgement acknowledged = backend.calls.acknowledge(*claimed);
  backend.repo.accountErased(ada.id, backend.clock.now);
  const std::vector<std::string> leftByTheStop = owedToEach({{ada.id.str(), "ada"}});
  backend.clock.now = static_cast<std::uint64_t>(*claimed->nextAtMs);
  backend.pass(ProductService::journal, Lane::erasures);

  CHECK(stoodAfterTheFailure);
  CHECK_EQ(leftByTheFailure, (std::vector<std::string>{"gym erase-account ada acknowledged",
                                                       "journal erase-account ada attempts=0"}));
  CHECK(acknowledged == Acknowledgement::last);
  CHECK_EQ(leftByTheStop, leftByTheFailure);
  CHECK(owedToEach({}).empty());
  fresh();
}

// Two servers of a deploy run at once, the new one with a service more. The old one ends an account whose erasure the new
// one owed that service since the last acknowledgement: the call stands, and the new one makes it and ends it.
TEST(pg_owed_calls_an_ending_finished_by_a_backend_with_fewer_services_leaves_what_another_owed_meanwhile) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend before{{ProductService::roadmap, ProductService::gym}};
  Backend since{{ProductService::roadmap, ProductService::gym, ProductService::journal}};
  const User ada = before.ending("pg-owed-calls-ada@example.com");
  before.pass(ProductService::roadmap, Lane::erasures);
  before.acknowledgements.before = [&since, &ada] {
    if (since.repo.endAccount(ada.id, since.clock.now) != AuthRepository::AccountEnd::owed)
      throw std::runtime_error("the account's erasure was not owed");
  };
  before.pass(ProductService::gym, Lane::erasures);
  const std::vector<std::string> leftByTheOldOne = owedToEach({{ada.id.str(), "ada"}});
  const bool stoodAfterTheOldOne = since.stands(ada);

  for (const ProductService service : {ProductService::journal, ProductService::roadmap, ProductService::gym})
    since.pass(service, Lane::erasures);

  CHECK_EQ(leftByTheOldOne, (std::vector<std::string>{"journal erase-account ada attempts=0"}));
  CHECK(!stoodAfterTheOldOne);
  CHECK_EQ(since.played.at(ProductService::journal).asked, (std::vector<std::string>{"erase-account"}));
  CHECK(owedToEach({}).empty());
  fresh();
}

namespace {
// Two accounts of these cases, the one a link drops holding an Apple door, over roadmap's and gym's fences.
struct LinkOverTwo {
  std::shared_ptr<PlayedFootprint> roadmap = std::make_shared<PlayedFootprint>();
  std::shared_ptr<PlayedFootprint> gym = std::make_shared<PlayedFootprint>();
  PgAuthRepository repo{pgTestPool(),
                        std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{"trees", "owner_id"}},
                                                             std::vector<std::shared_ptr<ServiceFootprint>>{roadmap, gym}),
                        {},
                        nullptr,
                        nullptr,
                        owing({ProductService::roadmap, ProductService::gym})};
  User kept = repo.createUser(Email{"pg-owed-calls-kept@example.com"}, "Kept");
  User dropped = repo.createUser(Email{"pg-owed-calls-dropped@example.com"}, "Dropped");
  ProviderIdentity identity{Provider::apple, "pg-owed-calls-door", Email{"pg-owed-calls-door@example.com"}, "Sam",
                            true, true};

  LinkOverTwo() {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM owed_service_calls");
    txn.commit();
    repo.tryBindIdentity(identity, dropped.id);
    roadmap->answer = [] { return false; };
    gym->played = ProductService::gym;
  }
  ~LinkOverTwo() { fresh(); }

  // How the link ended, or what it failed on.
  std::string take() {
    try {
      return outcomeText(repo.takeOverIdentity(identity, dropped.id, kept.id, wallMs()));
    } catch (const std::exception& failure) {
      return failure.what();
    }
  }

  // Every release owed, as its service, body and whether it is due at once or held.
  std::string releases() {
    return scalar("SELECT coalesce(string_agg(service || ' ' || body || CASE next_at_ms WHEN 0 THEN ' now' ELSE ' held' END, "
                  "', ' ORDER BY id), 'none') FROM owed_service_calls WHERE kind = 'release-fence'");
  }
};
}

// Every service is asked for its fence under one order, roadmap first. Whatever keeps the second from being taken, or a
// sweep that claimed its release since, the link folds nothing and every release is owed at once, so no account stays
// fenced.
TEST(pg_owed_calls_a_link_whose_second_fence_is_not_taken_owes_the_release_of_the_first_at_once) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  LinkOverTwo link;

  link.gym->answer = [] { return true; };
  const std::string holding = link.take();
  const std::string releasedAfterHolding = link.releases();

  link.gym->answer = []() -> bool { throw FootprintUnanswered("the gym service did not answer the fence: timeout"); };
  const std::string unanswered = link.take();
  const std::string releasedAfterNoAnswer = link.releases();

  link.gym->wentFirst = [] {};
  const std::string superseded = link.take();
  const std::string releasedAfterSuperseded = link.releases();

  CHECK_EQ(holding, std::string("refused"));
  CHECK_EQ(releasedAfterHolding, std::string(R"(roadmap {"order":1} now, gym {"order":1} now)"));
  CHECK_EQ(unanswered, std::string("the gym service did not answer the fence: timeout"));
  CHECK_EQ(releasedAfterNoAnswer, std::string(R"(roadmap {"order":2} now, gym {"order":2} now)"));
  CHECK_EQ(superseded, std::string("the gym service keeps a fence of the account at order 3 or above, though no link here "
                                   "owed its release since: roadmap_fence_orders is behind the service's orders "
                                   "(RUNNING.md, restoring a database)"));
  CHECK_EQ(releasedAfterSuperseded, std::string(R"(roadmap {"order":3} now, gym {"order":3} now)"));
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(link.repo.findIdentity(Provider::apple, "pg-owed-calls-door"), std::optional<UserId>{link.dropped.id});

  PgOwedCalls calls{pgTestPool(), {ProductService::roadmap, ProductService::gym}};
  bool claimedBySweep = false;
  link.gym->answer = [&calls, &claimedBySweep] {
    const std::vector<OwedCall> due =
        calls.due(ProductService::gym, Lane::prompt, wallMs() + OwedCall::kFenceHoldMs + 1, 10);
    claimedBySweep = due.size() == 1 && calls.update(due[0].claimed(wallMs())).has_value();
    return false;
  };
  const std::string outlasted = link.take();
  const std::string releasedAfterOutlasted = link.releases();

  CHECK(claimedBySweep);
  CHECK_EQ(outlasted, std::string("outlasted 30000"));
  CHECK_EQ(releasedAfterOutlasted, std::string(R"(roadmap {"order":4} now, gym {"order":4} now)"));
  CHECK(link.repo.findUserById(link.dropped.id).has_value());

  link.gym->answer = [] { return false; };
  const std::string folded = link.take();

  CHECK_EQ(folded, std::string("folded"));
  CHECK_EQ(link.roadmap->asked, (std::vector<std::string>{"fence 1", "fence 2", "fence 3", "fence 4", "fence 5"}));
  CHECK_EQ(link.gym->asked, (std::vector<std::string>{"fence 1", "fence 2", "fence 3", "fence 4", "fence 5"}));
  CHECK_EQ(owedToEach({{link.dropped.id.str(), "dropped"}}),
           (std::vector<std::string>{"roadmap erase-account dropped attempts=0", "gym erase-account dropped attempts=0"}));
}

// The answer is owed as it is recorded, to journal alone; one given no later than the last is neither recorded nor owed,
// so what journal hears of an account only rises.
TEST(pg_owed_calls_an_answer_about_echoes_is_owed_to_journal_as_it_is_recorded_and_only_a_later_one_again) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::roadmap, ProductService::gym, ProductService::journal}};
  const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
  owe([](PgOwedCalls&, pqxx::work& txn) { txn.exec("DELETE FROM owed_service_calls"); });
  const auto owed = [&ada] { return owedToEach({{ada.id.str(), "ada"}}); };

  backend.consent.save(ada.id, AiFeature::talk, {AiAnswer::on, 5'000}, 9'000);
  const std::vector<std::string> afterTalk = owed();
  const bool first = backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::on, 5'000}, 9'000);
  const std::vector<std::string> afterFirst = owed();
  const bool sameMillisecond = backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::off, 5'000}, 9'001);
  const bool clockSteppedBack = backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::off, 4'000}, 4'000);
  const std::vector<std::string> afterEarlierOnes = owed();
  const bool later = backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::off, 5'001}, 9'002);

  CHECK(afterTalk.empty());
  CHECK(first);
  CHECK_EQ(afterFirst, (std::vector<std::string>{R"(journal put-echoes ada {"answeredAt":5000,"on":true} attempts=0)"}));
  CHECK(!sameMillisecond);
  CHECK(!clockSteppedBack);
  CHECK_EQ(afterEarlierOnes, afterFirst);
  CHECK(later);
  CHECK_EQ(owed(), (std::vector<std::string>{R"(journal put-echoes ada {"answeredAt":5001,"on":false} attempts=0)"}));

  backend.repo.closeAccount(ada.id, backend.clock.now - 60'000, backend.clock.now);
  REQUIRE(backend.repo.endAccount(ada.id, backend.clock.now) == AuthRepository::AccountEnd::owed);
  backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::on, 6'000}, 9'003);

  CHECK_EQ(owed(), (std::vector<std::string>{"roadmap erase-account ada attempts=0", "gym erase-account ada attempts=0",
                                             "journal erase-account ada attempts=0"}));
  fresh();

  Backend withoutJournal{{ProductService::roadmap, ProductService::gym}};
  const User bo = withoutJournal.repo.createUser(Email{"pg-owed-calls-bo@example.com"}, "Bo");
  owe([](PgOwedCalls&, pqxx::work& txn) { txn.exec("DELETE FROM owed_service_calls"); });
  CHECK(withoutJournal.consent.save(bo.id, AiFeature::echoes, {AiAnswer::on, 5'000}, 9'000));
  CHECK(owed().empty());
  fresh();
}

// The second answer lands while the first is on its way: the first's acknowledgement ends nothing, and the second is sent
// once the first's lease is over, so the last answer is the last one journal hears.
TEST(pg_owed_calls_an_answer_about_echoes_given_while_the_one_before_is_being_sent_is_sent_after_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::journal}};
  PlayedService& journal = backend.played.at(ProductService::journal);
  const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
  backend.pass(ProductService::journal, Lane::prompt);
  journal.asked.clear();
  journal.answer = [&backend, &ada](const OwedCall&) {
    backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::off, 6'000}, 9'001);
    return DoorAnswer::answered(204);
  };

  backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::on, 5'000}, 9'000);
  backend.pass(ProductService::journal, Lane::prompt);
  backend.pass(ProductService::journal, Lane::prompt);
  const std::vector<std::string> whileLeased = journal.asked;
  backend.clock.now += 2'000 + OwedCall::kLeaseSlackMs;
  backend.pass(ProductService::journal, Lane::prompt);

  CHECK_EQ(whileLeased, (std::vector<std::string>{R"(put-echoes {"answeredAt":5000,"on":true})"}));
  CHECK_EQ(journal.asked, (std::vector<std::string>{R"(put-echoes {"answeredAt":5000,"on":true})",
                                                    R"(put-echoes {"answeredAt":6000,"on":false})"}));
  CHECK(owedToEach({}).empty());
  fresh();
}

// Journal refuses an answer for an account it has not heard of, so one is not sent while the account's name is owed to
// journal; a name owed to another service holds nothing.
TEST(pg_owed_calls_an_answer_about_echoes_waits_for_its_account_s_name_to_reach_journal) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::roadmap, ProductService::journal}};
  PlayedService& journal = backend.played.at(ProductService::journal);
  const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
  backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::on, 5'000}, 9'000);

  journal.answer = [](const OwedCall&) { return DoorAnswer::answered(503); };
  backend.pass(ProductService::journal, Lane::prompt);
  backend.pass(ProductService::journal, Lane::prompt);
  const std::vector<std::string> whileRefused = std::exchange(journal.asked, {});

  journal.answer = [](const OwedCall&) { return DoorAnswer::answered(204); };
  backend.clock.now += OwedCall::kFirstWaitMs;
  backend.pass(ProductService::journal, Lane::prompt);
  backend.pass(ProductService::journal, Lane::prompt);

  CHECK_EQ(whileRefused, (std::vector<std::string>{R"(put-account {"name":"Ada","order":1})"}));
  CHECK_EQ(journal.asked, (std::vector<std::string>{R"(put-account {"name":"Ada","order":1})",
                                                    R"(put-echoes {"answeredAt":5000,"on":true})"}));
  CHECK_EQ(owedToEach({{ada.id.str(), "ada"}}),
           (std::vector<std::string>{R"(roadmap put-account ada {"name":"Ada","order":1} attempts=0)"}));
  fresh();
}

// An account's end and an answer about its Echoes take their turns on the account's row: neither deadlocks the other, and
// no answer is ever owed beside the erasure.
TEST(pg_owed_calls_an_answer_given_as_its_account_ends_is_never_owed_beside_the_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Backend backend{{ProductService::journal}};

  std::vector<std::string> rounds;
  for (int round = 0; round < 20; ++round) {
    const User ada = backend.repo.createUser(Email{"pg-owed-calls-ada@example.com"}, "Ada");
    backend.repo.closeAccount(ada.id, backend.clock.now - 60'000, backend.clock.now);
    std::latch together{2};

    auto answered = std::async(std::launch::async, [&] {
      together.arrive_and_wait();
      return backend.consent.save(ada.id, AiFeature::echoes, {AiAnswer::on, 5'000}, 9'000);
    });
    auto ended = std::async(std::launch::async, [&] {
      together.arrive_and_wait();
      return backend.repo.endAccount(ada.id, backend.clock.now);
    });
    const bool recorded = answered.get();
    const bool owed = ended.get() == AuthRepository::AccountEnd::owed;

    std::string calls;
    for (const std::string& call : owedToEach({{ada.id.str(), "ada"}})) calls += call;
    rounds.push_back(std::string(recorded ? "recorded" : "dropped") + ", " + (owed ? "owed" : "kept") + ", " + calls);
    fresh();
  }

  CHECK_EQ(rounds, std::vector<std::string>(20, "recorded, owed, journal erase-account ada attempts=0"));
}

// The calls the image before left in its own table are roadmap's from the first start with roadmap configured: each moves
// with its attempts and its wait, once, and a name owed since under a later order stands over the older one.
TEST(pg_owed_calls_the_calls_an_earlier_backend_owed_roadmap_move_once_and_no_older_name_outranks_a_later) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  owe([](PgOwedCalls&, pqxx::work& txn) {
    txn.exec(R"(INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) VALUES
                ('roadmap', 'put-account', 'ada', '{"name":"Ada Lovelace","order":7}', 0),
                ('roadmap', 'put-account', 'bo', '{"name":"Bo","order":4}', 0),
                ('gym', 'erase-account', 'cy', '', 0))");
    txn.exec(R"(INSERT INTO owed_roadmap_calls (kind, target, body, attempts, next_at_ms, last_outcome, version) VALUES
                ('put-account', 'ada', '{"name":"Ada","order":3}', 2, 500, '503', 4),
                ('put-account', 'bo', '{"name":"Bo Peep","order":5}', 1, 600, '503', 2),
                ('erase-account', 'cy', '', 3, 700, 'timeout', 6),
                ('revoke-credential', 'session', '', 1, null, '409', 2))");
  });
  PgOwedCalls calls{pgTestPool(), {ProductService::roadmap, ProductService::gym}};

  const int adopted = calls.adoptRoadmapCalls();
  const int adoptedAgain = calls.adoptRoadmapCalls();

  CHECK_EQ(adopted, 3);
  CHECK_EQ(adoptedAgain, 0);
  CHECK_EQ(scalar("SELECT string_agg(concat_ws(' ', service, kind, target, nullif(body, ''), attempts, "
                  "coalesce(next_at_ms::text, 'parked'), nullif(last_outcome, '')), E'\\n' ORDER BY service, kind, target) "
                  "FROM owed_service_calls"),
           std::string("gym erase-account cy 0 0\n"
                       "roadmap erase-account cy 3 700 timeout\n"
                       "roadmap put-account ada {\"name\":\"Ada Lovelace\",\"order\":7} 0 0\n"
                       "roadmap put-account bo {\"name\":\"Bo Peep\",\"order\":5} 1 600 503\n"
                       "roadmap revoke-credential session 1 parked 409"));
  CHECK_EQ(scalar("SELECT count(*) FROM owed_roadmap_calls"), std::string("0"));
  fresh();
}
