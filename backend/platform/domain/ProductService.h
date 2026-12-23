#pragma once

#include <array>
#include <optional>
#include <string>
#include <string_view>

namespace wm {

// A product that runs as a service of its own beside this backend, which keeps the accounts, the sessions and the
// consents every product shares (roadmap-service.md §8.5, gym-service.md §8.4, journal-service.md §8.4).
enum class ProductService { roadmap, gym, journal };

// Every service, in the one order their calls are written, asked and finished in.
inline constexpr std::array kProductServices{ProductService::roadmap, ProductService::gym, ProductService::journal};

// `roadmap`, `gym` or `journal`: the service's name in a row, a line, a sentence and a grant.
std::string productServiceName(ProductService service);
std::optional<ProductService> parseProductService(std::string_view name);

// The variable that sets `setting` of `service`: `GYM_INTERNAL_URL` is gym's `INTERNAL_URL`.
std::string productServiceSetting(ProductService service, std::string_view setting);

}
