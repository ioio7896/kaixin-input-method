#pragma once

#include "kaixin_tip_ffi.h"

#include <cstdint>
#include <string_view>

namespace translation_response {
// Validate the whole JSON acknowledgement and read only top-level fields.
// Nested objects or text containing "ok":true cannot spoof acceptance.
inline bool accepted(std::string_view response, std::string_view id, bool hyMt) {
  static constexpr uint8_t kEmpty = 0;
  const uint8_t* respPtr =
      response.empty() ? &kEmpty : reinterpret_cast<const uint8_t*>(response.data());
  const uint8_t* idPtr = id.empty() ? &kEmpty : reinterpret_cast<const uint8_t*>(id.data());
  return kx_tip_translation_response_accepted(respPtr, response.size(), idPtr, id.size(), hyMt);
}
}  // namespace translation_response
