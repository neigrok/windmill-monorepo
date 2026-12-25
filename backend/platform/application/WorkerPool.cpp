#include "platform/application/WorkerPool.h"

#include <exception>
#include <iostream>
#include <stdexcept>
#include <typeinfo>
#include <utility>

#if defined(__GLIBCXX__)
#include <cxxabi.h>
#endif

namespace wm {

namespace {

// A throwing job never takes its worker down with it. The log names the exception's type, never its message.
// A request a throwing job carried still gets its one answer: its CarriedHttpAnswer, dropped with the job, answers 500.
void runSurviving(const std::string& pool, std::function<void()> job) {
  try {
    job();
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

}
