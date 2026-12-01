#pragma once

#include "platform/adapters/json/JsonText.h"
#include "platform/domain/sync/Digest.h"

#include <cmath>

namespace wm::gym {

inline std::string gymRequestHash(const Json::Value& request) {
  return sync::sha256(dump(request)).hex();
}

inline std::string gymSetRequestHash(Json::Value request, const std::string& session) {
  request.removeMember("setNumber");
  request["sessionId"] = session;
  request["note"] = request.get("note", "");
  double weight = std::round(request["weightKg"].asDouble() * 100) / 100;
  request["weightKg"] = weight == 0 ? 0.0 : weight;
  return gymRequestHash(request);
}

// Whether a set's receipt holds this request. A receipt minted while a set could carry an RPE (sync registry 15 and
// before) hashed it in, at a tenth within 1 to 10, and a retry can no longer name one: such a receipt holds the request
// one of those ninety-one values completes.
inline bool gymSetReceiptHolds(const std::string& receipt, const Json::Value& request, const std::string& session) {
  if (receipt == gymSetRequestHash(request, session)) return true;
  Json::Value rated = request;
  for (int tenths = 10; tenths <= 100; ++tenths) {
    rated["rpe"] = tenths / 10.0;
    if (receipt == gymSetRequestHash(rated, session)) return true;
  }
  return false;
}

inline std::string gymImportRequestHash(const Json::Value& args) {
  Json::Value request(Json::objectValue);
  for (const char* field : {"id", "startedAt", "finishedAt", "routineId"})
    if (args.isMember(field)) request[field] = args[field];
  request["sets"] = Json::Value(Json::arrayValue);
  for (const Json::Value& set : args["sets"])
    request["sets"].append(gymSetRequestHash(set, args["id"].asString()));
  return gymRequestHash(request);
}

inline std::string gymCorrectionRequestHash(Json::Value args) {
  args.removeMember("sessionId");
  return gymRequestHash(args);
}

}
