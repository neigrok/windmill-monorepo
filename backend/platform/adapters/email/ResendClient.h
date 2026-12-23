#pragma once

#include <mutex>

#include "platform/domain/Auth.h"

#include <json/json.h>
#include <trantor/net/EventLoopThread.h>

#include <functional>
#include <string>

namespace wm {

// Resend substitutes template variables raw ({{{ }}} — no escaping tier), so any user-authored
// text must shed markup before it becomes a variable. Stripping angle brackets is sufficient ONLY
// while the templates keep such variables in text-content positions — never attributes, never URLs
// (pinned in emails/magic-link-fork.html).
std::string emailSafeTitle(const std::string& title);

// The exact JSON Resend's /emails receives.
Json::Value resendEmailBody(const std::string& from, const std::string& to,
                            const std::string& templateId, const Json::Value& variables);

// The neutral Resend transport: POST a rendered template (a template id and its variables) to
// Resend's HTTP API on a private event-loop thread. `done` fires from that
// loop — true on a 2xx, false on any failure or timeout.
class ResendClient {
public:
  ~ResendClient() { stop(); }
  void stop() {
    std::call_once(stopped_, [this] {
      loop_.run();
      auto* loop = loop_.getLoop();
      loop->queueInLoop([loop] { loop->quit(); });
      loop_.wait();
    });
  }

  ResendClient(std::string apiKey, std::string from, std::string baseUrl = "https://api.resend.com");

  void send(const Email& to, const std::string& templateId, const Json::Value& variables,
            std::function<void(bool)> done);

private:
  std::string apiKey_;
  std::string from_;
  std::string baseUrl_;
  std::once_flag stopped_;
  trantor::EventLoopThread loop_;
};

}
