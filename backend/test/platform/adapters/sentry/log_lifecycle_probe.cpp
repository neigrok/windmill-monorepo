#include "platform/adapters/mcp/CompositeToolHost.h"
#include "platform/adapters/mcp/McpServer.h"
#include "platform/adapters/sentry/ObservedTool.h"

#include <iostream>
#include <string>
#include <vector>

// A process that logs the way a tool process does (installToolObservability, ObservabilityLifetime): MCP over stdio
// whose one write tool, `probe_write`, refuses every call, so each call writes one completion line. It ends at stdin's
// end, and log_lifecycle_test.py reads what its log kept.
namespace {
using namespace wm;

struct RefusingHost : ToolHost {
  std::vector<ToolDeclaration> declareTools() const override {
    Json::Value descriptor(Json::objectValue);
    descriptor["name"] = "write";
    descriptor["description"] = "Refuses every call.";
    descriptor["inputSchema"]["type"] = "object";
    return {ToolDeclaration{descriptor, "probe", Access::write}};
  }
  ToolResult callTool(const std::string&, const Json::Value&, const ToolCaller&) override {
    return ToolResult::failure("write: refused.");
  }
};
}

int main() {
  using namespace wm;
  installToolObservability(true);
  ObservabilityLifetime lifetime;
  RefusingHost host;
  CompositeToolHost surface({{host, ""}});
  McpServer server(surface, windmillServerInfo(surface));
  const ToolCaller caller{UserId{"probe"}, ToolScope::everything()};
  std::string line;
  while (std::getline(std::cin, line)) {
    if (std::optional<Json::Value> response = server.handle(parse(line), caller)) std::cout << dump(*response) << "\n" << std::flush;
  }
  return 0;
}
