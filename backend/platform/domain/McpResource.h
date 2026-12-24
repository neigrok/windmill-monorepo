#pragma once

#include "platform/domain/ProductService.h"
#include "platform/domain/ToolScope.h"

#include <optional>
#include <set>
#include <string>
#include <vector>

namespace wm {

// A scope as it is stored: words of McpResource::scopes(), each once, and at least one. McpResource alone makes one, so
// the scope a request asks for never passes for the one it is granted.
class GrantedScope {
public:
  const std::string& words() const { return words_; }

private:
  friend class McpResource;
  explicit GrantedScope(const std::vector<std::string>& words);

  std::string words_;
};

// The one MCP resource agents connect to, and the products whose services answer behind it (agents-gateway.md D-8):
// every token is bound to it, and the scopes there are to grant are those products'.
class McpResource {
public:
  McpResource(std::string uri, std::set<ProductService> products);

  const std::string& uri() const { return uri_; }
  const std::set<ProductService>& products() const { return products_; }

  // Whether a request that names `resource` asks for this one: by its URI, by its bare origin, or by naming none, since
  // there is no other.
  bool namedBy(const std::string& resource) const;

  // Each level of each product, `<product>:<level>`, in the order read, write, delete.
  std::vector<std::string> scopes() const;
  GrantedScope everyScope() const;

  // What a request for `asked` is granted: the scopes of today it names, and where it names nothing every one of them, so
  // a product that joins later stays closed to it either way. nullopt where it names something and none of it is a scope
  // of today.
  std::optional<GrantedScope> grantedScope(const std::string& asked) const;

  // The scopes of today that `scope` allows, and nullopt where it allows none.
  std::optional<GrantedScope> writtenScope(const ToolScope& scope) const;

private:
  std::string uri_;
  std::set<ProductService> products_;
};

}
