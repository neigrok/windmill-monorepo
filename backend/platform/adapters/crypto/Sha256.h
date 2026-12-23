#pragma once

#include <string>
#include <string_view>

namespace wm {

// The SHA-256 of the bytes, as 64 lowercase hexadecimal characters.
std::string sha256Hex(std::string_view bytes);

}
