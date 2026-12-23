#pragma once

#include "platform/application/FailureWindow.h"

#include <condition_variable>
#include <cstddef>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

namespace wm {

// Threads that may block on Postgres or another service, apart from every IO loop.
class WorkerPool {
public:
  // `saturated`, when given, hears a refusal for a full queue once per its window, the pool named in its detail.
  WorkerPool(std::string name, std::size_t threads, std::size_t queueCeiling, std::shared_ptr<FailureWindow> saturated = nullptr);
  // Stops accepting, runs every job already queued (each sees stopping()), then joins.
  ~WorkerPool();
  WorkerPool(const WorkerPool&) = delete;
  WorkerPool& operator=(const WorkerPool&) = delete;

  enum class Offered { queued, full, stopping };

  // False when queueCeiling jobs are already waiting or the pool is stopping: the caller answers 503. A full queue is
  // reported to `saturated`; stopping is not.
  bool post(std::function<void()> job);
  // The same, naming what became of the job.
  Offered offer(std::function<void()> job);
  bool stopping() const;
  std::size_t queued() const;
  // Takes no job after it; the jobs already queued still run, each seeing stopping().
  void close();
  // Closed, then joined after every queued job: drain while the jobs' referenced state is still alive.
  void stopAndJoin();

private:
  void work();

  std::string name_;
  std::size_t queueCeiling_;
  std::shared_ptr<FailureWindow> saturated_;
  mutable std::mutex mutex_;
  std::condition_variable wake_;
  std::deque<std::function<void()>> jobs_;
  bool stopping_ = false;
  std::vector<std::thread> workers_;
};

// What became of an offered job, as a log line words it: `queued`, `full` or `stopping`.
std::string_view offeredName(WorkerPool::Offered offered);

}
