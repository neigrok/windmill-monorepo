#include "platform/application/sync/ServerCall.h"

#include "platform/application/WriteObservation.h"
#include "platform/domain/sync/Wire.h"

#include <utility>
#include <atomic>
#include <chrono>

namespace wm::sync {

namespace {

Digest256 callDigest(const std::string& tool, const Json::Value& args) {
  Json::Value call(Json::objectValue);
  call["tool"] = tool;
  call["args"] = args;
  return intentDigest(call);
}

std::string serverGesture() {
  static std::atomic<std::uint64_t> next{0};
  const auto now = std::chrono::steady_clock::now().time_since_epoch().count();
  return "server-" + std::to_string(now) + "-" + std::to_string(++next);
}

}

ServerCall::ServerCall(Admission& admission, SyncStore& store, UserId account, std::optional<std::string> requestId, const std::string& tool,
                       const Json::Value& args, std::string product)
    : admission_(admission), store_(store), account_(std::move(account)), requestId_(std::move(requestId)), digest_(callDigest(tool, args)),
      gestureId_(requestId_.value_or(serverGesture())), product_(std::move(product)) {}

ServerCall::ServerCall(Admission& admission, SyncStore& store, UserId account, std::string product)
    : admission_(admission), store_(store), account_(std::move(account)), gestureId_(serverGesture()),
      product_(std::move(product)) {}

AdmitOutcome ServerCall::admit(Json::Value intent, Ms serverNow) {
  ++k_;
  intent["gestureId"] = gestureId_;
  if (!requestId_) return admission_.admit(ServerOrigin{account_, std::nullopt}, intent, serverNow);
  if (!isRequestId(*requestId_)) {
    WriteObservation invalid("sync.server_call.admit", product_, "server-origin");
    invalid.finish("invalid");
    return CallAnswered{refusedResult(Refused{code::invalid, {}})};
  }
  intent["gestureId"] = *requestId_;
  const AdmitOutcome outcome = admission_.admit(ServerOrigin{account_, CallPart{*requestId_, k_, digest_, !ran_}}, intent, serverNow);
  if (const Replayed* replayed = std::get_if<Replayed>(&outcome)) return Admitted{replayed->result};
  ran_ = ran_ || std::holds_alternative<Admitted>(outcome);
  return outcome;
}

AdmitOutcome ServerCall::admitBuilt(Json::Value scopeIntent, Ms serverNow, const Admission::ReadingBuilder& builder) {
  return admitBuiltBy(std::move(scopeIntent), serverNow, builder);
}

AdmitOutcome ServerCall::admitBuilt(Json::Value scopeIntent, Ms serverNow, const Admission::LockedBuilder& builder) {
  return admitBuiltBy(std::move(scopeIntent), serverNow, builder);
}

template <typename Build>
AdmitOutcome ServerCall::admitBuiltBy(Json::Value scopeIntent, Ms serverNow, const std::function<std::optional<Json::Value>(Build&)>& builder) {
  ++k_;
  if (requestId_ && !isRequestId(*requestId_)) {
    WriteObservation invalid("sync.server_call.admit", product_, "server-origin");
    invalid.finish("invalid");
    return CallAnswered{refusedResult(Refused{code::invalid, {}})};
  }
  scopeIntent["gestureId"] = gestureId_;
  const std::function<std::optional<Json::Value>(Build&)> build = [&](Build& run) -> std::optional<Json::Value> {
    auto built = builder(run);
    if (built) (*built)["gestureId"] = gestureId_;
    return built;
  };
  if (!requestId_) return admission_.admitBuilt(ServerOrigin{account_, std::nullopt}, scopeIntent, serverNow, build);
  const AdmitOutcome outcome = admission_.admitBuilt(ServerOrigin{account_, CallPart{*requestId_, k_, digest_, !ran_}}, scopeIntent, serverNow, build);
  if (const Replayed* replayed = std::get_if<Replayed>(&outcome)) return Admitted{replayed->result};
  ran_ = ran_ || std::holds_alternative<Admitted>(outcome);
  return outcome;
}

void ServerCall::finish(const Json::Value& result, Ms serverNow) {
  if (!requestId_ || !isRequestId(*requestId_)) return;
  observeWrite("sync.server_call.finish", product_, "server-origin", [&] {
    std::unique_ptr<SyncTxn> txn = store_.begin(TxnMode::write);
    store_.lockRequest(*txn, account_, *requestId_);
    const std::optional<RequestRow> call = store_.request(*txn, account_, *requestId_);
    if (!call || call->digest != digest_ || !call->running) return;
    store_.putRequest(*txn, account_, RequestRow{*requestId_, digest_, false, result, serverNow});
    txn->commit();
  });
}

}
