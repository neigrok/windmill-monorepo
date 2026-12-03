#include "platform/adapters/clock/SystemClock.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/PgSyncStore.h"
#include "platform/adapters/sentry/ObservedTool.h"
#include "platform/infra/SyncProducts.h"
#include "products/roadmap/adoption/PgAdoption.h"

#include <cstdio>
#include <cstdlib>
#include <exception>
#include <memory>
#include <set>
#include <string>

namespace {

using namespace wm;
using namespace wm::roadmap::adoption;

constexpr const char* kUsage = "usage: windmill_roadmap_seed_demo, with DATABASE_URL set\n";
constexpr const char* kFailed = "The demo was not seeded; nothing was written.\n";

// What the seeding did: `present` where the engine holds the demo already, `seeded` where it adopted it; `noSource` where
// the database holds no demo rows to adopt, and `stops` where its rows cannot be adopted as they stand.
struct Seeding {
  std::string verdict;
  Tally counts;

  bool passed() const { return verdict == "present" || verdict == "seeded"; }

  Json::Value toJson() const {
    Json::Value line(Json::objectValue);
    line["verdict"] = verdict;
    line["counts"] = counts.toJson();
    return line;
  }
};

// The public demo, adopted from the rows db/schema.sql seeds where the engine holds no record of it; one it holds, alive
// or deleted, is never written again.
Seeding seed(PgAdoption& adoption) {
  if (adoption.adopted(kDemoRoadmap)) return Seeding{.verdict = "present"};
  const Survey survey(adoption.oldTables(), Expectation{{kDemoRoadmap}, static_cast<sync::Ms>(SystemClock{}.nowMs())});
  const Plan planned = plan(survey, std::set<std::string>{kDemoRoadmap});
  Seeding seeding{.verdict = "stops"};
  seeding.counts += planned.stops;
  if (planned.stopped()) return seeding;
  if (planned.owners.empty()) return Seeding{.verdict = "noSource"};
  if (!adoption.houseStands()) {
    seeding.counts.add("stop.houseAddressTaken");
    return seeding;
  }
  for (const OwnerPlan& owner : planned.owners) seeding.counts.add("adopted.roadmaps", adoption.write(owner).adopted);
  seeding.verdict = "seeded";
  return seeding;
}

}

// Seeds the public demo into the engine on a database that does not hold it (products/roadmap/adoption/README.md),
// printing one JSON line on stdout, its verdict and counts, and one write line on stderr. Exit 0 when the demo stands
// in the engine, 3 when it could not be seeded, 2 without DATABASE_URL, 1 on a failure.
int main(int argc, char**) {
  installToolObservability(true);
  ObservabilityLifetime lifetime;
  const char* url = std::getenv("DATABASE_URL");
  if (argc != 1 || !url || !*url) {
    std::fputs(kUsage, stderr);
    return 2;
  }
  setenv("PGCONNECT_TIMEOUT", "10", 0);
  WriteObservation observation("roadmap.seed-demo", "roadmap", "tool");
  try {
    const auto pool = std::make_shared<PgPool>(url, 2);
    const std::shared_ptr<sync::SyncCatalog> catalog = sync::productCatalog(sync::RoadmapServing::served);
    sync::PgSyncStore store(pool, sync::Limits{}.lockTimeoutMs);
    PgAdoption adoption(pool, *catalog, store);
    const Seeding seeding = seed(adoption);
    std::printf("%s\n", dump(seeding.toJson()).c_str());
    std::fflush(stdout);
    if (!seeding.passed()) {
      observation.finish(seeding.verdict);
      return 3;
    }
    observation.succeed(seeding.verdict);
    return 0;
  } catch (const std::exception& error) {
    std::fputs(kFailed, stderr);
    observation.fail(error);
    return 1;
  }
}
