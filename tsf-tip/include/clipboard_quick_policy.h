#pragma once

#include <algorithm>
#include <limits>
#include <string>

inline bool ParseClipboardQuickPageToken(const std::wstring& token, unsigned int* outPage) {
  if (!outPage || token.empty()) return false;
  size_t pos = (token[0] == L'p' || token[0] == L'P') ? 1 : 0;
  if (pos >= token.size()) return false;
  unsigned int page = 0;
  for (; pos < token.size(); ++pos) {
    const wchar_t ch = token[pos];
    if (ch < L'0' || ch > L'9') return false;
    const unsigned int digit = static_cast<unsigned int>(ch - L'0');
    if (page > ((std::numeric_limits<unsigned int>::max)() - digit) / 10) return false;
    page = page * 10 + digit;
  }
  if (page == 0) return false;
  *outPage = page - 1;
  return true;
}

// A quick batch contains eight entries, but its window may show only five.
// Exhaust the visible pages before asking the engine for another batch.
inline bool ShouldChangeClipboardQuickBatch(bool next, unsigned int localPage,
                                            unsigned int lastLocalPage) {
  return next ? localPage >= lastLocalPage : localPage == 0;
}

inline bool ClipboardQuickBatchHasNext(unsigned int page, unsigned int totalPages) {
  return page < totalPages && totalPages - page > 1;
}

enum class CandidatePageStep { End, LocalPage, ClipboardBatch };

struct CandidatePageNavigation {
  unsigned localPage;
  unsigned localCount;
  unsigned batch;
  unsigned batchCount;

  CandidatePageNavigation(unsigned page = 0, unsigned pages = 1,
                          unsigned batchIndex = 0, unsigned batches = 1)
      : localPage((std::min)(page, (std::max)(1u, pages) - 1)),
        localCount((std::max)(1u, pages)),
        batch((std::min)(batchIndex, (std::max)(1u, batches) - 1)),
        batchCount((std::max)(1u, batches)) {}

  // The clipboard engine reports batches of eight. The window may split a
  // batch across several pages depending on the available monitor height.
  unsigned DisplayPage() const { return batchCount > 1 ? batch : localPage; }
  unsigned DisplayCount() const { return batchCount > 1 ? batchCount : localCount; }

  CandidatePageStep Step(bool next) const {
    if (!ShouldChangeClipboardQuickBatch(next, localPage, localCount - 1))
      return CandidatePageStep::LocalPage;
    if (next ? ClipboardQuickBatchHasNext(batch, batchCount) : batch > 0)
      return CandidatePageStep::ClipboardBatch;
    return CandidatePageStep::End;
  }

  bool operator==(const CandidatePageNavigation& other) const {
    return localPage == other.localPage && localCount == other.localCount &&
           batch == other.batch && batchCount == other.batchCount;
  }
};

// A local page is handled by the candidate list. At the end of history the
// clipboard consumes the gesture without changing the composition.
inline bool ClipboardQuickBatchTarget(const CandidatePageNavigation& pages, bool next,
                                      const std::wstring& filter, std::wstring& targetReading) {
  targetReading.clear();
  const auto step = pages.Step(next);
  if (step != CandidatePageStep::ClipboardBatch) return step == CandidatePageStep::End;

  const unsigned target = next ? pages.batch + 1 : pages.batch - 1;
  targetReading = L"vvu";
  if (target > 0) {
    if (!filter.empty()) targetReading += L" p";
    targetReading += std::to_wstring(target + 1);
  }
  if (!filter.empty()) targetReading += L" " + filter;
  return true;
}
