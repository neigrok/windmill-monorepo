#pragma once

#include "platform/ports/FailureReporter.h"

#include <chrono>
#include <atomic>
#include <exception>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <string>
#include <string_view>
#include <span>
#include <vector>
#include <type_traits>
#include <utility>

namespace wm {

struct WriteMetadataField {
  std::string_view key;
  std::vector<std::string_view> values;
  std::size_t maxLength = 64;
  bool digitsOnly = false;
};

struct WriteRequestState;
enum class WriteSeverity { debug, info, warn, error };
struct WriteCompletion {
  std::string operation;
  std::string product;
  std::string door;
  std::string outcome;
  std::string requestId;
  double durationMs;
  WriteSeverity severity = WriteSeverity::debug;
  // How many parts of the write its door refused while the rest applied, whatever the outcome: on the line as `refused`
  // when there are any, and left off when there are none.
  std::uint64_t refused = 0;
  // A bounded word that says more of the outcome, as the answer a called service gave: on the line as `code` when set.
  std::string code;
  std::map<std::string, std::string> metadata;
};
std::string writeCompletionJson(const WriteCompletion& completion);

void installWriteReporter(std::shared_ptr<FailureReporter> reporter);
void installWriteSink(std::function<void(const WriteCompletion&)> sink);
std::string writeRequestId();
// A request id of its own, whatever write is in progress: for an observation that is no part of the request it happens
// under, so its report does not take that request's one Issue.
std::string freshWriteRequestId();
std::string currentWriteRequestId();
// The door the write in progress came through (`mcp`, `Coach`, …), or "" outside one: a write a handler observes beside
// it is told at the same door.
std::string currentWriteDoor();
bool claimWriteIssue();
// Files an expected event to the installed reporter as a level-warning event, under the caller's request id.
void reportWriteWarning(const std::string& operation, const std::string& product, const std::string& door,
                        const std::string& outcome, const std::string& requestId,
                        const std::map<std::string, std::string>& tags);
// Files a failure that threw nothing to the installed reporter as a level-error event with its bounded tags, under the
// caller's request id.
void reportWriteFailure(const std::string& operation, const std::string& product, const std::string& door,
                        const std::string& outcome, const std::string& requestId,
                        const std::map<std::string, std::string>& tags);
void reportCurrentWriteFailure(const std::exception& error);
void reportCurrentUnknownWriteFailure();
void finishCurrentWriteRefusal(const std::string& code);
// The write in progress landed nothing: outcome `unchanged`, an expected one that completes at the level `ok` takes, as
// `stopped` does, a write a person stopped.
void finishCurrentWriteUnchanged();
// The write in progress completes as `outcome` when its door finishes it, whatever the door then calls it, unless it
// fails: for a consequence met beneath the door, which every door's line must tell alike.
void settleCurrentWriteAs(const std::string& outcome);
// The write in progress refused `count` parts of itself and applied the rest: its line counts them.
void countCurrentWriteRefused(std::uint64_t count);
// The write in progress carries `value` under `field`'s key on its line, when `field` admits it: the bounded word a check
// beneath the door names its refusal by.
void labelCurrentWrite(const WriteMetadataField& field, const std::string& value);
// The write in progress tallies `count` under `key` (WriteObservation::tally): how many of something a consequence
// beneath the door met.
void labelCurrentWriteCount(const std::string& key, std::uint64_t count);
void markCurrentWrite();

class WriteObservation;
class WriteContext {
public:
  explicit WriteContext(const std::string& requestId);
  explicit WriteContext(WriteObservation& observation);
  ~WriteContext();
  WriteContext(const WriteContext&) = delete;
  WriteContext& operator=(const WriteContext&) = delete;
private:
  std::shared_ptr<WriteRequestState> previous_;
  WriteObservation* previousObservation_;
};

class WriteObservation {
public:
  WriteObservation(std::string operation, std::string product, std::string door,
                   std::string requestId = "", FailureReporter* reporter = nullptr);
  ~WriteObservation();
  WriteObservation(const WriteObservation&) = delete;
  WriteObservation& operator=(const WriteObservation&) = delete;
  void finish(std::string outcome = "ok");
  // finish() under an outcome of its own in place of `ok`, at the level `ok` takes: a pass a tool names by its verdict.
  void succeed(std::string outcome);
  void settleAs(std::string outcome) { settledOutcome_ = std::move(outcome); }
  void countRefused(std::uint64_t count) { completion_.refused += count; }
  void code(std::string code) { completion_.code = std::move(code); }
  void metadata(std::span<const WriteMetadataField> schema, const std::map<std::string, std::string>& values);
  // `key` on the line holds `count` as a bounded label, never the count itself: `0`, `1`, `2-5`, `6-20` or `over-20`,
  // the clients' event buckets in the line's alphabet.
  void countBucket(const std::string& key, std::uint64_t count);
  // Adds `count` under `key` to this write's tally. A write that succeeds carries its tally on its line as count buckets
  // and adds it to its request's, and the line that owns the request's INFO carries the request's whole tally, so a count
  // met beneath the door reaches the one line production keeps; a refused or failed write's tally is dropped.
  void tally(const std::string& key, std::uint64_t count) { tally_[key] += count; }
  void failureOperation(std::string operation) { failureOperation_ = std::move(operation); }
  void skip();
  void ownInfo();
  void wrote();
  std::uint64_t writeCount() const;
  // Whether this observation failed, or its request reported a failure through any observation.
  bool reportedFailure() const;
  // Whether this write has finished at the level `ok` takes: an expected outcome, `unchanged` included.
  bool finishedQuietly() const { return quiet_; }
  void fail(const std::exception& error);
  // fail() under an outcome of its own in place of `failed`, still at ERROR and still the request's Issue: a failure
  // whose consequence has a name the line should carry.
  void fail(const std::exception& error, std::string outcome);
  void reportFailure(const std::exception& error);
  void reportUnknownFailure();
  void failUnknown();
  const std::string& requestId() const;
  const std::string& door() const { return completion_.door; }
private:
  friend class WriteContext;
  void failure(const std::string& exceptionType);
  WriteCompletion completion_;
  std::chrono::steady_clock::time_point started_;
  std::shared_ptr<WriteRequestState> state_;
  FailureReporter* reporter_;
  std::uint64_t serial_;
  std::atomic<bool> finished_{false};
  std::atomic<bool> failed_{false};
  std::atomic<bool> quiet_{false};
  bool succeeded_ = false;
  std::string failedOutcome_ = "failed";
  std::string settledOutcome_;
  std::map<std::string, std::uint64_t> tally_;
  std::string failureOperation_;
};

template<class Run>
decltype(auto) observeWrite(const std::string& operation, const std::string& product,
                           const std::string& door, Run&& run) {
  WriteObservation observation(operation, product, door);
  WriteContext context(observation);
  try {
    if constexpr (std::is_void_v<std::invoke_result_t<Run>>) {
      std::forward<Run>(run)();
      observation.finish();
      return;
    } else {
      auto result = std::forward<Run>(run)();
      observation.finish();
      return result;
    }
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

}
