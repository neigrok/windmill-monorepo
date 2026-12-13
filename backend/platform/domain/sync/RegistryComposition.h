#pragma once

#include "platform/domain/sync/Registry.h"

namespace wm::sync {

// §2.4 Product rails: from this version a server's hello names its composition, and a replica requires its own.
inline constexpr std::int64_t kHelloCompositionSchema = 17;

bool helloNamesComposition(const Registry& registry);

Json::Value composeRegistry(const Json::Value& manifest, const std::map<std::string, Json::Value>& documents);

}
