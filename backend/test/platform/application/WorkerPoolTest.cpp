#include "platform/application/WorkerPool.h"

#include "platform/application/Heartbeat.h"

#include "test/testing.h"

#include <atomic>
#include <chrono>
#include <future>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <vector>

using namespace wm;

namespace {

// Routes std::cerr into `text` for its lifetime and hands the console back on every exit path.
struct CapturedCerr {
  std::ostringstream text;
  std::streambuf* console = std::cerr.rdbuf(text.rdbuf());
  ~CapturedCerr() { std::cerr.rdbuf(console); }
};

}

TEST(worker_pool_explicit_shutdown_drains_jobs_while_adapters_still_hold_the_pool) {
  auto pool = std::make_shared<WorkerPool>("test", 2, 8);
  auto adapterPool = pool;
  std::atomic<int> completed{0};
  for (int i = 0; i < 8; ++i) REQUIRE(pool->post([&completed] { ++completed; }));
  pool->stopAndJoin();
  CHECK_EQ(completed.load(), 8);
  CHECK(pool->stopping());
  CHECK_EQ(pool->queued(), 0u);
  CHECK_FALSE(adapterPool->post([] {}));
  pool.reset();
  adapterPool->stopAndJoin();
  adapterPool.reset();
}

TEST(worker_pool_refuses_to_start_with_no_threads) {
  std::string refusal;
  try {
    WorkerPool pool{"test", 0, 8};
  } catch (const std::invalid_argument& error) {
    refusal = error.what();
  }
  CHECK_EQ(refusal, std::string("test needs at least one worker thread"));
}

TEST(worker_pool_with_every_worker_busy_queues_exactly_its_ceiling) {
  std::promise<void> firstBusy;
  std::promise<void> secondBusy;
  std::future<void> firstStarted = firstBusy.get_future();
  std::future<void> secondStarted = secondBusy.get_future();
  std::atomic<int> ran{0};
  {
    WorkerPool pool{"test", 2, 3};
    // Declared after the pool: a case cut short breaks it, so the blocked workers still wake and join.
    std::promise<void> release;
    std::shared_future<void> released = release.get_future().share();

    CHECK(pool.post([&firstBusy, &ran, released] { firstBusy.set_value(); released.wait(); ++ran; }));
    CHECK(pool.post([&secondBusy, &ran, released] { secondBusy.set_value(); released.wait(); ++ran; }));
    firstStarted.wait();
    secondStarted.wait();

    CHECK(pool.post([&ran] { ++ran; }));
    CHECK(pool.post([&ran] { ++ran; }));
    CHECK(pool.post([&ran] { ++ran; }));
    CHECK_EQ(pool.queued(), std::size_t{3});
    CHECK_FALSE(pool.post([&ran] { ++ran; }));
    CHECK_EQ(pool.queued(), std::size_t{3});
    release.set_value();
  }
  CHECK_EQ(ran.load(), 5);
}

// A full queue is an outage the server reports itself, once per window and never per refused job; a stopping pool is not.
TEST(worker_pool_reports_a_full_queue_once_per_window_and_a_stopping_pool_never) {
  struct Reports : FailureReporter {
    std::mutex mutex;
    std::vector<std::string> lines;
    void report(const std::string& kind, const std::string& where, const std::string& detail) override {
      std::lock_guard lock(mutex);
      lines.push_back(kind + " " + where + " " + detail);
    }
  } reports;
  auto now = std::chrono::steady_clock::time_point{};
  auto saturated = std::make_shared<FailureWindow>(reports, "worker_pool.saturated", std::chrono::minutes(5), [&now] { return now; });
  WorkerPool pool{"sync", 1, 1, saturated};
  std::promise<void> busy;
  std::future<void> started = busy.get_future();
  std::promise<void> release;
  std::shared_future<void> released = release.get_future().share();
  CHECK(pool.post([&busy, released] { busy.set_value(); released.wait(); }));
  started.wait();
  CHECK(pool.post([] {}));

  CHECK_FALSE(pool.post([] {}));
  now += std::chrono::minutes(4);
  CHECK_FALSE(pool.post([] {}));
  now += std::chrono::minutes(1);
  CHECK_FALSE(pool.post([] {}));
  release.set_value();
  pool.stopAndJoin();
  now += std::chrono::minutes(10);
  CHECK_FALSE(pool.post([] {}));

  CHECK_EQ(reports.lines, (std::vector<std::string>{"platform worker_pool.saturated pool=sync",
                                                    "platform worker_pool.saturated pool=sync"}));
}

TEST(worker_pool_shutdown_runs_every_queued_job_and_each_sees_stopping) {
  struct Seen {
    int job;
    bool stopping;
    bool poolTookAPost;
    bool operator==(const Seen&) const = default;
  };
  std::vector<Seen> seen;
  std::promise<void> busy;
  std::future<void> started = busy.get_future();
  std::optional<WorkerPool> pool{std::in_place, "test", 1, 8};
  const auto record = [&pool = *pool, &seen](int job) {
    return [&pool, &seen, job] {
      seen.push_back(Seen{job, pool.stopping(), pool.post([] {})});
    };
  };

  CHECK(pool->post([&pool = *pool, &busy] {
    busy.set_value();
    while (!pool.stopping()) std::this_thread::yield();
  }));
  started.wait();
  CHECK(pool->post(record(0)));
  CHECK(pool->post(record(1)));
  CHECK_EQ(pool->queued(), std::size_t{2});

  pool.reset();
  CHECK(seen == (std::vector<Seen>{
                    {0, true, false}, {1, true, false}}));
}

TEST(worker_pool_survives_a_throwing_job_and_logs_only_its_type) {
  std::promise<void> later;
  std::future<void> laterRan = later.get_future();
  std::string logged;
  {
    CapturedCerr cerr;
    {
      WorkerPool pool{"test", 1, 8};
      CHECK(pool.post([] { throw std::runtime_error("a message that may carry user data"); }));
      CHECK(pool.post([] { throw 7; }));
      CHECK(pool.post([&later] { later.set_value(); }));
      laterRan.wait();
    }
    logged = cerr.text.str();
  }
  CHECK_EQ(logged, std::string("test job failed: ") + typeid(std::runtime_error).name() + "\n" +
                       "test job failed: a non-standard exception\n");
}

TEST(background_queue_reports_once_keeps_private_exception_out_and_continues) {
  struct Reporter : FailureReporter {
    std::vector<std::string> operations;
    std::vector<std::string> requestIds;
    std::vector<std::string> types;
    void report(const std::string&, const std::string&, const std::string&) override {}
    void reportWrite(const std::string& operation, const std::string& product,
                     const std::string& door, const std::string& outcome,
                     const std::string& requestId, const std::string& type) override {
      CHECK_EQ(product, std::string("platform"));
      CHECK_EQ(door, std::string("background"));
      CHECK_EQ(outcome, std::string("failed"));
      operations.push_back(operation);
      requestIds.push_back(requestId);
      types.push_back(type);
    }
  };
  auto reporter = std::make_shared<Reporter>();
  installWriteReporter(reporter);
  std::vector<WriteCompletion> completions;
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  std::promise<void> continued;
  auto future = continued.get_future();
  {
    Heartbeat heartbeat{"privacy-test"};
    heartbeat.queue([] { throw std::runtime_error("PRIVATE_BACKGROUND_CONTENT token email@example.com"); });
    heartbeat.queue([&] { markCurrentWrite(); continued.set_value(); });
    future.get();
  }
  installWriteSink({});
  installWriteReporter({});

  REQUIRE_EQ(completions.size(), 2u);
  CHECK_EQ(completions[0].operation, std::string("background.privacy-test"));
  CHECK_EQ(completions[0].outcome, std::string("failed"));
  CHECK_EQ(completions[1].outcome, std::string("ok"));
  REQUIRE_EQ(reporter->operations.size(), 1u);
  CHECK_EQ(reporter->operations[0], completions[0].operation);
  CHECK_EQ(reporter->requestIds[0], completions[0].requestId);
  CHECK_EQ(reporter->types[0], std::string(typeid(std::runtime_error).name()));
  CHECK(reporter->types[0].find("PRIVATE_BACKGROUND_CONTENT") == std::string::npos);
  CHECK(completions[0].durationMs >= 0);
}

TEST(heartbeat_idle_tick_and_queued_read_complete_without_write_logs) {
  std::vector<WriteCompletion> completions;
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  std::promise<void> tick;
  auto ticked = tick.get_future();
  {
    Heartbeat heartbeat{"ws-readers"};
    heartbeat.start(0, 3600, [&] { tick.set_value(); });
    ticked.get();
    heartbeat.queue([] {});
    heartbeat.stop();
    heartbeat.stop();
    heartbeat.queue([] { markCurrentWrite(); });
  }
  installWriteSink({});
  CHECK(completions.empty());
}

// Work given a delay runs once on the heartbeat's loop and observed as background work is, and
// work given once the heartbeat has stopped never runs.
TEST(heartbeat_runs_delayed_work_under_its_own_line_and_none_given_after_it_stopped) {
  std::vector<WriteCompletion> completions;
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  std::promise<void> seen;
  std::future<void> ran = seen.get_future();
  bool late = false;
  {
    Heartbeat heartbeat{"delayed"};
    heartbeat.after(std::chrono::milliseconds{1}, [&] {
      markCurrentWrite();
      seen.set_value();
    });
    REQUIRE(ran.wait_for(std::chrono::seconds(10)) == std::future_status::ready);
    heartbeat.stop();
    heartbeat.after(std::chrono::milliseconds{0}, [&] { late = true; });
  }
  installWriteSink({});
  CHECK_FALSE(late);
  REQUIRE_EQ(completions.size(), 1u);
  CHECK_EQ(completions[0].operation, std::string("background.delayed"));
  CHECK_EQ(completions[0].outcome, std::string("ok"));
}

TEST(heartbeat_drains_queued_mutations_before_explicit_shutdown) {
  std::vector<WriteCompletion> completions;
  installWriteSink([&](const WriteCompletion& completion) { completions.push_back(completion); });
  {
    Heartbeat heartbeat{"journal-echo-live", "journal"};
    heartbeat.queue([] { markCurrentWrite(); });
    heartbeat.queue([] {});
    heartbeat.stop();
    heartbeat.stop();
  }
  installWriteSink({});
  REQUIRE_EQ(completions.size(), 1u);
  CHECK_EQ(completions[0].operation, std::string("background.journal-echo-live"));
  CHECK_EQ(completions[0].product, std::string("journal"));
  CHECK_EQ(completions[0].outcome, std::string("ok"));
}

TEST(heartbeat_shutdown_drains_work_before_closing_the_loop) {
  for (int iteration = 0; iteration < 1000; ++iteration) {
    std::vector<int> ran;
    Heartbeat heartbeat{"shutdown"};
    heartbeat.queue([&] { ran.push_back(1); });
    heartbeat.queue([&] { ran.push_back(2); });
    heartbeat.stop();
    heartbeat.stop();
    heartbeat.queue([&] { ran.push_back(3); });
    heartbeat.start(0, 1, [&] { ran.push_back(4); });
    CHECK_EQ(ran, (std::vector<int>{1, 2}));
  }
}
