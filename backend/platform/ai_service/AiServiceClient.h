#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ai_passes/AiPasses.h"
#include "platform/ai_service/AiText.h"
#include "platform/application/FailureWindow.h"
#include "platform/ports/Clock.h"
#include "platform/ports/FailureReporter.h"

#include <cstdint>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <string>

namespace wm {

// The backend's client of the AI service's public text door (ai-service.md §6.1, §6.2), at the service's address inside
// the deployment, never through the proxy. Every call is an account's background work under a server pass the backend
// signs for that account (§3), each pass kept for half its lifetime. A call blocks its caller until it ends: it connects
// within kConnectSeconds, counts a stream silent for kSilentSeconds as broken (the service sends a heartbeat every
// 15 s), and gives up on an answer kDeadlineSeconds after it began, past the service's own 600 s on a call.
//
// A call is asked once more under the same callId and body when its stream breaks before `ended` or `failed`, or when
// nothing connected (§6.4), and once more under a pass signed again when the service answers `pass_expired` (§4).
// Every call logs one `ai_text_call` line: its operation and label, how it ended, how many times it was asked and how
// long it took, and never a prompt, an answer, a pass or a callId. A call the service gave no answer to is that line
// alone; once calls have gone unanswered for kUnansweredReportMs with none answered between, the next is reported as
// `ai_service.unreachable`, at most once in FailureWindow's window, so a service that is down or an address that is
// wrong is seen while a blip, or a deploy restarting the service, stays a line.
//
// A question for an account whose answer for its feature is not on ends `feature_unasked` or `feature_off`, unasked.
class AiServiceClient : public AiText {
public:
  // `url` is the service's origin, http or https; any other throws std::invalid_argument.
  AiServiceClient(std::string url, std::shared_ptr<const AiPasses> passes, std::shared_ptr<AiConsentRepository> consent,
                  Clock& clock, FailureReporter& reporter);

  TextAnswer ask(const UserId& account, const TextQuestion& question) override;

  static constexpr long kConnectSeconds = 5;
  static constexpr long kSilentSeconds = 60;
  static constexpr long kDeadlineSeconds = 660;
  static constexpr std::uint64_t kPassKeptMs = kAiPassLifetimeMs / 2;
  static constexpr std::uint64_t kUnansweredReportMs = 15 * 60 * 1000;

private:
  struct KeptPass {
    std::string pass;
    std::uint64_t signedAtMs = 0;
  };

  // The account's kept pass while it is younger than kPassKeptMs, or else one signed now.
  std::string keptPass(const UserId& account);
  // A pass signed now and kept in place of the account's last. Signing drops every kept pass past its time.
  std::string signedPass(const UserId& account);

  std::string url_;
  std::shared_ptr<const AiPasses> passes_;
  std::shared_ptr<AiConsentRepository> consent_;
  Clock& clock_;
  std::mutex lock_;
  std::map<std::string, KeptPass> kept_;
  std::optional<std::uint64_t> unansweredSinceMs_;
  FailureWindow unreachable_;
};

}
