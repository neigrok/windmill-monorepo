#include "platform/adapters/mcp/CompositeToolHost.h"
#include "platform/adapters/mcp/McpServer.h"
#include "products/roadmap/adapters/mcp/RoadmapResources.h"
#include "test/platform/adapters/mcp/OutputSchema.h"
#include "test/products/roadmap/adapters/mcp/DoorHarness.h"

#include "test/testing.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <fstream>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

using namespace wm;
using namespace wm::test;

namespace {

// A step as its author wrote it: the account that calls, with its grants, and the JSON-RPC method and params it sends.
struct Step {
  Json::Value caller;
  std::string method;
  Json::Value params;
  std::string written;  // `"caller":…,"method":…,"params":…`, spelled as the line spells them

  std::string tool() const { return method == "tools/call" ? params["name"].asString() : method; }
};

// packages/api-contract/roadmap/mcp/transcript.jsonl: the fixture's line, then one line per step (README.md there). A
// replay writes the fixture, each step's number and each answer, and keeps what the author wrote of every step.
class Transcript {
public:
  explicit Transcript(const std::string& text) {
    std::istringstream lines(text);
    std::string line;
    std::getline(lines, line);
    for (int number = 2; std::getline(lines, line); ++number) {
      const std::string where = "transcript line " + std::to_string(number);
      const std::optional<Json::Value> parsed = parseWhole(line);
      if (!parsed || !parsed->isObject()) throw std::runtime_error(where + " is not one JSON object");
      const Json::Value& step = *parsed;
      if (!step["caller"].isObject()) throw std::runtime_error(where + " holds no \"caller\" object");
      if (!step["method"].isString()) throw std::runtime_error(where + " holds no \"method\" string");
      if (!step["params"].isObject()) throw std::runtime_error(where + " holds no \"params\" object");

      const auto written = [&](const char* key) {
        const Json::Value& value = step[key];
        return line.substr(value.getOffsetStart(), value.getOffsetLimit() - value.getOffsetStart());
      };
      steps_.push_back(Step{step["caller"], step["method"].asString(), step["params"],
                            "\"caller\":" + written("caller") + ",\"method\":" + written("method") +
                                ",\"params\":" + written("params")});
    }
  }

  const std::vector<Step>& steps() const { return steps_; }

  // The transcript holding this fixture and these answers, one per step.
  std::string text(const Json::Value& fixture, const std::vector<std::string>& answers) const {
    std::string text = "{\"fixture\":" + dump(fixture) + "}\n";
    for (std::size_t index = 0; index < steps_.size(); ++index)
      text += "{\"step\":" + std::to_string(index) + "," + steps_[index].written +
              ",\"answer\":" + dump(Json::Value(answers[index])) + "}\n";
    return text;
  }

  // Where two texts of this transcript first part: the line, the step and its tool, and each text around the first byte
  // they differ at.
  std::string firstDifference(const char* oneName, const std::string& one, const char* otherName,
                              const std::string& other) const {
    std::istringstream oneLines(one);
    std::istringstream otherLines(other);
    std::string oneLine;
    std::string otherLine;
    for (std::size_t line = 0;; ++line) {
      const bool hasOne = static_cast<bool>(std::getline(oneLines, oneLine));
      const bool hasOther = static_cast<bool>(std::getline(otherLines, otherLine));
      if (!hasOne && !hasOther) return "nowhere";
      if (hasOne && hasOther && oneLine == otherLine) continue;

      if (!hasOne) oneLine = "<end of transcript>";
      if (!hasOther) otherLine = "<end of transcript>";
      const std::size_t at = std::mismatch(oneLine.begin(), oneLine.end(), otherLine.begin(), otherLine.end()).first -
                             oneLine.begin();
      const std::size_t from = at > 100 ? at - 100 : 0;
      std::string where = "line " + std::to_string(line + 1);
      if (line == 0) where += ", the fixture,";
      if (line > 0 && line <= steps_.size())
        where += ", step " + std::to_string(line - 1) + " (" + steps_[line - 1].tool() + "),";
      return where + " at byte " + std::to_string(at) + "\n    " + oneName + ": " + oneLine.substr(from, 200) +
             "\n    " + otherName + ": " + otherLine.substr(from, 200);
    }
  }

private:
  std::vector<Step> steps_;
};

// The world every replay starts from, read off the harness before the first step, in the product's words (README.md,
// The fixture). Copies of its clock and its token generator tell what they answer next, and leave the originals as
// they are.
Json::Value fixtureOf(DoorHarness& harness) {
  const Json::Value state = harness.world.dump();
  Json::Value fixture(Json::objectValue);

  fixture["accounts"] = Json::Value(Json::arrayValue);
  for (const std::string& alias : state["accounts"].getMemberNames()) {
    Json::Value account(Json::objectValue);
    account["id"] = harness.world.account(alias).str();
    account["name"] = state["accounts"][alias]["name"];
    fixture["accounts"].append(account);
  }

  fixture["roadmaps"] = Json::Value(Json::arrayValue);
  for (const std::string& key : state["scopes"].getMemberNames()) {
    const Json::Value& scope = state["scopes"][key];
    if (scope["kind"].asString() != "tree") continue;
    const std::string id = key.substr(key.find(':') + 1);
    const std::string owner = scope["owner"].asString();
    Json::Value roadmap(Json::objectValue);
    roadmap["id"] = id;
    roadmap["owner"] = harness.world.account(owner).str();
    for (const Json::Value& row : state["rows"]["acct:" + owner + "/roadmap"])
      if (row["t"].asString() == "tree" && row["id"].asString() == id) roadmap["createdAt"] = row["rc"];
    roadmap["seq"] = scope["seq"];
    roadmap["removedKinds"] = Json::Value(Json::arrayValue);
    for (const Json::Value& row : state["rows"][key]) {
      const std::string type = row["t"].asString();
      if (type == "meta") {
        roadmap["title"] = row["f"]["title"][0];
        continue;
      }
      if (type == "kind" && row["life"][0].asString() == "dead") {
        roadmap["removedKinds"].append(row["id"]);
        continue;
      }
      throw std::runtime_error("the fixture states a roadmap's title and removed kinds alone, and " + key +
                               " holds a " + type + " record it cannot state");
    }
    fixture["roadmaps"].append(roadmap);
  }

  StepClock clock = harness.clock;
  const std::uint64_t now = clock.nowMs();
  fixture["clock"]["nowMs"] = Json::UInt64(now);
  fixture["clock"]["stepMs"] = Json::UInt64(clock.nowMs() - now);

  HexTokens tokens = harness.tokens;
  fixture["nextRoadmapId"] = "t_" + tokens.mint().digest.substr(0, 16);

  fixture["appOrigin"] = harness.appOrigin;
  return fixture;
}

// Where a value carries a fractional number, reading a string that holds JSON as the JSON it holds: two toolchains may
// write a fraction's digits apart, so no answer carries one (README.md, Lines).
std::optional<std::string> fractionIn(const Json::Value& value, const std::string& path) {
  if (value.type() == Json::realValue && std::trunc(value.asDouble()) != value.asDouble()) return path + " = " + dump(value);
  if (value.isString()) {
    const std::optional<Json::Value> held = parseWhole(value.asString());
    if (held && (held->isObject() || held->isArray())) return fractionIn(*held, path);
  }
  if (value.isObject())
    for (const std::string& key : value.getMemberNames())
      if (std::optional<std::string> found = fractionIn(value[key], path + "." + key)) return found;
  if (value.isArray())
    for (Json::ArrayIndex index = 0; index < value.size(); ++index)
      if (std::optional<std::string> found = fractionIn(value[index], path + "[" + std::to_string(index) + "]"))
        return found;
  return std::nullopt;
}

// Every step played in order over a fresh harness, through the server a client reaches: roadmap's tools behind the
// composite's names and grant gate. Each answer is the JSON-RPC result as the server writes it.
std::string replay(const Transcript& transcript) {
  DoorHarness harness;
  const Json::Value fixture = fixtureOf(harness);
  CompositeToolHost tools({{harness.tools, roadmapInstructions()}});
  McpServer server(tools, windmillServerInfo(tools), roadmapResources());

  // The clock stands while a step runs and moves between two, so an instant an answer carries is its step's, however
  // many times a server reads its clock.
  const std::uint64_t stepMs = std::exchange(harness.clock.tickMs, 0);

  std::vector<std::string> answers;
  for (const Step& step : transcript.steps()) {
    Json::Value request(Json::objectValue);
    request["jsonrpc"] = "2.0";
    request["id"] = Json::UInt64(answers.size());
    request["method"] = step.method;
    request["params"] = step.params;
    const ToolCaller caller{UserId{step.caller["account"].asString()}, parseToolScope(step.caller["scope"].asString())};
    const std::optional<Json::Value> reply = server.handle(request, caller);
    if (!reply || !reply->isMember("result"))
      throw std::runtime_error("step " + std::to_string(answers.size()) + " (" + step.tool() + ") was answered " +
                               (reply ? dump(*reply) : "nothing") + ", where a step is answered a result");

    const Json::Value& result = (*reply)["result"];
    if (const std::optional<std::string> fraction = fractionIn(result, "result"))
      throw std::runtime_error("step " + std::to_string(answers.size()) + " (" + step.tool() +
                               ") answers a fractional number, " + *fraction + ", which no answer carries");
    if (step.method == "tools/call") {
      ToolResult answered;
      answered.content = result["content"];
      answered.structured = result["structuredContent"];
      answered.isError = result["isError"].asBool();
      checkStructuredContent(tools, step.tool(), answered, __FILE__, __LINE__);
    }
    answers.push_back(dump(result));
    harness.clock.ms += stepMs;
  }
  return transcript.text(fixture, answers);
}

std::string readFile(const std::string& path) {
  std::ifstream stream(path, std::ios::binary);
  std::stringstream buffer;
  buffer << stream.rdbuf();
  return buffer.str();
}

void writeFile(const std::string& path, const std::string& text) {
  std::ofstream stream(path, std::ios::binary | std::ios::trunc);
  stream << text;
}

}

// Roadmap's MCP contract is data both servers replay (packages/api-contract/roadmap/mcp/README.md): two replays answer
// alike, and every line is the transcript's byte for byte. WM_REGEN_WIRE_CORPUS=1 writes the replay over the transcript,
// and that run fails on purpose.
TEST(mcp_the_transcript_replays_through_the_server_byte_for_byte) {
  const std::string path = WM_ROADMAP_MCP_TRANSCRIPT;
  const std::string written = readFile(path);
  if (written.empty()) {
    ::testing::fail(("no transcript at " + path).c_str(), __FILE__, __LINE__);
    return;
  }
  const Transcript transcript(written);

  const std::string replayed = replay(transcript);
  const std::string again = replay(transcript);
  if (replayed != again) {
    const std::string said = "two replays of the transcript answer apart, first at " +
                             transcript.firstDifference("first ", replayed, "second", again);
    ::testing::fail(said.c_str(), __FILE__, __LINE__);
    return;
  }

  if (std::getenv("WM_REGEN_WIRE_CORPUS")) {
    writeFile(path, replayed);
    const std::string said = "wrote the replay over " + path + " (" + std::to_string(replayed.size()) +
                             " bytes): review the difference, then clear WM_REGEN_WIRE_CORPUS and run again";
    ::testing::fail(said.c_str(), __FILE__, __LINE__);
    return;
  }

  if (replayed != written) {
    const std::string said = "the MCP wire departs from the transcript at " +
                             transcript.firstDifference("transcript", written, "replayed  ", replayed) +
                             "\n  If the change is meant, regenerate with WM_REGEN_WIRE_CORPUS=1 and review the difference.";
    ::testing::fail(said.c_str(), __FILE__, __LINE__);
  }
}
