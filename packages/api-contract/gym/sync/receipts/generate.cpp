// Fills in `digests.json`: each case's request hashed by the C++ server's own code. README.md says how to run it.

#include "platform/adapters/json/JsonText.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "products/gym/sync/GymDoorHash.h"

#include <fstream>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>

namespace {

std::string hashed(const Json::Value& entry) {
  const std::string kind = entry["kind"].asString();
  const Json::Value& request = entry["request"];
  if (kind == "canonical") return wm::sync::sha256(wm::sync::jcs(request)).hex();
  if (kind == "set") return wm::gym::gymSetRequestHash(request, entry["session"].asString());
  if (kind == "import") return wm::gym::gymImportRequestHash(request);
  if (kind == "correction") return wm::gym::gymCorrectionRequestHash(request);
  throw std::runtime_error("no such kind: " + kind);
}

}

int main(int argc, char** argv) {
  if (argc != 2) {
    std::cerr << "usage: generate <digests.json>\n";
    return 2;
  }

  std::ifstream file(argv[1]);
  std::stringstream text;
  text << file.rdbuf();
  Json::Value cases = wm::sync::parseJson(text.str());

  for (Json::Value& entry : cases) {
    entry["hash"] = hashed(entry);
    // A set's receipt is asked whether it holds a repeat: `repeats` are requests under the hash above.
    if (!entry.isMember("repeats")) continue;
    for (Json::Value& repeat : entry["repeats"])
      repeat["holds"] = wm::gym::gymSetReceiptHolds(entry["hash"].asString(), repeat["request"], repeat["session"].asString());
  }

  Json::StreamWriterBuilder writer;
  writer["indentation"] = "  ";
  writer["precision"] = 17;
  writer["enableYAMLCompatibility"] = true;
  std::cout << Json::writeString(writer, cases) << "\n";
}
