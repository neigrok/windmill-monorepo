#include "platform/roadmap_service/RoadmapCallSweep.h"

#include <trantor/utils/Logger.h>

#include <exception>
#include <string>

namespace wm::roadmap_service {

RoadmapCallSweep::RoadmapCallSweep(OwedRoadmapCalls& calls, RoadmapCallAttempts& attempts, Clock& clock)
    : calls_(calls), attempts_(attempts), clock_(clock) {}

void RoadmapCallSweep::start() {
  LOG_INFO << "roadmap service: each call owed to it is made until its answer ends it, every " << kPeriodSeconds
           << " s, plants and erasures each on a lane of their own";
  prompt_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::prompt); });
  plants_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::plants); });
  erasures_.start(kPeriodSeconds, kPeriodSeconds, [this] { pass(Lane::erasures); });
}

void RoadmapCallSweep::close() {
  stopping_ = true;
}

void RoadmapCallSweep::stop() {
  close();
  prompt_.stop();
  plants_.stop();
  erasures_.stop();
}

void RoadmapCallSweep::pass(Lane lane) {
  const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());

  if (lane == Lane::prompt)
    for (const std::string& kind : calls_.otherKindsDue(now))
      if (reportedKinds_.insert(kind).second)
        LOG_WARN << "roadmap service: owed calls of kind " << kind << ", which this backend does not call, are left "
                 << "for the backend that owes them";

  for (const OwedRoadmapCall& due : calls_.due(lane, now, kPerPass)) {
    if (stopping_) return;
    try {
      attempts_.attempt(due);
    } catch (const std::exception& error) {
      LOG_ERROR << "roadmap service: a pass ended at a " << std::string(kindName(due.kind))
                << " call, the store having failed under it: " << error.what();
      return;
    }
  }
}

}
