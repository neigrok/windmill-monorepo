#pragma once

#include "platform/adapters/http/ReplyWait.h"
#include "platform/domain/AiFuse.h"
#include "platform/ports/AiUsageRepository.h"
#include "products/journal/ports/Transcriber.h"

#include <json/json.h>
#include <trantor/net/EventLoopThread.h>

#include <chrono>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <optional>
#include <string>

namespace wm {

class AiCallBudget;

constexpr const char* kOpenAiBaseUrl = "https://api.openai.com";

// The most one request to `model` can bill, held while it runs: the model's documented maximum
// audio duration priced at its duration rate. A take's size bounds nothing — a lower bitrate packs
// more seconds into the same bytes — so the model's own limit is the bound. None for a model this
// does not know.
std::optional<long long> transcriptionCeilingNanos(const std::string& model);

// What the reply's `usage` says the request cost: the audio duration the vendor billed, rounded up
// to whole seconds at the model's duration rate. None when the object is absent, is not duration
// usage, carries an invalid duration, or names a model this cannot price.
std::optional<long long> transcriptionActualNanos(const std::string& model, const Json::Value& usage);

// OpenAI's transcription endpoint on a private event loop: the calling thread returns and `done` fires on this loop,
// so no drogon handler thread is parked. The audio is used for one request and dropped; neither it nor the
// transcript is logged. With the AI allowance ledger (`budget`) a take holds its model's ceiling on a Windmill One
// grant before any audio leaves and settles at what the vendor billed; configured() then also requires a model it
// can price. A take the vendor has not answered within `vendorWait` fails as an ambiguous send; the route's reply
// waits on it, so it is kVendorReplyWait (ReplyWait.h). stop() lets takes still with the vendor answer and settle, for
// a bounded time, before the loop ends. The fuse, the sink and the budget default to null, the no-op.
class OpenAiTranscriber : public Transcriber {
 public:
  ~OpenAiTranscriber() { stop(); }
  void stop();

  explicit OpenAiTranscriber(std::string apiKey, std::string model = "gpt-transcribe",
                             std::shared_ptr<AiFuse> fuse = nullptr,
                             std::shared_ptr<UsageSink> usage = nullptr,
                             std::shared_ptr<AiCallBudget> budget = nullptr,
                             std::string baseUrl = kOpenAiBaseUrl,
                             std::chrono::seconds vendorWait = kVendorReplyWait);

  bool configured() const override;
  void transcribe(const UserId& user, const std::string& audio, const std::string& mimeType,
                  std::function<void(Transcription)> done) override;

 private:
  std::string apiKey_;
  std::string model_;
  std::shared_ptr<AiFuse> fuse_;
  std::shared_ptr<UsageSink> usage_;
  std::shared_ptr<AiCallBudget> budget_;
  std::string baseUrl_;
  std::chrono::seconds vendorWait_;
  std::mutex takesMutex_;
  std::condition_variable takesSettled_;
  int takesWithVendor_ = 0;
  std::once_flag stopped_;
  trantor::EventLoopThread loop_;
};

}
