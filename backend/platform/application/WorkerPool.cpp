#include "platform/application/WorkerPool.h"

#include <exception>
#include <iostream>
#include <typeinfo>
#include <utility>

#if defined(__GLIBCXX__)
#include <cxxabi.h>
#endif

namespace wm {

namespace {

thread_local int blockingMarks = 0;

// A throwing job never takes its worker or its strand down with it. The log names the exception's type, never its message.
// A request a throwing job carried still gets its one answer: its CarriedHttpAnswer, dropped with the job, answers 500.
void runSurviving(const std::string& pool, std::function<void()> job) {
  try {
    job();
  } catch (const WorkerPoolStopping&) {
    // A job that gave up on shutdown did not fail.
  } catch (const std::exception& error) {
    std::cerr << (pool + " job failed: " + typeid(error).name() + "\n");
  }
#if defined(__GLIBCXX__)
  catch (abi::__forced_unwind&) {
    throw;
  }
#endif
  catch (...) {
    std::cerr << (pool + " job failed: a non-standard exception\n");
  }
}

}

WorkerPool::WorkerPool(std::string name, std::size_t threads, std::size_t queueCeiling, std::shared_ptr<FailureWindow> saturated)
    : name_(std::move(name)), queueCeiling_(queueCeiling), saturated_(std::move(saturated)) {
  if (threads == 0) throw std::invalid_argument(name_ + " needs at least one worker thread");
  workers_.reserve(threads);
  try {
    for (std::size_t i = 0; i < threads; ++i) workers_.emplace_back([this] { work(); });
  } catch (...) {
    stopAndJoin();
    throw;
  }
}

WorkerPool::~WorkerPool() {
  stopAndJoin();
}

bool WorkerPool::post(std::function<void()> job) {
  return offer(std::move(job)) == Offered::queued;
}

WorkerPool::Offered WorkerPool::offer(std::function<void()> job) {
  {
    std::unique_lock lock{mutex_};
    if (stopping_) return Offered::stopping;
    if (jobs_.size() >= queueCeiling_) {
      lock.unlock();
      if (saturated_) saturated_->report("pool=" + name_);
      return Offered::full;
    }
    jobs_.push_back(std::move(job));
  }
  wake_.notify_one();
  return Offered::queued;
}

bool WorkerPool::stopping() const {
  std::lock_guard lock{mutex_};
  return stopping_;
}

std::size_t WorkerPool::queued() const {
  std::lock_guard lock{mutex_};
  return jobs_.size();
}

void WorkerPool::work() {
  BlockingThread::Mark blocking;
  for (;;) {
    std::function<void()> job;
    {
      std::unique_lock lock{mutex_};
      wake_.wait(lock, [this] { return stopping_ || !jobs_.empty(); });
      if (jobs_.empty()) return;
      job = std::move(jobs_.front());
      jobs_.pop_front();
    }
    runSurviving(name_, std::move(job));
  }
}

void WorkerPool::close() {
  {
    std::lock_guard lock{mutex_};
    stopping_ = true;
  }
  wake_.notify_all();
}

void WorkerPool::stopAndJoin() {
  close();
  for (std::thread& worker : workers_) if (worker.joinable()) worker.join();
}

std::string_view offeredName(WorkerPool::Offered offered) {
  switch (offered) {
    case WorkerPool::Offered::queued: return "queued";
    case WorkerPool::Offered::full: return "full";
    case WorkerPool::Offered::stopping: return "stopping";
  }
  return "";
}

struct WorkerPool::Strand::Backlog {
  std::mutex mutex;
  std::deque<std::function<void()>> jobs;
  bool running = false;   // a turn is queued on the pool or draining these jobs

  std::function<void()> next() {
    std::lock_guard lock{mutex};
    std::function<void()> job = std::move(jobs.front());
    jobs.pop_front();
    return job;
  }
};

WorkerPool::Strand::Strand(WorkerPool& pool) : pool_(pool), backlog_(std::make_shared<Backlog>()) {}

bool WorkerPool::Strand::post(std::function<void()> job) {
  if (pool_.stopping()) return false;
  std::lock_guard lock{backlog_->mutex};
  if (!backlog_->running) {
    if (!pool_.post([&pool = pool_, backlog = backlog_] { turn(pool, backlog); })) return false;
    backlog_->running = true;
  }
  backlog_->jobs.push_back(std::move(job));
  return true;
}

// Runs one job, then hands the rest to a fresh turn; when the pool refuses that turn, it keeps draining here.
void WorkerPool::Strand::turn(WorkerPool& pool, const std::shared_ptr<Backlog>& backlog) {
  for (;;) {
    runSurviving(pool.name_, backlog->next());   // a temporary: its captures are gone before the next turn starts
    std::lock_guard lock{backlog->mutex};
    if (backlog->jobs.empty()) {
      backlog->running = false;
      return;
    }
    if (pool.post([&pool, backlog] { turn(pool, backlog); })) return;
  }
}

BlockingThread::Mark::Mark() {
  ++blockingMarks;
}

BlockingThread::Mark::~Mark() {
  --blockingMarks;
}

bool BlockingThread::here() {
  return blockingMarks > 0;
}

void requireBlockingThread() {
  if (BlockingThread::here()) return;
  throw std::logic_error("engine.md §6: push, pull and server-origin admission run on a worker pool, never on an IO loop");
}

}
