#include "platform/product_services/CallSweep.h"

#include <trantor/utils/Logger.h>

#include <exception>
#include <string>

namespace wm::product_services {

CallSweep::CallSweep(ProductService service, OwedCalls& calls, CallAttempts& attempts, Clock& clock)
    : service_(service),
      calls_(calls),
      attempts_(attempts),
      clock_(clock),
      prompt_(productServiceName(service) + "-calls"),
      plants_(calledKinds(service, Lane::plants).empty()
                  ? nullptr
                  : std::make_unique<Heartbeat>(productServiceName(service) + "-plants")),
      erasures_(productServiceName(service) + "-erasures") {}

void CallSweep::start() {
  LOG_INFO << productServiceName(service_) << " service: each call owed to it is made until its answer ends it, every "
           << kPeriodSeconds << " s, " << (plants_ ? "plants and erasures each on a lane of their own"
                                                   : "erasures on a lane of their own");
  prompt_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::prompt); });
  if (plants_) plants_->start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::plants); });
  erasures_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::erasures); });
}

void CallSweep::close() {
  stopping_ = true;
}

void CallSweep::stop() {
  close();
  prompt_.stop();
  if (plants_) plants_->stop();
  erasures_.stop();
}

void CallSweep::pass(Lane lane) {
  const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());

  if (lane == Lane::prompt)
    for (const std::string& kind : calls_.otherKindsDue(service_, now))
      if (reportedKinds_.insert(kind).second)
        LOG_WARN << productServiceName(service_) << " service: owed calls of kind " << kind
                 << ", which this backend does not call, are left for the backend that owes them";

  for (const OwedCall& due : calls_.due(service_, lane, now, kPerPass)) {
    if (stopping_) return;
    try {
      attempts_.attempt(due);
    } catch (const std::exception& error) {
      LOG_ERROR << productServiceName(service_) << " service: a pass ended at a " << std::string(kindName(due.kind))
                << " call, the store having failed under it: " << error.what();
      return;
    }
  }
}

}
