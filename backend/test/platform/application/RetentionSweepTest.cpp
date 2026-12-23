#include "platform/application/RetentionSweep.h"

#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <functional>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {
struct FakeLock : SweepMutex {
  bool heldElsewhere = false;
  bool held = false;

  bool underSweepLock(const std::function<void()>& pass) override {
    if (heldElsewhere) return false;
    held = true;
    pass();
    held = false;
    return true;
  }
};

struct FakeRetentionStore : RetentionStore {
  explicit FakeRetentionStore(const FakeLock& lock) : lock(lock) {}

  const FakeLock& lock;
  RetentionReport removes{.ran = true};
  std::vector<std::string> passes;

  RetentionReport purge(const RetentionWindows& windows, UnixMs now) override {
    passes.push_back("events " + std::to_string(windows.eventDays) + " feedback " + std::to_string(windows.feedbackDays) +
                     " at " + std::to_string(now) + (lock.held ? " under the lock" : " with no lock"));
    return removes;
  }
};
}

TEST(retention_sweep_runs_one_pass_under_the_lock_and_reports_what_it_removed) {
  FakeLock lock;
  FakeRetentionStore store{lock};
  store.removes = RetentionReport{.ran = true, .events = 7, .serverErrors = 3, .oauthCodes = 2};
  FakeClock clock;
  RetentionSweep sweep{store, lock, clock, RetentionWindows{.eventDays = 30, .feedbackDays = 0}};

  const RetentionReport report = sweep.run();

  CHECK_EQ(store.passes, std::vector<std::string>{"events 30 feedback 0 at 1700000000000 under the lock"});
  CHECK(report.ran);
  CHECK_EQ(report.events, 7);
  CHECK_EQ(report.serverErrors, 3);
  CHECK_EQ(report.oauthCodes, 2);
  CHECK_EQ(report.rows(), 12);
}

TEST(retention_sweep_deletes_nothing_while_another_process_holds_the_lock) {
  FakeLock lock;
  lock.heldElsewhere = true;
  FakeRetentionStore store{lock};
  store.removes = RetentionReport{.ran = true, .events = 7};
  FakeClock clock;
  RetentionSweep sweep{store, lock, clock, RetentionWindows{}};

  const RetentionReport report = sweep.run();

  CHECK_EQ(store.passes, std::vector<std::string>{});
  CHECK_FALSE(report.ran);
  CHECK_EQ(report.rows(), 0);
}

TEST(retention_sweep_is_silent_when_nothing_goes_and_counts_a_removal_in_the_job_it_runs_in) {
  FakeLock lock;
  FakeRetentionStore store{lock};
  FakeClock clock;
  RetentionSweep sweep{store, lock, clock, RetentionWindows{}};
  std::vector<std::string> completed;
  installWriteSink([&](const WriteCompletion& completion) { completed.push_back(completion.operation); });

  sweep.run();
  const std::vector<std::string> idle = completed;

  store.removes = RetentionReport{.ran = true, .events = 2};
  std::uint64_t writes = 0;
  {
    WriteObservation job{"background.retention", "platform", "background"};
    WriteContext context{job};
    sweep.run();
    writes = job.writeCount();
    job.finish();
  }
  installWriteSink({});

  CHECK_EQ(idle, std::vector<std::string>{});
  CHECK_EQ(writes, 1u);
  CHECK_EQ(completed, (std::vector<std::string>{"platform.retention", "background.retention"}));
}
