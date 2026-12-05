#pragma once

#include <cstddef>
#include <string>
#include <string_view>

namespace wm::gym {

// Whether `data` is a picture Coach can send its model: a whole JPEG or PNG of at most 5 MiB and
// 4096 pixels a side that decodes. A phone turn's pictures and anonymous onboarding's photo pass it.
constexpr std::size_t kMaxCoachImageBytes = 5 * 1024 * 1024;
bool validCoachImage(const std::string& mediaType, std::string_view data);

}
