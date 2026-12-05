#pragma once

#include "platform/adapters/mcp/McpServer.h"
#include "platform/ports/ToolHost.h"

#include <cstddef>
#include <map>
#include <string>
#include <vector>

namespace wm {

// One product's registration at the composition root: the host that serves its tools and the
// paragraph it wants in the initialize handshake.
struct ToolModule {
  ToolHost& host;
  std::string instructions;
};

// Every connected product's tools behind the single seam McpServer binds, and the grant gate: a
// name outside the caller's scope is refused here, naming the level that was not granted, and the
// same scope filters the catalog through ToolHost::listTools.
// Canonical names carry the product prefix; unambiguous local names remain compatibility aliases.
// A duplicate canonical name is a construction failure. A field a declaration names as read back
// is dropped, and then a key the schema does not declare, at any depth it closes, is refused before
// dispatch, named by its JSON path, so a misnamed argument is never dropped in silence.
class CompositeToolHost : public ToolHost {
public:
  explicit CompositeToolHost(const std::vector<ToolModule>& modules);

  std::vector<ToolDeclaration> declareTools() const override;
  std::vector<ToolRetirement> retiredTools() const override;
  ToolResult callTool(const std::string& name, const Json::Value& arguments,
                      const ToolCaller& caller) override;

  // The products actually served, in registration order — what `scopes_supported` is derived from.
  const std::vector<std::string>& products() const { return products_; }
  const std::string& instructions() const { return instructions_; }

private:
  struct Registered {
    ToolDeclaration declaration;
    ToolHost* host;
    std::string publicName;
  };

  std::map<std::string, std::string> referencesFor(const ToolHost& host) const;

  std::vector<Registered> tools_;
  std::map<std::string, std::size_t> byName_;  // tool name -> index into tools_, built once at boot
  std::map<std::string, ToolRetirement> retired_;  // consulted only after byName_ misses
  std::vector<std::string> products_;
  std::string instructions_;
};

// `build` is the deployed commit, carried in `serverInfo.version` as semver build metadata.
ServerInfo windmillServerInfo(const CompositeToolHost& tools, const std::string& build = "");

}
