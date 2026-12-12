#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/ports/Retention.h"
#include "platform/ports/SweepMutex.h"

#include <trantor/utils/Logger.h>

#include <string>
#include <utility>

namespace wm {

// The pass that deletes rows nobody owns once their window is over. It takes the fleet lock to
// avoid duplicated work, not for correctness.
class RetentionSweep {
public:
  RetentionSweep(RetentionStore& store, SweepMutex& mutex, Clock& clock, RetentionWindows windows)
      : store_(store), mutex_(mutex), clock_(clock), windows_(std::move(windows)) {}

  // Armed a few minutes past boot, then hourly: a crash-looping process must not delete on every
  // restart.
  void start() {
    LOG_INFO << "retention: events " << window(windows_.eventDays) << ", feedback "
             << window(windows_.feedbackDays) << ", server errors " << window(windows_.serverErrorDays)
             << ", expired oauth codes/tokens, sign-in credentials and apple revokes collected, up to "
             << windows_.batch << " rows per table per pass";
    heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { run(); });
  }

  void stop() { heartbeat_.stop(); }

  RetentionReport run() {
    WriteObservation observation{"platform.retention", "platform", "background"};
    WriteContext context{observation};
    try {
      RetentionReport report;
      const bool ran = mutex_.underSweepLock([&] { report = store_.purge(windows_, clock_.nowMs()); });
      if (!ran || report.rows() == 0) { observation.skip(); return report; }
      observation.wrote();
      LOG_INFO << "retention: removed " << report.events << " events, " << report.feedback
               << " feedback, " << report.serverErrors << " server errors, " << report.oauthCodes
               << " oauth codes, " << report.oauthTokens << " oauth tokens, " << report.oauthClients
               << " unattached oauth clients, " << report.signInLinks << " sign-in links, "
               << report.appleTickets << " apple tickets, " << report.accountClosures << " account closure receipts, "
               << report.appleRevokes << " apple revokes given up after 30 days owed";
      if (report.appleRevokes > 0)
        LOG_WARN << "retention: gave up " << report.appleRevokes
                 << " apple revokes Apple did not take in 30 days owed, their authorizations left to Apple";
      observation.finish();
      return report;
    } catch (const std::exception& error) {
      observation.fail(error);
      throw;
    } catch (...) {
      observation.failUnknown();
      throw;
    }
  }

private:
  static constexpr double kFirstTickSeconds = 300;
  static constexpr double kPeriodSeconds = 3600;

  static std::string window(int days) {
    if (days <= 0) return "kept forever";
    return "kept " + std::to_string(days) + "d";
  }

  RetentionStore& store_;
  SweepMutex& mutex_;
  Clock& clock_;
  RetentionWindows windows_;
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"retention"};
};

}
