#pragma once

#include <algorithm>
#include <string>
#include <string_view>
#include <vector>

// Compare sparse columns without allocating a full copy of the last
// normalized column when omitted cells still have their default values.
template <typename T>
inline bool CandidateColumnMatches(const std::vector<T>& current, const std::vector<T>& input,
                                   size_t count) {
  if (current.size() != count) return false;
  const size_t supplied = (std::min)(count, input.size());
  return std::equal(input.begin(), input.begin() + supplied, current.begin()) &&
         std::all_of(current.begin() + supplied, current.end(),
                     [](const T& value) { return value == T{}; });
}

inline bool CandidateLabelsMatch(const std::vector<std::wstring>& current,
                                 const std::vector<std::wstring>& input, size_t count) {
  if (current.size() != count) return false;
  for (size_t i = 0; i < count; ++i) {
    if (i < input.size() && !input[i].empty()) {
      if (current[i] != input[i]) return false;
    } else if (current[i] != std::to_wstring(i + 1)) {
      return false;
    }
  }
  return true;
}

inline bool ShouldDelayHorizontalCandidateShrink(bool horizontal, bool wasVisible, bool hadAnchor,
                                                 long previousWidth, long naturalWidth,
                                                 bool contentUpdate) {
  return horizontal && wasVisible && hadAnchor && previousWidth > 0 &&
         previousWidth > naturalWidth && contentUpdate;
}

inline bool ShouldShowCandidateComment(bool horizontal, bool clipboardItem, bool selectedItem) {
  // Horizontal candidates are a single-line strip. Corrections already carry
  // the visible "~" prefix, so their metadata must not create a second row.
  return !horizontal && (clipboardItem || selectedItem);
}

inline std::wstring_view DefaultCandidateSelectedIndicator(bool horizontal) {
  return horizontal ? L"bottom_bar" : L"left_bar";
}

inline bool ShouldAnimateCandidateWindow(bool reduceMotion, bool systemAnimationsEnabled,
                                         bool highContrast, bool gameOverlay,
                                         bool skinAnimationsEnabled) {
  return !reduceMotion && systemAnimationsEnabled && !highContrast && !gameOverlay &&
         skinAnimationsEnabled;
}

inline bool CandidatePointerMoved(long shownAtX, long shownAtY, long currentX, long currentY) {
  return shownAtX != currentX || shownAtY != currentY;
}
