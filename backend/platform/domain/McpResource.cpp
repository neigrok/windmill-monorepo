#include "platform/domain/McpResource.h"

#include "platform/domain/OAuth.h"
#include "platform/domain/ToolScope.h"

#include <utility>

namespace wm {

McpResource::McpResource(std::string uri, std::set<ProductService> products)
    : uri_(std::move(uri)), products_(std::move(products)) {}

bool McpResource::namedBy(const std::string& resource) const {
  return resource.empty() || audienceMatches(resource, uri_);
}

std::vector<std::string> McpResource::scopes() const {
  std::vector<std::string> scopes;
  for (const ProductService product : products_)
    for (const Access access : kAccessLevels) scopes.push_back(productServiceName(product) + ":" + toString(access));
  return scopes;
}

std::string McpResource::grantedScope(const std::string& asked) const {
  if (!scopeWords(asked).empty()) return asked;

  std::string everyScope;
  for (const std::string& scope : scopes()) everyScope += (everyScope.empty() ? "" : " ") + scope;
  return everyScope;
}

}
