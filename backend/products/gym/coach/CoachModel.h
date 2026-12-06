#pragma once

#include "platform/adapters/llm/AnthropicClient.h"
#include "products/gym/coach/Turn.h"

#include <charconv>
#include <functional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>

// The vendor edge of a turn (gym_coach.md §4.2, §7.1): one metered model call per round, admitted
// against the seat's USD allowance before dispatch and settled after. Tests substitute a scripted
// model; the server wires the Anthropic one.

namespace wm::gym::coach {

// The model a bound seat's turn runs on, under the output ceiling COACH_MAX_OUTPUT_TOKENS sets.
constexpr const char* kCoachModel = "claude-opus-5";
constexpr const char* kCoachEffort = "medium";
constexpr int kCoachMaxOutputTokens = 2000;

// An anonymous seat's turn runs on the anonymous onboarding model, under its effort and output ceiling.
constexpr const char* kCoachAnonymousModel = "claude-sonnet-5";
constexpr const char* kCoachAnonymousEffort = "low";
constexpr int kCoachAnonymousMaxOutputTokens = 2000;

// COACH_MAX_OUTPUT_TOKENS read: unset or empty is the default; anything but an integer from 1024 to
// 8000 stops the start.
inline int coachMaxOutputTokens(const char* configured) {
  if (!configured || !*configured) return kCoachMaxOutputTokens;
  const std::string_view value{configured};
  int tokens = 0;
  const auto parsed = std::from_chars(value.data(), value.data() + value.size(), tokens);
  if (parsed.ec != std::errc{} || parsed.ptr != value.data() + value.size() || tokens < 1024 || tokens > 8000)
    throw std::invalid_argument("COACH_MAX_OUTPUT_TOKENS must be an integer from 1024 to 8000");
  return tokens;
}

// B-2: the model a seat's turn runs on. An anonymous seat takes the onboarding model under its
// effort and output ceiling, so every round fits the lifetime allowance; a bound seat takes the
// Coach model under the configured ceiling. The reservation stays adaptive down to 1,024 tokens.
struct SeatModel {
  std::string model;
  std::string effort;
  int maxOutputTokens = 0;
};

inline SeatModel seatModel(Seat seat, int coachMaxOutputTokens) {
  if (seat == Seat::anon) return {kCoachAnonymousModel, kCoachAnonymousEffort, kCoachAnonymousMaxOutputTokens};
  return {kCoachModel, kCoachEffort, coachMaxOutputTokens};
}

struct CoachModel {
  virtual ~CoachModel() = default;
  virtual bool configured() const = 0;
  // The call a turn's loop invokes once per round. `text` receives the visible text of the reply
  // in flight, whole so far; `continueRun` is asked while it streams; `refused` names the code of
  // a round the allowance, the fuse or the vendor refused, and the loop then ends the turn on it.
  virtual ModelCall open(const TurnPrincipal& principal, const std::string& turnId,
                         std::function<void(const std::string&)> text, std::function<bool()> continueRun,
                         std::function<void(const std::string&)> refused) = 0;
};

}
