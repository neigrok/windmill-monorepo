#include "platform/domain/McpResource.h"

#include "platform/domain/OAuth.h"

#include <utility>

namespace wm {

GrantedScope::GrantedScope(const std::vector<std::string>& words) {
  for (const std::string& word : words) words_ += (words_.empty() ? "" : " ") + word;
}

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

GrantedScope McpResource::everyScope() const { return GrantedScope{scopes()}; }

std::optional<GrantedScope> McpResource::grantedScope(const std::string& asked) const {
  if (scopeWords(asked).empty()) return everyScope();
  return writtenScope(parseToolScope(asked));
}

std::optional<GrantedScope> McpResource::writtenScope(const ToolScope& scope) const {
  std::vector<std::string> words;
  for (const ProductService product : products_)
    for (const std::string& word : scope.grantsFor(productServiceName(product))) words.push_back(word);
  if (words.empty()) return std::nullopt;
  return GrantedScope{words};
}

}
