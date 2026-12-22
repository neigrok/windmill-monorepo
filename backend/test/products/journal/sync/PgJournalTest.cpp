#include "products/journal/sync/PgJournal.h"
#include "products/journal/adapters/json/PageJson.h"
#include "products/journal/sync/JournalRules.h"
#include "products/journal/sync/JournalFeed.h"
#include "products/journal/adapters/postgres/PgEchoRepository.h"
#include "products/journal/adapters/postgres/PgJournalRepository.h"
#include "platform/application/WorkerPool.h"

#include "test/SyncCorpus.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"

using namespace wm;
using namespace wm::sync;

namespace {

Json::Value journalIntent() {
  Json::Value intent(Json::objectValue);
  intent["scope"] = "self/journal";
  intent["d"] = Json::Value(Json::arrayValue);
  return intent;
}

// journal.savePage as a phone pushes it.
Json::Value savePage(const std::string& day, const std::string& body, const Json::Value& mood, const Json::Value& energy,
                     const std::string& source, Ms ms, std::uint64_t counter, const std::string& actor) {
  Json::Value intent = journalIntent();
  intent["cmd"]["name"] = "journal.savePage";
  auto& args = intent["cmd"]["args"];
  args["day"] = day;
  args["body"] = body;
  args["mood"] = mood;
  args["energy"] = energy;
  args["source"] = source;
  args["stamp"]["ms"] = Json::UInt64(ms);
  args["stamp"]["counter"] = Json::UInt64(counter);
  args["stamp"]["actor"] = actor;
  return intent;
}

Json::Value claimPage(const Json::Value& args) {
  Json::Value intent = journalIntent();
  intent["cmd"]["name"] = "journal.claimPage";
  intent["cmd"]["args"] = args;
  return intent;
}

// The first-run register written field by field, as the journal app retires each pending step.
Json::Value journalState(const Json::Value& fields) {
  Json::Value intent = journalIntent();
  Json::Value delta(Json::objectValue);
  delta["t"] = "journalState";
  delta["id"] = "journalState";
  for (const auto& field : fields.getMemberNames()) {
    delta["f"][field] = Json::Value(Json::arrayValue);
    delta["f"][field].append(fields[field]);
    delta["f"][field].append(Json::nullValue);
  }
  intent["d"].append(delta);
  return intent;
}

Json::Value admitted(Admission& admission, const UserId& user, const Json::Value& intent, Ms at) {
  const auto outcome = admission.admit(ServerOrigin{user, std::nullopt}, intent, at);
  const auto* result = std::get_if<Admitted>(&outcome);
  if (!result) throw std::logic_error("journal intent was not admitted");
  return result->result;
}

Seq scopeSeq(const UserId& user) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction sql{*lease};
  return sql.exec("select seq from sync_scopes where key=$1", pqxx::params{ScopeKey::product(user, "journal").text()})[0][0].as<Seq>();
}

struct CountingWatcher final : PageWatcher {
  int calls = 0;
  void pageSaved(const UserId&, const LocalDate&, std::size_t) override { ++calls; }
};

Json::Value retentionVector(const Json::Value& input) {
  static test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto scope = ScopeKey::product(world.account("A"), "journal");
  auto txn = world.store().begin(TxnMode::write);
  auto& sql = sqlOf(*txn);
  std::map<std::string, std::string> calendarDays;
  auto day = [&](const std::string& name) {
    if (!calendarDays.contains(name)) {
      const auto value = sql.exec("select (date '2000-01-01'+$1::int)::text", pqxx::params{static_cast<int>(calendarDays.size())});
      calendarDays[name] = value[0][0].as<std::string>();
    }
    return calendarDays.at(name);
  };
  for (const auto& row : input["revisions"])
    sql.exec("insert into journal_page_revision(user_id,day,body,superseded_at,engine_rev) values($1::uuid,$2::date,$3,to_timestamp($4::numeric/1000),$5)", pqxx::params{scope.account().str(), day(row["day"].asString()), std::string(row["bytes"].asUInt64(), 'x'), row["archivedAt"].asInt64(), row["rev"].asInt64()});
  std::set<std::string> archived;
  std::set<std::string> emptied;
  for (const auto& name : input["days"]) archived.insert(day(name.asString()));
  for (const auto& name : input["emptied"]) emptied.insert(day(name.asString()));
  PgPageEchoes echoes;
  journal::engine::PgJournalType page(*journal::engine::registry().type("page"), echoes);
  page.pruneRevisions(*txn, scope, journal::engine::RevisedDays(archived, emptied), input["serverNow"].asUInt64());
  Json::Value answer(Json::objectValue);
  answer["kept"] = Json::Value(Json::arrayValue);
  for (const auto& row : sql.exec("select engine_rev from journal_page_revision where user_id=$1::uuid order by superseded_at desc,engine_rev desc", pqxx::params{scope.account().str()})) answer["kept"].append(Json::UInt64(row[0].template as<Seq>()));
  return answer;
}

[[maybe_unused]] const bool registered = [] {
  corpus::registerFiles(WM_SYNC_CONTRACT_DIR "/corpus", {{"journal/revisions.json", corpus::Runner{retentionVector}}}, [] { return test::postgresEnabled() ? nullptr : test::kNeedsPostgres; });
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/journal/admit.json");
  for (const std::string name : {"page", "journalState"})
    ::testing::Register{"journal_store_round_trip/" + name, [name, vectors] {
      if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
      test::PgWorld world(test::WorldProduct::journal);
      bool exercised = false;
      for (const auto& vector : vectors) {
        const auto state = vector["input"]["state"];
        bool present = false;
        for (const auto& key : state["rows"].getMemberNames()) for (const auto& row : state["rows"][key]) present |= row["t"] == name;
        if (!present) continue;
        world.seed(state);
        auto txn = world.store().begin(TxnMode::write);
        auto& type = world.catalog().store(name);
        for (const auto& key : state["rows"].getMemberNames()) {
          const auto scope = world.storeKey(key);
          std::map<std::string, Row> expected;
          for (const auto& wire : state["rows"][key]) {
            if (wire["t"] != name) continue;
            const Row row(wire);
            expected.emplace(row.id.key(), row);
            type.apply(*txn, scope, {RowWrite{world.catalog().registry().type(name), row.id, row, row, {}}});
            const auto locked = type.rows(*txn, scope, {row.id}, RowLock::update);
            CHECK_EQ(jcs(locked.at(row.id.key()).toJson()), jcs(row.toJson()));
          }
          CHECK_EQ(type.count(*txn, scope, FeedQuery{}), expected.size());
          Tally visibleRows;
          for (const auto& [id, row] : expected) {
            if (!visible(type.def(), row)) continue;
            ++visibleRows.count;
            visibleRows.lastWrittenAt = std::max(visibleRows.lastWrittenAt.value_or(0), row.ru);
          }
          const Tally tallied = type.tally(*txn, scope);
          CHECK_EQ(tallied.count, visibleRows.count);
          CHECK_EQ(tallied.lastWrittenAt, visibleRows.lastWrittenAt);
          CHECK_EQ(type.count(*txn, scope, FeedQuery{.visibleOnly = true}), visibleRows.count);
          for (const Row& fed : type.feed(*txn, scope, FeedQuery{})) {
            CHECK_EQ(jcs(fed.toJson()), jcs(expected.at(fed.id.key()).toJson()));
            CHECK_EQ(rowHash(fed.toJson()).hex(), rowHash(expected.at(fed.id.key()).toJson()).hex());
          }
        }
        exercised = true;
        break;
      }
      CHECK(exercised);
    }};
  return true;
}();

}

TEST(journal_claim_receipts_and_content_clock_are_transactional_and_purged) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  journal::engine::PgJournalState book;
  const auto scope = ScopeKey::product(world.account("A"), "journal");
  const auto receipt = parseJson(R"({"digest":"abc","day":"2026-10-01","documentStamp":{"ms":1234,"counter":2,"actor":"srv"}})");
  const auto clock = parseJson(R"({"ms":1234,"counter":2})");
  {
    auto txn = world.store().begin(TxnMode::write);
    book.receipt(*txn, scope, "claim-1", receipt);
    book.saveClock(*txn, scope, clock);
  }
  {
    auto txn = world.store().begin(TxnMode::write);
    CHECK(book.load(*txn, scope).empty());
    book.receipt(*txn, scope, "claim-1", receipt);
    book.saveClock(*txn, scope, clock);
    txn->commit();
  }
  {
    auto txn = world.store().begin(TxnMode::write);
    const auto loaded = book.load(*txn, scope);
    CHECK_EQ(jcs(loaded["claims"]["claim-1"]), jcs(receipt));
    CHECK_EQ(jcs(loaded["contentClock"]), jcs(clock));
    world.catalog().store("page").purge(*txn, scope);
    CHECK(book.load(*txn, scope).empty());
    txn->commit();
  }
}

TEST(journal_admitted_pages_read_back_through_the_rest_reads_with_their_notices_and_revisions) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto user = world.account("A");
  const LocalDate day("2026-10-01");
  const Ms now = 1'760'000'000'000;
  PgJournalRepository rest(pgTestPool());
  struct Watcher final : PageWatcher {
    explicit Watcher(PgJournalRepository& repository) : repository(repository) {}
    void pageSaved(const UserId& user, const LocalDate& day, std::size_t bytes) override {
      const auto page = repository.load(user, day);
      REQUIRE(page.has_value());
      CHECK_EQ(page->body.size(), bytes);
      pages.push_back(wm::toJson(*page));
    }
    PgJournalRepository& repository;
    std::vector<Json::Value> pages;
  } watcher(rest);
  journal::engine::JournalFeed feed(watcher, world.feed);
  Admission admission(world.catalog(), world.store(), feed, world.clock(), world.failures);
  auto accepted = [&](const Json::Value& intent, Ms at) -> Seq {
    const auto result = admitted(admission, user, intent, at);
    CHECK_EQ(result["s"].asString(), "ok");
    CHECK_FALSE(result["write"].empty());
    const auto& args = intent["cmd"]["args"];
    Json::Value expected(Json::objectValue);
    expected["day"] = args["day"];
    expected["body"] = args["body"];
    expected["mood"] = args["mood"];
    expected["energy"] = args["energy"];
    expected["source"] = args["source"];
    expected["stamp"] = std::to_string(args["stamp"]["ms"].asUInt64()) + ":" + std::to_string(args["stamp"]["counter"].asUInt64()) +
                        ":" + args["stamp"]["actor"].asString();
    expected["updatedAt"] = Json::UInt64(at);
    const auto page = rest.load(user, day);
    if (!page) throw std::logic_error("an admitted journal page has no row");
    CHECK_EQ(jcs(wm::toJson(*page)), jcs(expected));
    CHECK_EQ(jcs(watcher.pages.back()), jcs(expected));
    return result["seq"].asUInt64();
  };
  CHECK_EQ(accepted(savePage("2026-10-01", "", Json::nullValue, Json::nullValue, "typed", 0, 0, ""), now), 1u);
  const auto firstRev = accepted(savePage("2026-10-01", "  café\n", Json::nullValue, Json::nullValue, "typed",
                                          9'000'000'000'000, 7, "writer:phone"), now + 1);
  const auto secondRev = accepted(savePage("2026-10-01", "Kept", 0, 0, "spoken", 9'000'000'000'000, 8, "writer:phone"), now + 2);
  const auto winner = wm::toJson(*rest.load(user, day));
  const auto before = world.dump();
  const auto notices = watcher.pages.size();
  const auto stale = admitted(admission, user,
      savePage("2026-10-01", "losing words", 10, Json::nullValue, "typed", 9'000'000'000'000, 8, "writer:phone"), now + 100);
  CHECK_EQ(stale["s"].asString(), "ok");
  CHECK(stale["write"].empty());
  CHECK_EQ(jcs(world.dump()), jcs(before));
  CHECK_EQ(jcs(wm::toJson(*rest.load(user, day))), jcs(winner));
  CHECK_EQ(watcher.pages.size(), notices);

  const auto scope = ScopeKey::product(user, "journal");
  auto& pages = world.catalog().store("page");
  const auto audit = [&](Seq rev) { return pages.revisionText(*world.store().begin(TxnMode::snapshot), scope, RecordId(day.iso()), "body", rev); };
  CHECK_EQ(audit(firstRev), std::optional<std::string>("  café\n"));
  CHECK_FALSE(audit(secondRev).has_value());

  accepted(savePage("2026-10-01", "", Json::nullValue, Json::nullValue, "typed", 9'000'000'000'000, 9, "writer:phone"), now + 3);
  CHECK_FALSE(audit(firstRev).has_value());
  CHECK_FALSE(audit(secondRev).has_value());

  CHECK_EQ(watcher.pages.size(), 4u);
  CHECK_EQ(world.feed.published.size(), 4u);
  CHECK(world.clock().state().ms <= now + 3);
  CHECK(world.failures.reports.empty());
  auto txn = world.store().begin(TxnMode::snapshot);
  CHECK_EQ(pages.count(*txn, scope, FeedQuery{.visibleOnly = true}), 0u);
  CHECK_EQ(pages.count(*txn, scope, FeedQuery{}), 1u);
}

// Nothing here asks whether Echoes is on, so an account that turned it off is served the same.
TEST(journal_a_page_left_with_no_writing_takes_its_passages_and_every_echo_that_touches_it) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto user = world.account("A");
  const Ms now = 1'760'000'000'000;
  CountingWatcher watcher;
  journal::engine::JournalFeed feed(watcher, world.feed);
  Admission admission(world.catalog(), world.store(), feed, world.clock(), world.failures);
  PgEchoRepository echoes(pgTestPool());

  std::map<std::string, Vectored> passages;
  for (const std::string day : {"2026-10-01", "2026-10-02", "2026-10-03"}) {
    const std::string body = "Written on " + day;
    admitted(admission, user, savePage(day, body, Json::nullValue, Json::nullValue, "typed", 1'000, 1, "writer:phone"), now);
    const SpanWrite passage{0, Passage{0, 0, static_cast<int>(body.size()), body}, {1.0f, 0.0f}};
    passages.emplace(day, echoes.replaceSpans(user, LocalDate(day), {passage}, "embedder-v1", body, 1'000).front());
  }

  const auto echo = [&](const std::string& trigger, const std::string& match) {
    return EchoRow{passages.at(trigger).spanId, LocalDate(match), passages.at(match).spanId, 0.8f, 0.9f, true};
  };
  echoes.replaceEchoes(user, LocalDate("2026-10-02"), CuratedEchoes{"curator-v1", {echo("2026-10-02", "2026-10-01")}, {}});
  echoes.replaceEchoes(user, LocalDate("2026-10-03"),
                       CuratedEchoes{"curator-v1", {echo("2026-10-03", "2026-10-01"), echo("2026-10-03", "2026-10-02")}, {}});

  const auto stored = [&] {
    PgLease lease{*pgTestPool()};
    pqxx::read_transaction sql{*lease};
    std::vector<std::string> rows;
    for (const auto& row : sql.exec("select text from journal_span where user_id=$1::uuid order by day", pqxx::params{user.str()}))
      rows.push_back(row[0].as<std::string>());
    for (const auto& row : sql.exec("select trigger_day::text||' echoes '||match_day::text from journal_echo where user_id=$1::uuid order by 1", pqxx::params{user.str()}))
      rows.push_back(row[0].as<std::string>());
    return rows;
  };
  const std::vector<std::string> everything{"Written on 2026-10-01", "Written on 2026-10-02", "Written on 2026-10-03",
                                            "2026-10-02 echoes 2026-10-01", "2026-10-03 echoes 2026-10-01",
                                            "2026-10-03 echoes 2026-10-02"};
  CHECK(stored() == everything);

  admitted(admission, user, savePage("2026-10-02", "", Json::nullValue, Json::nullValue, "typed", 999, 1, "writer:tablet"), now + 1);
  CHECK(stored() == everything);

  admitted(admission, user, savePage("2026-10-02", "", Json::nullValue, Json::nullValue, "typed", 1'001, 1, "writer:phone"), now + 2);
  const std::vector<std::string> left{"Written on 2026-10-01", "Written on 2026-10-03", "2026-10-03 echoes 2026-10-01"};
  CHECK(stored() == left);
}

// §2.4 visibleWhen [body] where the rows sit: a page counts while its body holds a code point outside ECMAScript's
// whitespace, the set the engine's isBlank reads, and the tally names the last write among those pages.
TEST(journal_pages_are_visible_and_tallied_in_postgres_exactly_as_the_engine_reads_a_blank_body) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto user = world.account("A");
  CountingWatcher watcher;
  journal::engine::JournalFeed feed(watcher, world.feed);
  Admission admission(world.catalog(), world.store(), feed, world.clock(), world.failures);
  const Ms now = 1'760'000'000'000;
  const std::vector<std::pair<std::string, std::string>> bodies{
      {"2026-10-01", "A page"},
      {"2026-10-02", "   "},
      {"2026-10-03", "\t\n\v\f\r"},
      {"2026-10-04", "\u00a0\u1680\u2000\u200a\u2028\u2029\u202f\u205f\u3000\ufeff"},
      {"2026-10-05", "\u200b"},
      {"2026-10-06", " \u0085 "},
      {"2026-10-07", ""},
  };
  for (std::size_t i = 0; i < bodies.size(); ++i)
    admitted(admission, user, savePage(bodies[i].first, bodies[i].second, Json::nullValue, Json::nullValue, "typed", now + i, 0, "writer:phone"), now + i);
  admitted(admission, user, savePage("2026-10-01", "A page, again", Json::nullValue, Json::nullValue, "typed", now + 10, 0, "writer:phone"), now + 10);

  auto txn = world.store().begin(TxnMode::snapshot);
  const auto scope = ScopeKey::product(user, "journal");
  auto& pages = world.catalog().store("page");
  std::vector<std::string> visibleToTheEngine;
  for (const Row& row : pages.feed(*txn, scope, FeedQuery{})) {
    if (visible(pages.def(), row)) visibleToTheEngine.push_back(row.id.column());
  }
  std::vector<std::string> visibleInPostgres;
  for (const Row& row : pages.feed(*txn, scope, FeedQuery{.visibleOnly = true})) visibleInPostgres.push_back(row.id.column());
  CHECK_EQ(visibleToTheEngine, (std::vector<std::string>{"2026-10-05", "2026-10-06", "2026-10-01"}));
  CHECK_EQ(visibleInPostgres, visibleToTheEngine);
  CHECK_EQ(pages.count(*txn, scope, FeedQuery{}), 7u);
  CHECK_EQ(pages.count(*txn, scope, FeedQuery{.visibleOnly = true}), 3u);
  CHECK_EQ(pages.count(*txn, scope, FeedQuery{.visibleOnly = true, .limit = 1}), 1u);
  const Tally tally = pages.tally(*txn, scope);
  CHECK_EQ(tally.count, 3u);
  CHECK_EQ(tally.lastWrittenAt, std::optional<Ms>(now + 10));
}

TEST(journal_partial_first_run_retirement_allows_a_later_state_save_page_save_and_claim) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto user = world.account("A");
  const Ms now = 1'760'000'000'000;
  CountingWatcher watcher;
  journal::engine::JournalFeed feed(watcher, world.feed);
  Admission admission(world.catalog(), world.store(), feed, world.clock(), world.failures);
  PgJournalRepository pages(pgTestPool());

  Json::Value fields(Json::objectValue);
  fields["placeholder"] = "retired";
  REQUIRE_EQ(admitted(admission, user, journalState(fields), now)["s"].asString(), "ok");
  const auto retired = scopeSeq(user);
  {
    PgLease lease{*pgTestPool()};
    pqxx::read_transaction sql{*lease};
    const auto rows = sql.exec("select * from journal_sync_state where user_id=$1::uuid", pqxx::params{user.str()});
    REQUIRE_EQ(rows.size(), 1u);
    CHECK_EQ(rows[0]["placeholder"].as<std::string>(), "retired");
    CHECK(!rows[0]["placeholder_stamp"].is_null());
    for (const char* stamp : {"privacy_line_stamp", "first_page_stamp", "scales_stamp"}) CHECK(rows[0][stamp].is_null());
    CHECK_EQ(rows[0]["seq"].as<Seq>(), retired);
    CHECK(!rows[0]["rc"].is_null());
    CHECK(!rows[0]["ru"].is_null());
  }
  fields = Json::Value(Json::objectValue);
  fields["privacyLine"] = "retired";
  REQUIRE_EQ(admitted(admission, user, journalState(fields), now + 1)["s"].asString(), "ok");
  CHECK(scopeSeq(user) > retired);
  CHECK_EQ(watcher.calls, 0);
  REQUIRE_EQ(admitted(admission, user, savePage("2026-10-01", "Words.", 0, Json::nullValue, "spoken", 1, 0, "writer"), now + 2)["s"].asString(), "ok");
  CHECK_EQ(pages.load(user, LocalDate("2026-10-01"))->body, "Words.");
  Json::Value claim(Json::objectValue);
  claim["day"] = "2026-10-01";
  claim["body"] = "Here.";
  claim["mood"] = Json::nullValue;
  claim["energy"] = 0;
  claim["source"] = "typed";
  claim["claimId"] = "partial-retirement-claim";
  REQUIRE_EQ(admitted(admission, user, claimPage(claim), now + 3)["s"].asString(), "ok");
  const auto claimed = pages.load(user, LocalDate("2026-10-01"));
  REQUIRE(claimed);
  CHECK_EQ(claimed->body, "Words.\n\nHere.");
  CHECK_EQ(claimed->mood, std::optional<Score>(Score(0)));
  CHECK_EQ(claimed->energy, std::optional<Score>(Score(0)));
  CHECK_EQ(watcher.calls, 2);
  CHECK(world.failures.reports.empty());
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction sql{*lease};
  const auto state = sql.exec("select placeholder,placeholder_stamp,privacy_line,privacy_line_stamp,first_page_stamp,scales_stamp from journal_sync_state where user_id=$1::uuid", pqxx::params{user.str()});
  REQUIRE_EQ(state.size(), 1u);
  CHECK_EQ(state[0]["placeholder"].as<std::string>(), "retired");
  CHECK_EQ(state[0]["privacy_line"].as<std::string>(), "retired");
  CHECK(!state[0]["placeholder_stamp"].is_null());
  CHECK(!state[0]["privacy_line_stamp"].is_null());
  CHECK(state[0]["first_page_stamp"].is_null());
  CHECK(state[0]["scales_stamp"].is_null());
  CHECK_EQ(sql.exec("select count(*) from journal_claim_receipts where user_id=$1::uuid", pqxx::params{user.str()})[0][0].as<int>(), 1);
}

TEST(journal_claim_replays_without_a_write_and_a_changed_claim_conflicts) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::journal);
  world.seed(parseJson(R"({"accounts":{"A":{"name":"A"}}})"));
  const auto user = world.account("A");
  const Ms now = 1'760'000'000'000;
  CountingWatcher watcher;
  journal::engine::JournalFeed feed(watcher, world.feed);
  Admission admission(world.catalog(), world.store(), feed, world.clock(), world.failures);
  PgJournalRepository pages(pgTestPool());

  REQUIRE_EQ(admitted(admission, user, savePage("2026-10-01", "Words.", 0, Json::nullValue, "spoken", 1, 0, "writer"), now)["s"].asString(), "ok");
  Json::Value claim(Json::objectValue);
  claim["day"] = "2026-10-01";
  claim["body"] = "Here.";
  claim["mood"] = Json::nullValue;
  claim["energy"] = 0;
  claim["source"] = "typed";
  claim["claimId"] = "claim-1";
  CHECK_EQ(admitted(admission, user, claimPage(claim), now + 1)["s"].asString(), "ok");
  const auto head = scopeSeq(user);
  CHECK_EQ(pages.load(user, LocalDate("2026-10-01"))->body, "Words.\n\nHere.");
  CHECK_EQ(admitted(admission, user, claimPage(claim), now + 2)["s"].asString(), "ok");
  CHECK_EQ(scopeSeq(user), head);
  CHECK_EQ(watcher.calls, 2);
  claim["body"] = "Changed.";
  CHECK_EQ(admitted(admission, user, claimPage(claim), now + 3)["code"].asString(), "claim-conflict");
  Json::Value fields(Json::objectValue);
  fields["placeholder"] = "retired";
  CHECK_EQ(admitted(admission, user, journalState(fields), now + 4)["s"].asString(), "ok");
  CHECK(scopeSeq(user) > head);
  CHECK_EQ(watcher.calls, 2);
  CHECK(world.failures.reports.empty());
}
