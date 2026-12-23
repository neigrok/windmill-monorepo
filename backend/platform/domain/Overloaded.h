#pragma once

namespace wm {

// One visitor of a variant out of a lambda for each of its alternatives, so std::visit fails to build where one is left
// unnamed.
template <class... Ts>
struct overloaded : Ts... {
  using Ts::operator()...;
};
template <class... Ts>
overloaded(Ts...) -> overloaded<Ts...>;

}
