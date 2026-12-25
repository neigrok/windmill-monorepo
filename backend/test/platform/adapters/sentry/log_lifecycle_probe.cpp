#include "platform/adapters/sentry/LogTee.h"
#include "platform/application/ObservabilityLifetime.h"
#include "platform/application/WriteObservation.h"

#include <iostream>
#include <memory>
#include <string>

// A process that logs as the server does: every line of stdin is one refused write, so one completion line on stdout,
// and is acknowledged on stderr once it is logged. It ends at stdin's end, and log_lifecycle_test.py reads what its log
// kept.
int main() {
  using namespace wm;
  installLogTee(std::make_shared<SentryClient>("", "production", ""), logLevelFromEnv(nullptr));
  ObservabilityLifetime lifetime([] { stopLogTee(); });
  std::string line;
  while (std::getline(std::cin, line)) {
    {
      WriteObservation observation("probe.write", "platform", "probe");
      observation.finish("refused");
    }
    std::cerr << line << "\n" << std::flush;
  }
  return 0;
}
