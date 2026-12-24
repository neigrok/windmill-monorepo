#pragma once

#include "platform/domain/ProductService.h"

#include <set>
#include <string>
#include <vector>

namespace wm {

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

  // The scope a grant asked for with `asked` is stored with: `asked` itself, and for one that names nothing every scope
  // of today by name, so a product that joins later stays closed to it.
  std::string grantedScope(const std::string& asked) const;

private:
  std::string uri_;
  std::set<ProductService> products_;
};

}
