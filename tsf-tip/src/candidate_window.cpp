#include "candidate_window.h"
#include "candidate_window_internal.h"
using namespace srf_candidate_window_detail;

#include "candidate_layout_policy.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cwctype>
#include <filesystem>
#include <list>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

#include <d2d1.h>
#include <dwrite.h>
#include <dwrite_2.h>
#include <dwrite_3.h>
#include <wrl/client.h>
#include <windowsx.h>

/// 由 dllmain.cpp 提供，返回 DLL 自身的 HMODULE（非宿主 EXE）。
extern HMODULE SrfTip_GetDllModule();

extern void SrfTsfDiagnosticLog(const wchar_t* tag, const wchar_t* msg);
extern void SrfTsfPerfLog(const wchar_t* tag, const wchar_t* msg);

namespace {

#include "candidate_window_parts/candidate_window_text_renderer.ipp"

}  // namespace

SIZE MeasureSingleLine(HDC hdc, HFONT font, const std::wstring& text, UINT dpiOverride = 0,
                       bool tabularNums = false) {
  if (!hdc || !font || text.empty()) return {};
  SIZE dwriteSize = {};
  if (GetDirectTextRenderer().MeasureSingleLine(hdc, font, text, &dwriteSize, dpiOverride,
                                                tabularNums)) {
    return dwriteSize;
  }
  font = ResolveTextFont(font, text);
  HGDIOBJ oldFont = SelectObject(hdc, font);
  SIZE size = {};
  GetTextExtentPoint32W(hdc, text.c_str(), static_cast<int>(text.size()), &size);
  if (oldFont) SelectObject(hdc, oldFont);
  return size;
}

SIZE CCandidateWindow::MeasureSingleLineCached(HDC hdc, HFONT font, const std::wstring& text) {
  if (!hdc || !font || text.empty()) return {};
  MeasuredTextCache* cache = nullptr;
  bool tabular = false;
  if (font == m_titleFont) {
    cache = &m_titleSizeCache;
  } else if (font == m_metaFont) {
    cache = &m_pageTextSizeCache;
    tabular = true;
  }
  if (cache && cache->Matches(font, m_dpi, text)) {
    return cache->size;
  }
  SIZE size = MeasureSingleLine(hdc, font, text, m_dpi, tabular);
  if (cache) {
    cache->text = text;
    cache->font = font;
    cache->dpi = m_dpi;
    cache->size = size;
  }
  return size;
}

SIZE CCandidateWindow::MeasureLabelCached(HDC hdc, const std::wstring& text, size_t index) {
  if (!hdc || !m_labelFont || text.empty()) return {};
  if (m_labelSizeCache.size() <= index) m_labelSizeCache.resize(index + 1);
  MeasuredTextCache& cache = m_labelSizeCache[index];
  if (cache.Matches(m_labelFont, m_dpi, text)) {
    return cache.size;
  }
  SIZE size = MeasureSingleLine(hdc, m_labelFont, text, m_dpi, true);
  cache.text = text;
  cache.font = m_labelFont;
  cache.dpi = m_dpi;
  cache.size = size;
  return size;
}

void CCandidateWindow::ClearMeasuredTextCaches() {
  m_titleSizeCache.Reset();
  m_pageTextSizeCache.Reset();
  m_labelSizeCache.clear();
}

UINT CurrentDpi(HWND hwnd) {
  if (hwnd) {
    const UINT dpi = GetDpiForWindow(hwnd);
    if (dpi != 0) return dpi;
  }
  const UINT dpi = GetDpiForSystem();
  return dpi == 0 ? 96u : dpi;
}

std::wstring AbbreviateCandidateForDisplay(const std::wstring& text, UINT maxChars) {
  if (text.empty()) return {};
  std::wstring compact;
  compact.reserve(text.size());
  bool prevSpace = false;
  for (wchar_t ch : text) {
    if (ch == L'\r' || ch == L'\n' || ch == L'\t') ch = L' ';
    if (std::iswspace(static_cast<wint_t>(ch))) {
      if (compact.empty() || prevSpace) continue;
      compact.push_back(L' ');
      prevSpace = true;
      continue;
    }
    compact.push_back(ch);
    prevSpace = false;
  }
  while (!compact.empty() && compact.back() == L' ')
    compact.pop_back();
  // rq/sj values are atomic. Truncating one character makes a date or time
  // unusable, so preserve canonical values and let the measured layout widen.
  const auto allDigits = [&](size_t start, size_t count) {
    if (start + count > compact.size()) return false;
    for (size_t i = start; i < start + count; ++i) {
      if (compact[i] < L'0' || compact[i] > L'9') return false;
    }
    return true;
  };
  const bool isoDate = compact.size() >= 10 && allDigits(0, 4) && compact[4] == L'-' &&
                       allDigits(5, 2) && compact[7] == L'-' && allDigits(8, 2);
  const bool clockTime = compact.size() >= 8 && allDigits(0, 2) && compact[2] == L':' &&
                         allDigits(3, 2) && compact[5] == L':' && allDigits(6, 2);
  const bool isoDateTime = compact.size() >= 19 && isoDate && compact[10] == L' ' &&
                           allDigits(11, 2) && compact[13] == L':' && allDigits(14, 2) &&
                           compact[16] == L':' && allDigits(17, 2);
  if ((compact.size() == 10 && isoDate) || (compact.size() == 8 && clockTime) ||
      (compact.size() == 19 && isoDateTime)) {
    return compact;
  }
  if (compact.empty() || maxChars == 0 || compact.size() <= maxChars) return compact;
  if (maxChars == 1) return L"…";
  size_t keep = maxChars - 1;
  if (keep < compact.size() && keep > 0 && compact[keep - 1] >= 0xD800 &&
      compact[keep - 1] <= 0xDBFF && compact[keep] >= 0xDC00 && compact[keep] <= 0xDFFF) {
    --keep;
  }
  compact.resize(keep);
  compact.push_back(L'…');
  return compact;
}

std::wstring ClipboardCandidatePreviewForDisplay(const std::wstring& text, size_t maxLines) {
  const size_t kMaxLines = std::clamp<size_t>(maxLines, 1, 3);
  constexpr size_t kMaxCharsPerLine = 72;
  constexpr size_t kMaxTotalChars = 180;
  std::vector<std::wstring> lines;
  std::wstring current;
  bool pendingSpace = false;
  bool truncated = false;
  size_t totalChars = 0;

  auto pushCurrent = [&]() {
    while (!current.empty() && std::iswspace(static_cast<wint_t>(current.back()))) {
      current.pop_back();
    }
    if (!current.empty()) {
      lines.push_back(current);
      totalChars += current.size();
    }
    current.clear();
    pendingSpace = false;
  };

  for (wchar_t ch : text) {
    if (ch == L'\r') continue;
    if (ch == L'\n') {
      pushCurrent();
      if (lines.size() >= kMaxLines) {
        truncated = true;
        break;
      }
      continue;
    }
    if (ch == L'\t' || std::iswspace(static_cast<wint_t>(ch))) {
      if (!current.empty()) pendingSpace = true;
      continue;
    }
    if (pendingSpace && !current.empty()) current.push_back(L' ');
    pendingSpace = false;
    current.push_back(ch);
    if (current.size() >= kMaxCharsPerLine || totalChars + current.size() >= kMaxTotalChars) {
      truncated = true;
      pushCurrent();
      if (lines.size() >= kMaxLines) break;
    }
  }
  if (lines.size() < kMaxLines) pushCurrent();

  if (lines.empty()) return {};
  if (truncated && !lines.empty()) {
    std::wstring& last = lines.back();
    if (!last.empty()) {
      last.back() = L'\u2026';
    } else {
      last = L"\u2026";
    }
  }
  std::wstring out;
  for (size_t i = 0; i < lines.size(); ++i) {
    if (i > 0) out.push_back(L'\n');
    out += lines[i];
  }
  return out;
}

bool HasClipboardCandidateItems(const std::vector<bool>& values) {
  return std::any_of(values.begin(), values.end(), [](bool value) { return value; });
}

ClipboardCommentParts SplitClipboardComment(const std::wstring& comment) {
  const size_t tab = comment.find(L'\t');
  if (tab == std::wstring::npos) return {comment, {}};
  return {comment.substr(0, tab), comment.substr(tab + 1)};
}

RECT WorkAreaForAnchor(const RECT* anchorRect) {
  RECT work = {0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)};
  HMONITOR monitor = anchorRect ? MonitorFromRect(anchorRect, MONITOR_DEFAULTTONEAREST) : nullptr;
  if (!monitor) {
    POINT pt = {};
    if (GetCursorPos(&pt)) monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
  }
  MONITORINFO mi = {};
  mi.cbSize = sizeof(mi);
  if (monitor && GetMonitorInfoW(monitor, &mi)) work = mi.rcWork;
  return work;
}

RECT MonitorAreaForAnchor(const RECT* anchorRect) {
  RECT area = {0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)};
  HMONITOR monitor = anchorRect ? MonitorFromRect(anchorRect, MONITOR_DEFAULTTONEAREST) : nullptr;
  if (!monitor) {
    POINT pt = {};
    if (GetCursorPos(&pt)) monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
  }
  MONITORINFO mi = {};
  mi.cbSize = sizeof(mi);
  if (monitor && GetMonitorInfoW(monitor, &mi)) area = mi.rcMonitor;
  return area;
}

RECT PlacementAreaForAnchor(const RECT* anchorRect, bool fullscreenOverlay) {
  if (anchorRect && fullscreenOverlay) {
    return MonitorAreaForAnchor(anchorRect);
  }
  return WorkAreaForAnchor(anchorRect);
}

bool SidePlaceCandidateWindow(bool toRight, const RECT& anchor, const SIZE& size, const RECT& work,
                              int screenMargin, int gap, int* outX, int* outY) {
  const int minX = static_cast<int>(work.left) + screenMargin;
  const int maxX = work.right - screenMargin - size.cx;
  const int minY = static_cast<int>(work.top) + screenMargin;
  const int maxY = work.bottom - screenMargin - size.cy;
  if (minX > maxX || minY > maxY) return false;

  const int x = toRight ? (anchor.right + gap) : (anchor.left - gap - size.cx);
  if (x < minX || x > maxX) return false;

  *outX = x;
  *outY = std::clamp(static_cast<int>(anchor.top), minY, maxY);
  return true;
}

std::filesystem::path ModuleDirFromAddress(const void* address) {
  HMODULE module = nullptr;
  if (!GetModuleHandleExW(
          GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
          reinterpret_cast<LPCWSTR>(address), &module) ||
      !module) {
    return {};
  }

  wchar_t path[MAX_PATH] = {};
  if (!GetModuleFileNameW(module, path, MAX_PATH)) return {};
  return std::filesystem::path(path).parent_path();
}

// Release the Direct2D resources on their owner thread before the TIP unloads.
thread_local size_t g_candidateRenderingUsers = 0;

void AcquireCandidateWindowRendering() {
  ++g_candidateRenderingUsers;
}

void ReleaseCandidateWindowRendering() {
  if (g_candidateRenderingUsers != 0 && --g_candidateRenderingUsers == 0) {
    ShutdownDirectTextRenderer();
  }
}

void ShutdownCandidateWindowRendering() {
  if (g_candidateRenderingUsers == 0) ShutdownDirectTextRenderer();
}

class CandidateRenderingLease {
 public:
  CandidateRenderingLease() { AcquireCandidateWindowRendering(); }
  ~CandidateRenderingLease() { ReleaseCandidateWindowRendering(); }
  CandidateRenderingLease(const CandidateRenderingLease&) = delete;
  CandidateRenderingLease& operator=(const CandidateRenderingLease&) = delete;
};

std::vector<std::filesystem::path> CandidateFontSearchRoots() {
  std::vector<std::filesystem::path> roots;
  const auto moduleDir = ModuleDirFromAddress(&BuildCandidatePageLayoutMetrics);
  if (!moduleDir.empty()) {
    std::filesystem::path current = moduleDir;
    for (int depth = 0; depth <= 4 && !current.empty(); ++depth) {
      if (std::find(roots.begin(), roots.end(), current) == roots.end()) roots.push_back(current);
      if (!current.has_parent_path()) break;
      const auto parent = current.parent_path();
      if (parent == current) break;
      current = parent;
    }
  }
  return roots;
}

bool IsAllowedLocalFontPath(const std::filesystem::path& path) {
  if (path.empty()) return false;
  const std::wstring raw = path.wstring();
  // 拒绝 UNC/网络路径，避免不可达共享盘阻塞输入线程。
  if (raw.starts_with(L"\\\\")) return false;
  if (!path.is_absolute()) return true;
  const std::wstring root = path.root_name().wstring();
  return root.size() >= 2 && root[1] == L':';
}

std::filesystem::path ResolveBundledHarmonySansFontPath();

bool IsBundledHarmonySansFamily(const std::wstring& value) {
  std::wstring normalized = value;
  std::transform(normalized.begin(), normalized.end(), normalized.begin(),
                 [](wchar_t ch) { return static_cast<wchar_t>(towlower(ch)); });
  normalized.erase(
      std::remove_if(normalized.begin(), normalized.end(),
                     [](wchar_t ch) { return ch == L' ' || ch == L'-' || ch == L'_'; }),
      normalized.end());
  return normalized == L"harmonyossans" || normalized == L"harmonyossanssc";
}

std::filesystem::path ResolveCandidateFontPath(const std::wstring& configuredFile) {
  if (configuredFile.empty()) return {};
  if (IsBundledHarmonySansFamily(configuredFile)) return ResolveBundledHarmonySansFontPath();
  const std::filesystem::path raw(configuredFile);
  if (raw.is_absolute() && !IsAllowedLocalFontPath(raw)) return {};
  std::error_code ec;
  if (raw.is_absolute() && std::filesystem::exists(raw, ec) && !ec) return raw;

  for (const auto& root : CandidateFontSearchRoots()) {
    const auto direct = root / raw;
    if (IsAllowedLocalFontPath(direct) && std::filesystem::exists(direct, ec) && !ec) return direct;
    const auto font1 = root / L"font1" / raw.filename();
    ec.clear();
    if (IsAllowedLocalFontPath(font1) && std::filesystem::exists(font1, ec) && !ec) return font1;
  }
  return {};
}

std::filesystem::path ResolveBundledHarmonySansFontPath() {
  static const std::filesystem::path candidates[] = {
      std::filesystem::path(L"HarmonyOS Sans") / L"HarmonyOS_Sans_SC.ttf",
      std::filesystem::path(L"font1") / L"HarmonyOS_Sans_SC.ttf",
      std::filesystem::path(L"font1") / L"HarmonyOS Sans" / L"HarmonyOS_Sans_SC.ttf",
  };
  std::error_code ec;
  for (const auto& root : CandidateFontSearchRoots()) {
    for (const auto& rel : candidates) {
      const auto path = root / rel;
      if (IsAllowedLocalFontPath(path) && std::filesystem::exists(path, ec) && !ec) {
        return path;
      }
      ec.clear();
    }
  }
  return {};
}

bool LooksLikeFontFileConfig(const std::wstring& configuredFile) {
  if (configuredFile.empty()) return false;
  if (configuredFile.find(L'\\') != std::wstring::npos ||
      configuredFile.find(L'/') != std::wstring::npos) {
    return true;
  }
  const std::filesystem::path raw(configuredFile);
  std::wstring ext = raw.extension().wstring();
  std::transform(ext.begin(), ext.end(), ext.begin(),
                 [](wchar_t ch) { return static_cast<wchar_t>(towlower(ch)); });
  return ext == L".ttf" || ext == L".otf" || ext == L".ttc";
}

std::wstring FontCacheKey(const std::filesystem::path& path) {
  std::wstring key = path.wstring();
  std::transform(key.begin(), key.end(), key.begin(),
                 [](wchar_t ch) { return static_cast<wchar_t>(towlower(ch)); });
  return key;
}

struct PreparedFontEntry {
  std::wstring faceName;
  bool registered = false;
  std::filesystem::file_time_type writeTime = {};
  uintmax_t fileSize = 0;
};

std::mutex g_preparedFontMutex;
std::unordered_map<std::wstring, PreparedFontEntry> g_preparedFontCache;

PreparedFontEntry EnsurePreparedFontEntry(const std::filesystem::path& fontPath) {
  if (fontPath.empty()) return {};
  const std::wstring key = FontCacheKey(fontPath);
  std::error_code ec;
  const auto writeTime = std::filesystem::last_write_time(fontPath, ec);
  if (ec) return {};
  ec.clear();
  const uintmax_t fileSize = std::filesystem::file_size(fontPath, ec);
  if (ec) return {};
  {
    std::lock_guard<std::mutex> lock(g_preparedFontMutex);
    auto it = g_preparedFontCache.find(key);
    if (it != g_preparedFontCache.end() && it->second.writeTime == writeTime &&
        it->second.fileSize == fileSize) {
      return it->second;
    }
    if (it != g_preparedFontCache.end() && it->second.registered) {
      RemoveFontResourceExW(fontPath.c_str(), FR_PRIVATE, nullptr);
      g_preparedFontCache.erase(it);
    }
  }

  PreparedFontEntry entry;
  entry.writeTime = writeTime;
  entry.fileSize = fileSize;
  entry.faceName = GetDirectTextRenderer().ReadFontFamilyName(fontPath);
  entry.registered = AddFontResourceExW(fontPath.c_str(), FR_PRIVATE, nullptr) > 0;
  if (!entry.registered) entry.faceName.clear();
  std::lock_guard<std::mutex> lock(g_preparedFontMutex);
  auto [it, inserted] = g_preparedFontCache.emplace(key, entry);
  return it->second;
}

std::wstring ResolveConfiguredFontFaceName(const std::wstring& configuredFile,
                                           const std::filesystem::path& resolvedPath,
                                           const PreparedFontEntry& prepared) {
  if (!prepared.faceName.empty()) return prepared.faceName;
  if (!configuredFile.empty() && resolvedPath.empty() && !LooksLikeFontFileConfig(configuredFile)) {
    return configuredFile;
  }
  return kDefaultCandidateFontFace;
}

bool FontSupportsProbeText(HDC dc, HFONT font) {
  if (!dc || !font) return false;
  auto supports = [&](const wchar_t* text, int len) {
    if (!text || len <= 0) return false;
    std::vector<WORD> probeIndices(static_cast<size_t>(len), 0);
    const HGDIOBJ oldFont = SelectObject(dc, font);
    const DWORD result =
        GetGlyphIndicesW(dc, text, len, probeIndices.data(), GGI_MARK_NONEXISTING_GLYPHS);
    SelectObject(dc, oldFont);
    if (result == GDI_ERROR) return false;
    for (WORD index : probeIndices) {
      if (index == 0xFFFF) return false;
    }
    return true;
  };

  const wchar_t requiredProbe[] = L"\u5f00\u5fc3\u8f93\u5165\u6cd5\u4e2d\u6587ABC123";
  constexpr int kRequiredLen = static_cast<int>((sizeof(requiredProbe) / sizeof(wchar_t)) - 1);
  if (supports(requiredProbe, kRequiredLen)) return true;

  LOGFONTW lf = {};
  if (GetObjectW(font, sizeof(lf), &lf) && lf.lfFaceName[0] != L'\0') {
    const std::wstring face = lf.lfFaceName;
    if (face.find(L"KaiTi") != std::wstring::npos ||
        face.find(L"\u6977\u4f53") != std::wstring::npos ||
        face.find(L"FangSong") != std::wstring::npos ||
        face.find(L"\u4eff\u5b8b") != std::wstring::npos) {
      const wchar_t relaxedProbe[] = L"\u4e2d\u6587ABC123";
      constexpr int kRelaxedLen = static_cast<int>((sizeof(relaxedProbe) / sizeof(wchar_t)) - 1);
      return supports(relaxedProbe, kRelaxedLen);
    }
  }
  return false;
}

bool PrimeCandidateRenderResources(HFONT titleFont, HFONT bodyFont, HFONT bodyStrongFont,
                                   HFONT metaFont, HFONT labelFont, HFONT chipFont) {
  if (!titleFont || !bodyFont || !bodyStrongFont || !metaFont || !labelFont || !chipFont) {
    return false;
  }

  HDC screenDc = GetDC(nullptr);
  if (!screenDc) return false;

  BITMAPINFO bmi = {};
  bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  bmi.bmiHeader.biWidth = 64;
  bmi.bmiHeader.biHeight = -64;
  bmi.bmiHeader.biPlanes = 1;
  bmi.bmiHeader.biBitCount = 32;
  bmi.bmiHeader.biCompression = BI_RGB;
  void* bits = nullptr;
  HDC memDc = CreateCompatibleDC(nullptr);
  HBITMAP bitmap = memDc ? CreateDIBSection(nullptr, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0)
                         : nullptr;
  HGDIOBJ oldBitmap = nullptr;
  if (memDc && bitmap) oldBitmap = SelectObject(memDc, bitmap);

  const auto release = [&]() {
    if (memDc && oldBitmap) SelectObject(memDc, oldBitmap);
    DeleteGdiObject(bitmap);
    DeleteDC(memDc);
    ReleaseDC(nullptr, screenDc);
  };

  const bool measuresOk =
      MeasureSingleLine(screenDc, titleFont, L"1 / 9").cx > 0 &&
      MeasureSingleLine(screenDc, bodyFont, L"\u5f00\u5fc3\u8f93\u5165\u6cd5").cx > 0 &&
      MeasureSingleLine(screenDc, bodyStrongFont, L"\u5f00\u5fc3\u8f93\u5165\u6cd5").cx > 0 &&
      MeasureSingleLine(screenDc, metaFont, L"1/1", 0, true).cx > 0 &&
      MeasureSingleLine(screenDc, labelFont, L"1", 0, true).cx > 0 &&
      MeasureSingleLine(screenDc, chipFont, L"ABC").cx > 0;

  const RECT bounds = {0, 0, 64, 64};
  const bool targetOk =
      !oldBitmap || GetDirectTextRenderer().PrimeRenderTarget(memDc, bounds, DpiFromHdc(memDc));

  release();
  return measuresOk && targetOk;
}

#include "candidate_window_parts/candidate_window_theme.ipp"

#include "candidate_window_parts/candidate_window_layout.ipp"

bool CCandidateWindow::HasCandidateHeader() const {
  if (m_style.candidateHorizontal) return !m_style.inlinePreedit;
  return !m_title.empty() || !m_modeTags.empty() || m_pages.DisplayCount() > 1;
}

bool CCandidateWindow::UseMinimalControls() const {
  return m_style.skinLoaded && !m_systemHighContrast &&
         m_style.themeMode != SrfThemeMode::HighContrast &&
         (m_style.candidateSkinFile == L"raycast" || m_style.candidateSkinFile == L"raycast-light");
}

CandidateShadowInsets CCandidateWindow::ComputeShadowInsets() const {
  const CandidateColors& colors = *m_colors;
  if (m_gameOverlay || !m_style.skinShadowEnabled || !colors.shadowEnabled ||
      colors.shadowOpacity <= 0.001f || colors.shadowSize <= 0 ||
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast) {
    return {};
  }
  const int spread = std::max(Scale(4), Scale(std::clamp(colors.shadowSize, 1, 24)));
  const int offsetY = std::clamp(Scale(3), 1, std::max(2, spread / 2));
  const int tail = Scale(2);
  CandidateShadowInsets insets = {};
  insets.spread = spread;
  insets.offsetY = offsetY;
  insets.left = spread + tail;
  insets.right = spread + tail;
  insets.top = std::max(Scale(2), spread - offsetY / 2 + tail);
  insets.bottom = spread + offsetY + tail;
  return insets;
}

int CCandidateWindow::ShadowMargin() const {
  const CandidateShadowInsets insets = ComputeShadowInsets();
  return std::max({insets.left, insets.top, insets.right, insets.bottom});
}

int ResolveFontWeight(int value, int fallback, int minWeight = 300, int maxWeight = 800) {
  if (value <= 0) value = fallback;
  return std::clamp(value, minWeight, maxWeight);
}

int MeasureWrappedHeight(HDC hdc, HFONT font, const std::wstring& text, int width,
                         UINT dpiOverride = 0) {
  if (!hdc || !font || text.empty()) return 0;
  int dwriteHeight = 0;
  if (GetDirectTextRenderer().MeasureWrappedHeight(hdc, font, text, width, &dwriteHeight,
                                                   dpiOverride)) {
    return dwriteHeight;
  }
  font = ResolveTextFont(font, text);
  RECT rc = {0, 0, std::max(1, width), 0};
  HGDIOBJ oldFont = SelectObject(hdc, font);
  DrawTextW(hdc, text.c_str(), static_cast<int>(text.size()), &rc,
            DT_CALCRECT | DT_NOPREFIX | DT_WORDBREAK);
  if (oldFont) SelectObject(hdc, oldFont);
  return std::max(0, static_cast<int>(rc.bottom - rc.top));
}

// Bounded per-thread GDI handles used by the safety fallback path.
struct GdiCache {
  struct BrushSlot {
    COLORREF color = CLR_INVALID;
    HBRUSH handle = nullptr;
  };
  struct PenSlot {
    COLORREF color = CLR_INVALID;
    int width = 0;
    HPEN handle = nullptr;
  };
  std::array<BrushSlot, 16> brushes = {};
  std::array<PenSlot, 16> pens = {};
  size_t nextBrush = 0;
  size_t nextPen = 0;

  ~GdiCache() { Reset(); }

  HBRUSH GetBrush(COLORREF color) {
    for (const auto& slot : brushes) {
      if (slot.color == color && slot.handle) return slot.handle;
    }
    auto& slot = brushes[nextBrush++ % brushes.size()];
    DeleteGdiObject(slot.handle);
    slot = {color, CreateSolidBrush(color)};
    return slot.handle;
  }

  HPEN GetPen(COLORREF color, int width) {
    width = std::max(1, width);
    for (const auto& slot : pens) {
      if (slot.color == color && slot.width == width && slot.handle) return slot.handle;
    }
    auto& slot = pens[nextPen++ % pens.size()];
    DeleteGdiObject(slot.handle);
    slot = {color, width, CreatePen(PS_SOLID, width, color)};
    return slot.handle;
  }

  void Reset() {
    for (auto& slot : brushes)
      DeleteGdiObject(slot.handle);
    for (auto& slot : pens)
      DeleteGdiObject(slot.handle);
    brushes = {};
    pens = {};
    nextBrush = nextPen = 0;
  }
};

GdiCache& GetGdiCache() {
  thread_local GdiCache cache;
  return cache;
}

void srf_candidate_window_detail::ResetGdiCache() {
  GetGdiCache().Reset();
}

void DrawTextGdiFallback(HDC hdc, HFONT font, COLORREF color, const std::wstring& text, RECT rect,
                         UINT format) {
  if (!hdc || !font || text.empty()) return;
  font = ResolveTextFont(font, text);
  HGDIOBJ oldFont = SelectObject(hdc, font);
  SetBkMode(hdc, TRANSPARENT);
  SetTextColor(hdc, color);
  DrawTextW(hdc, text.c_str(), static_cast<int>(text.size()), &rect, format | DT_NOPREFIX);
  if (oldFont) SelectObject(hdc, oldFont);
}

bool CandidateWindowResourceStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b) {
  return a.candidateFontSize == b.candidateFontSize &&
         a.candidateScalePercent == b.candidateScalePercent &&
         a.candidateFontFile == b.candidateFontFile &&
         a.candidateFontWeight == b.candidateFontWeight &&
         a.candidateSelectedFontWeight == b.candidateSelectedFontWeight &&
         a.candidateLabelFontWeight == b.candidateLabelFontWeight &&
         a.candidateChipFontWeight == b.candidateChipFontWeight && a.skinLoaded == b.skinLoaded &&
         a.skinFontWeight == b.skinFontWeight &&
         a.skinSelectedFontWeight == b.skinSelectedFontWeight &&
         a.skinLabelFontWeight == b.skinLabelFontWeight &&
         a.skinChipFontWeight == b.skinChipFontWeight;
}

bool CandidateWindowPaintStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b) {
  return a.candidateMaterial == b.candidateMaterial && a.themeMode == b.themeMode &&
         a.skinLoaded == b.skinLoaded && a.skinWindowBg == b.skinWindowBg &&
         a.skinWindowBgTo == b.skinWindowBgTo && a.skinHeaderBg == b.skinHeaderBg &&
         a.skinHeaderBgTo == b.skinHeaderBgTo && a.skinBorder == b.skinBorder &&
         a.skinDivider == b.skinDivider && a.skinText == b.skinText &&
         a.skinMutedText == b.skinMutedText && a.skinBadgeBg == b.skinBadgeBg &&
         a.skinBadgeBorder == b.skinBadgeBorder && a.skinBadgeText == b.skinBadgeText &&
         a.skinHoverBg == b.skinHoverBg && a.skinHoverText == b.skinHoverText &&
         a.skinHoverBorder == b.skinHoverBorder && a.skinItemBg == b.skinItemBg &&
         a.skinItemBorder == b.skinItemBorder && a.skinSelectedBg == b.skinSelectedBg &&
         a.skinSelectedBorder == b.skinSelectedBorder && a.skinPressedBg == b.skinPressedBg &&
         a.skinPressedBorder == b.skinPressedBorder && a.skinSelectedText == b.skinSelectedText &&
         a.skinSelectedMutedText == b.skinSelectedMutedText && a.skinChipBg == b.skinChipBg &&
         a.skinChipBorder == b.skinChipBorder && a.skinChipText == b.skinChipText &&
         a.skinChipActiveBg == b.skinChipActiveBg &&
         a.skinChipActiveBorder == b.skinChipActiveBorder &&
         a.skinChipActiveText == b.skinChipActiveText &&
         a.skinSelectedOutline == b.skinSelectedOutline &&
         a.skinSelectedAccentWidth == b.skinSelectedAccentWidth &&
         a.skinSelectedRingOpacity == b.skinSelectedRingOpacity &&
         a.skinSelectedIndicator == b.skinSelectedIndicator &&
         a.skinBorderOpacity == b.skinBorderOpacity &&
         a.skinDividerOpacity == b.skinDividerOpacity &&
         a.skinShadowOpacity == b.skinShadowOpacity && a.skinShadowSize == b.skinShadowSize &&
         a.skinShadowEnabled == b.skinShadowEnabled &&
         a.skinAnimationsEnabled == b.skinAnimationsEnabled &&
         a.skinShowAnimationMs == b.skinShowAnimationMs &&
         a.skinSelectionAnimationMs == b.skinSelectionAnimationMs &&
         a.skinHoverAnimationMs == b.skinHoverAnimationMs &&
         a.skinPressAnimationMs == b.skinPressAnimationMs &&
         a.skinPageAnimationMs == b.skinPageAnimationMs &&
         a.skinCornerRadius == b.skinCornerRadius &&
         a.skinHeaderCornerRadius == b.skinHeaderCornerRadius &&
         a.skinRowCornerRadius == b.skinRowCornerRadius &&
         a.skinBadgeCornerRadius == b.skinBadgeCornerRadius;
}

bool CandidateWindowStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b) {
  return a.inlinePreedit == b.inlinePreedit && a.enhancedPosition == b.enhancedPosition &&
         a.pagingOnScroll == b.pagingOnScroll &&
         a.candidateAbbreviateLength == b.candidateAbbreviateLength &&
         a.candidateFontSize == b.candidateFontSize && a.candidateOpacity == b.candidateOpacity &&
         a.candidateReduceMotion == b.candidateReduceMotion &&
         a.candidateFontFile == b.candidateFontFile &&
         a.candidateFontWeight == b.candidateFontWeight &&
         a.candidateSelectedFontWeight == b.candidateSelectedFontWeight &&
         a.candidateLabelFontWeight == b.candidateLabelFontWeight &&
         a.candidateChipFontWeight == b.candidateChipFontWeight &&
         a.candidateSkinFile == b.candidateSkinFile &&
         a.candidateHorizontal == b.candidateHorizontal &&
         a.candidatePageSize == b.candidatePageSize &&
         a.candidateHorizontalCount == b.candidateHorizontalCount &&
         a.candidateFieldWidthDip == b.candidateFieldWidthDip &&
         a.candidateHorizontalCompact == b.candidateHorizontalCompact &&
         a.showCandidateReading == b.showCandidateReading &&
         a.showCandidateScore == b.showCandidateScore &&
         a.highlightTypoCandidates == b.highlightTypoCandidates &&
         a.showCorrectedReading == b.showCorrectedReading &&
         a.showCandidateSource == b.showCandidateSource &&
         a.showModeInCandidateHeader == b.showModeInCandidateHeader &&
         a.candidateTopmost == b.candidateTopmost && a.candidateLeftClick == b.candidateLeftClick &&
         a.candidateRightClick == b.candidateRightClick && a.themeMode == b.themeMode &&
         a.candidateMaterial == b.candidateMaterial && a.candidateDensity == b.candidateDensity &&
         a.candidateLayoutVariant == b.candidateLayoutVariant &&
         a.candidateScalePercent == b.candidateScalePercent &&
         a.candidateOverlayAnchor == b.candidateOverlayAnchor &&
         a.candidateFullscreenPlacement == b.candidateFullscreenPlacement &&
         a.skinWindowBg == b.skinWindowBg && a.skinWindowBgTo == b.skinWindowBgTo &&
         a.skinHeaderBg == b.skinHeaderBg && a.skinHeaderBgTo == b.skinHeaderBgTo &&
         a.skinBorder == b.skinBorder && a.skinDivider == b.skinDivider &&
         a.skinText == b.skinText && a.skinMutedText == b.skinMutedText &&
         a.skinBadgeBg == b.skinBadgeBg && a.skinBadgeBorder == b.skinBadgeBorder &&
         a.skinBadgeText == b.skinBadgeText && a.skinHoverBg == b.skinHoverBg &&
         a.skinHoverText == b.skinHoverText && a.skinHoverBorder == b.skinHoverBorder &&
         a.skinItemBg == b.skinItemBg && a.skinItemBorder == b.skinItemBorder &&
         a.skinSelectedBg == b.skinSelectedBg && a.skinSelectedBorder == b.skinSelectedBorder &&
         a.skinPressedBg == b.skinPressedBg && a.skinPressedBorder == b.skinPressedBorder &&
         a.skinSelectedText == b.skinSelectedText &&
         a.skinSelectedMutedText == b.skinSelectedMutedText && a.skinChipBg == b.skinChipBg &&
         a.skinChipBorder == b.skinChipBorder && a.skinChipText == b.skinChipText &&
         a.skinChipActiveBg == b.skinChipActiveBg &&
         a.skinChipActiveBorder == b.skinChipActiveBorder &&
         a.skinChipActiveText == b.skinChipActiveText &&
         a.skinSelectedOutline == b.skinSelectedOutline &&
         a.skinSelectedAccentWidth == b.skinSelectedAccentWidth &&
         a.skinSelectedRingOpacity == b.skinSelectedRingOpacity &&
         a.skinSelectedIndicator == b.skinSelectedIndicator &&
         a.skinBorderOpacity == b.skinBorderOpacity &&
         a.skinDividerOpacity == b.skinDividerOpacity &&
         a.skinShadowOpacity == b.skinShadowOpacity && a.skinShadowSize == b.skinShadowSize &&
         a.skinShadowEnabled == b.skinShadowEnabled &&
         a.skinAnimationsEnabled == b.skinAnimationsEnabled &&
         a.skinShowAnimationMs == b.skinShowAnimationMs &&
         a.skinSelectionAnimationMs == b.skinSelectionAnimationMs &&
         a.skinHoverAnimationMs == b.skinHoverAnimationMs &&
         a.skinPressAnimationMs == b.skinPressAnimationMs &&
         a.skinPageAnimationMs == b.skinPageAnimationMs && a.skinFontWeight == b.skinFontWeight &&
         a.skinSelectedFontWeight == b.skinSelectedFontWeight &&
         a.skinLabelFontWeight == b.skinLabelFontWeight &&
         a.skinChipFontWeight == b.skinChipFontWeight && a.skinCornerRadius == b.skinCornerRadius &&
         a.skinHeaderCornerRadius == b.skinHeaderCornerRadius &&
         a.skinRowCornerRadius == b.skinRowCornerRadius &&
         a.skinBadgeCornerRadius == b.skinBadgeCornerRadius && a.skinOuterPadX == b.skinOuterPadX &&
         a.skinOuterPadY == b.skinOuterPadY && a.skinHeaderPadX == b.skinHeaderPadX &&
         a.skinHeaderPadY == b.skinHeaderPadY && a.skinHeaderGap == b.skinHeaderGap &&
         a.skinItemGap == b.skinItemGap && a.skinItemPadX == b.skinItemPadX &&
         a.skinItemPadY == b.skinItemPadY && a.skinLabelWidth == b.skinLabelWidth &&
         a.skinLabelGap == b.skinLabelGap && a.skinCommentGap == b.skinCommentGap &&
         a.skinMinWidth == b.skinMinWidth && a.skinPreferredWidth == b.skinPreferredWidth &&
         a.skinMaxWidth == b.skinMaxWidth &&
         a.skinMinHorizontalCardWidth == b.skinMinHorizontalCardWidth &&
         a.skinMaxHorizontalCardWidth == b.skinMaxHorizontalCardWidth &&
         a.skinLoaded == b.skinLoaded;
}

bool CandidateWindowLayoutStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b) {
  return a.inlinePreedit == b.inlinePreedit &&
         a.candidateAbbreviateLength == b.candidateAbbreviateLength &&
         a.candidateFontSize == b.candidateFontSize && a.candidateFontFile == b.candidateFontFile &&
         a.candidateFontWeight == b.candidateFontWeight &&
         a.candidateSelectedFontWeight == b.candidateSelectedFontWeight &&
         a.candidateLabelFontWeight == b.candidateLabelFontWeight &&
         a.candidateChipFontWeight == b.candidateChipFontWeight &&
         a.candidateSkinFile == b.candidateSkinFile &&
         a.candidateHorizontal == b.candidateHorizontal &&
         a.candidatePageSize == b.candidatePageSize &&
         a.candidateHorizontalCount == b.candidateHorizontalCount &&
         a.candidateFieldWidthDip == b.candidateFieldWidthDip &&
         a.candidateHorizontalCompact == b.candidateHorizontalCompact &&
         a.showCandidateReading == b.showCandidateReading &&
         a.showCandidateScore == b.showCandidateScore &&
         a.highlightTypoCandidates == b.highlightTypoCandidates &&
         a.showCorrectedReading == b.showCorrectedReading &&
         a.showCandidateSource == b.showCandidateSource &&
         a.showModeInCandidateHeader == b.showModeInCandidateHeader &&
         a.candidateLeftClick == b.candidateLeftClick &&
         a.candidateRightClick == b.candidateRightClick &&
         a.candidateDensity == b.candidateDensity &&
         a.candidateLayoutVariant == b.candidateLayoutVariant &&
         a.candidateScalePercent == b.candidateScalePercent &&
         a.candidateOverlayAnchor == b.candidateOverlayAnchor &&
         a.candidateFullscreenPlacement == b.candidateFullscreenPlacement &&
         a.skinShadowEnabled == b.skinShadowEnabled && a.skinShadowSize == b.skinShadowSize &&
         a.skinShadowOpacity == b.skinShadowOpacity && a.skinFontWeight == b.skinFontWeight &&
         a.skinSelectedFontWeight == b.skinSelectedFontWeight &&
         a.skinLabelFontWeight == b.skinLabelFontWeight &&
         a.skinChipFontWeight == b.skinChipFontWeight && a.skinOuterPadX == b.skinOuterPadX &&
         a.skinOuterPadY == b.skinOuterPadY && a.skinHeaderPadX == b.skinHeaderPadX &&
         a.skinHeaderPadY == b.skinHeaderPadY && a.skinHeaderGap == b.skinHeaderGap &&
         a.skinItemGap == b.skinItemGap && a.skinItemPadX == b.skinItemPadX &&
         a.skinItemPadY == b.skinItemPadY && a.skinLabelWidth == b.skinLabelWidth &&
         a.skinLabelGap == b.skinLabelGap && a.skinCommentGap == b.skinCommentGap &&
         a.skinMinWidth == b.skinMinWidth && a.skinPreferredWidth == b.skinPreferredWidth &&
         a.skinMaxWidth == b.skinMaxWidth &&
         a.skinMinHorizontalCardWidth == b.skinMinHorizontalCardWidth &&
         a.skinMaxHorizontalCardWidth == b.skinMaxHorizontalCardWidth &&
         a.skinLoaded == b.skinLoaded;
}

UINT DpiForScreenRect(const RECT* rect) {
  auto systemDpi = []() -> UINT {
    const UINT dpi = GetDpiForSystem();
    return dpi == 0 ? 96u : dpi;
  };
  if (!rect) return systemDpi();
  HMONITOR mon = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
  using GetDpiForMonitorFn = HRESULT(WINAPI*)(HMONITOR, int, UINT*, UINT*);
  static const auto pGetDpiForMonitor = []() -> GetDpiForMonitorFn {
    HMODULE shcore = LoadLibraryW(L"shcore.dll");
    return shcore ? reinterpret_cast<GetDpiForMonitorFn>(GetProcAddress(shcore, "GetDpiForMonitor"))
                  : nullptr;
  }();
  UINT dpiX = 0, dpiY = 0;
  if (pGetDpiForMonitor && mon &&
      SUCCEEDED(pGetDpiForMonitor(mon, 0 /* MDT_EFFECTIVE_DPI */, &dpiX, &dpiY)) && dpiX != 0) {
    return dpiX;
  }
  return systemDpi();
}

CandidatePageLayoutMetrics BuildCandidatePageLayoutMetrics(const SrfUIStyle& style,
                                                           const RECT* anchorRect,
                                                           const std::vector<std::wstring>& items,
                                                           UINT dpi) {
  CandidateRenderingLease renderingLease;
  CandidatePageLayoutMetrics metrics = {};
  metrics.itemWidths.resize(items.size(), 0);
  if (items.empty()) return metrics;

  const UINT resolvedDpi = dpi == 0 ? DpiForScreenRect(anchorRect) : dpi;
  const UINT layoutDpi = static_cast<UINT>(
      std::clamp(MulDiv(static_cast<int>(resolvedDpi),
                        static_cast<int>(std::clamp(style.candidateScalePercent, 50u, 200u)), 100),
                 48, 1536));
  if (!style.candidateHorizontal) {
    metrics.pageStarts.push_back(0);
    const UINT pageSize = std::clamp(style.candidatePageSize, 3u, 10u);
    for (UINT i = pageSize; i < items.size(); i += pageSize) {
      metrics.pageStarts.push_back(i);
    }
    return metrics;
  }

  const int fullAreaWidth = ResolveHorizontalCardsAreaWidth(style, anchorRect, layoutDpi, false);
  const int firstPageVisible =
      ResolveHorizontalVisibleCountForItems(style, layoutDpi, fullAreaWidth, items, 0);
  const bool reservePageIndicator =
      firstPageVisible > 0 && static_cast<size_t>(firstPageVisible) < items.size();
  const int areaWidth = reservePageIndicator
                            ? ResolveHorizontalCardsAreaWidth(style, anchorRect, layoutDpi, true)
                            : fullAreaWidth;
  size_t start = 0;
  while (start < items.size()) {
    metrics.pageStarts.push_back(static_cast<UINT>(start));
    const int visible =
        ResolveHorizontalVisibleCountForItems(style, layoutDpi, areaWidth, items, start);
    const int cardWidth = ResolveHorizontalCardWidthForArea(style, layoutDpi, areaWidth, visible);
    for (int i = 0; i < visible && (start + static_cast<size_t>(i)) < items.size(); ++i) {
      metrics.itemWidths[start + static_cast<size_t>(i)] = cardWidth;
    }
    start += static_cast<size_t>(std::max(1, visible));
  }

  return metrics;
}

CCandidateWindow::CCandidateWindow() : m_colors(std::make_unique<CandidateColors>()) {
  AcquireCandidateWindowRendering();
  RefreshSystemAppearance();
}

CCandidateWindow::~CCandidateWindow() {
  Destroy();
  ReleaseCandidateWindowRendering();
}

void CCandidateWindow::RefreshSystemAppearance() {
  BOOL animations = TRUE;
  if (!SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &animations, 0)) animations = TRUE;
  m_systemAnimations = animations != FALSE;
  HIGHCONTRASTW contrast = {sizeof(contrast)};
  m_systemHighContrast =
      SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(contrast), &contrast, 0) &&
      (contrast.dwFlags & HCF_HIGHCONTRASTON) != 0;
  DWORD light = 1;
  DWORD bytes = sizeof(light);
  RegGetValueW(HKEY_CURRENT_USER,
               L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
               L"AppsUseLightTheme", RRF_RT_REG_DWORD, nullptr, &light, &bytes);
  m_systemTheme = m_systemHighContrast ? SrfThemeMode::HighContrast
                                       : (light ? SrfThemeMode::Light : SrfThemeMode::Dark);
  const CandidateShadowInsets oldInsets = m_shadowInsets;
  *m_colors = ResolveColors(m_style, m_systemTheme);
  const CandidateShadowInsets nextInsets = ComputeShadowInsets();
  ++m_paintGeneration;
  m_fullPaintDirty = true;
  if (oldInsets != nextInsets) {
    m_layoutDirty = true;
    m_needsMeasure = true;
  }
  if (m_hwnd) {
    if (!MotionEnabled()) CancelAnimations(true);
    if (IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
  }
}

void CCandidateWindow::SetEvents(ICandidateWindowEvents* events) {
  m_events = events;
}

void CCandidateWindow::SetGameOverlay(bool enabled, bool fullscreen, HWND targetHwnd) {
  if (targetHwnd) {
    HWND root = GetAncestor(targetHwnd, GA_ROOT);
    if (root) targetHwnd = root;
  }
  if (!enabled) {
    fullscreen = false;
    targetHwnd = nullptr;
  }
  if (m_gameOverlay == enabled && m_fullscreenOverlayPlacement == fullscreen &&
      m_overlayTargetHwnd == targetHwnd) {
    return;
  }

  const bool placementChanged = m_fullscreenOverlayPlacement != fullscreen || m_gameOverlay != enabled;
  m_gameOverlay = enabled;
  m_fullscreenOverlayPlacement = fullscreen;
  m_overlayTargetHwnd = targetHwnd;
  m_overlayEnvironmentValid = false;
  m_overlayObservedMonitor = nullptr;
  m_overlayObservedTargetRect = {};
  m_overlayObservedDpi = 0;
  if (!m_gameOverlay) CancelEnvironmentRefresh();
  if (m_gameOverlay && m_hwnd && GetCapture() == m_hwnd) ReleaseCapture();
  if (m_gameOverlay) {
    CancelAnimations(true);
    m_hotIndex = -1;
    m_pressedIndex = -1;
    m_pageNavHot = 0;
    m_pageNavPressed = 0;
    m_rightPressedIndex = -1;
    m_trackingMouse = false;
  }
  if (placementChanged) {
    m_layoutDirty = true;
    m_needsMeasure = true;
    m_measuredCardSize = {};
    m_measuredWindowSize = {};
  }
  ApplyMouseTransparency();
}

void CCandidateWindow::SetStyle(const SrfUIStyle& style) {
  if (CandidateWindowStyleEquals(m_style, style)) return;
  CancelPendingHorizontalShrink();
  const bool topmostChanged = m_style.candidateTopmost != style.candidateTopmost;
  const bool opacityChanged = m_style.candidateOpacity != style.candidateOpacity;
  const bool abbreviateChanged =
      m_style.candidateAbbreviateLength != style.candidateAbbreviateLength;
  const bool horizontalChanged = m_style.candidateHorizontal != style.candidateHorizontal;
  const bool layoutChanged = !CandidateWindowLayoutStyleEquals(m_style, style);
  const bool fontChanged = !CandidateWindowResourceStyleEquals(m_style, style);
  const bool paintChanged = !CandidateWindowPaintStyleEquals(m_style, style);
  const CandidateShadowInsets oldInsets = m_shadowInsets;
  m_style = style;
  *m_colors = ResolveColors(m_style, m_systemTheme);
  const bool shadowInsetsChanged = oldInsets != ComputeShadowInsets();
  ++m_paintGeneration;
  m_pendingStyleUpdate = true;
  m_pendingLayoutStyleUpdate = layoutChanged || shadowInsetsChanged;
  if (!m_style.candidateRightClick && m_pinMenuVisible) {
    m_pinMenuVisible = false;
    m_pinMenuIndex = 0;
    m_pinMenuItemPinned = false;
    m_pinMenuHotCommand = kPinMenuCommandNone;
    m_pinMenuPressedCommand = kPinMenuCommandNone;
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
    m_layoutDirty = true;
  }
  if (abbreviateChanged || horizontalChanged) RebuildDisplayItems();
  if (layoutChanged || shadowInsetsChanged) {
    m_layoutDirty = true;
    m_needsMeasure = true;
    m_fullPaintDirty = true;
    m_measuredCardSize = {};
    m_measuredWindowSize = {};
    m_itemRects.clear();
    m_pagePrevRect = {};
    m_pageNextRect = {};
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
  } else if (paintChanged || fontChanged) {
    m_fullPaintDirty = true;
  }
  if (fontChanged) m_fontsDirty = true;
  if (!MotionEnabled() &&
      (m_showAnimationActive || m_selectionAnimationActive || m_hoverAnimationActive ||
       m_pressAnimationActive || m_pageAnimationActive)) {
    CancelAnimations(true);
  }
  if (topmostChanged && m_hwnd) {
    SetWindowPos(m_hwnd, m_style.candidateTopmost ? HWND_TOPMOST : HWND_NOTOPMOST, 0, 0, 0, 0,
                 SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
  }
  if (m_hwnd && IsWindowVisible(m_hwnd)) {
    if (opacityChanged && !layoutChanged && !shadowInsetsChanged && !paintChanged && !fontChanged) {
      PresentLayeredWindow(true);
    } else if (paintChanged || fontChanged || layoutChanged || shadowInsetsChanged) {
      PresentLayeredWindow(false);
    }
  }
}

void CCandidateWindow::PrepareResources() {
  if (!m_fontsDirty && m_resourcesPrepared && m_renderResourcesPrimed) return;
  RefreshFonts();
  if (!m_renderResourcesPrimed) {
    m_renderResourcesPrimed = PrimeRenderResources();
  }
}

bool CCandidateWindow::PrimeRenderResources() {
  GetDirectTextRenderer().ConfigureCustomFont(m_customFontPath, m_customFontFace);
  return PrimeCandidateRenderResources(m_titleFont, m_bodyFont, m_bodyStrongFont, m_metaFont,
                                       m_labelFont, m_chipFont);
}

void CCandidateWindow::Show(const std::wstring& title, const std::vector<std::wstring>& pageItems,
                            const std::vector<std::wstring>& pageComments,
                            const std::vector<std::wstring>& pageLabels,
                            const std::vector<bool>& pagePinnedItems,
                            const std::vector<bool>& pageClipboardItems, CandidatePageNavigation pages,
                            UINT selectedInPage, const RECT& anchorRect,
                            const std::vector<std::wstring>& modeTags, bool interactive,
                            bool pendingVisual) {
  if (!EnsureWindow()) return;
  const bool wasVisible = IsWindowVisible(m_hwnd) != FALSE;
  const bool interactionChanged = m_interactive != interactive || m_pendingVisual != pendingVisual;
  if (interactionChanged && (!interactive || pendingVisual)) {
    if (GetCapture() == m_hwnd) ReleaseCapture();
    m_hotIndex = -1;
    m_pressedIndex = -1;
    m_pageNavHot = 0;
    m_pageNavPressed = 0;
    m_rightPressedIndex = -1;
    m_pinMenuVisible = false;
    m_pinMenuIndex = 0;
    m_pinMenuItemPinned = false;
    m_pinMenuHotCommand = kPinMenuCommandNone;
    m_pinMenuPressedCommand = kPinMenuCommandNone;
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
  }

  const size_t count = pageItems.size();
  const bool itemsChanged = m_items != pageItems;
  const bool commentsChanged = !CandidateColumnMatches(m_comments, pageComments, count);
  const bool labelsChanged = !CandidateLabelsMatch(m_labels, pageLabels, count);
  const bool pinnedItemsChanged = !CandidateColumnMatches(m_pinnedItems, pagePinnedItems, count);
  const bool clipboardItemsChanged =
      !CandidateColumnMatches(m_clipboardItems, pageClipboardItems, count);
  const bool columnsChanged = itemsChanged || commentsChanged || labelsChanged ||
                              pinnedItemsChanged || clipboardItemsChanged;
  const bool pageChanged = m_pages.localPage != pages.localPage || m_pages.batch != pages.batch;
  const UINT nextSelectedInPage =
      pageItems.empty() ? 0 : std::min(selectedInPage, static_cast<UINT>(pageItems.size() - 1));
  const bool selectionChangesClipboardLayout =
      nextSelectedInPage != m_selectedInPage && std::any_of(
          pageClipboardItems.begin(), pageClipboardItems.begin() + (std::min)(count, pageClipboardItems.size()),
          [](bool value) { return value; });
  const UINT nextDpi = DpiForScreenRect(&anchorRect);
  if (m_pinMenuVisible &&
      (m_title != title || columnsChanged ||
       m_modeTags != modeTags || !(m_pages == pages) ||
       m_pinMenuIndex >= pageItems.size() || m_pinMenuIndex != nextSelectedInPage)) {
    m_pinMenuVisible = false;
    m_pinMenuIndex = 0;
    m_pinMenuItemPinned = false;
    m_pinMenuHotCommand = kPinMenuCommandNone;
    m_pinMenuPressedCommand = kPinMenuCommandNone;
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
    m_layoutDirty = true;
  }

  // Fast path: selection-only or pure style update on an already visible identical page.
  if (wasVisible && !m_needsMeasure && !selectionChangesClipboardLayout && !m_layoutDirty &&
      m_hasAnchorRect && m_title == title && !columnsChanged &&
      m_modeTags == modeTags && m_pages == pages &&
      m_interactive == interactive && m_pendingVisual == pendingVisual &&
      EqualRect(&m_anchorRect, &anchorRect) && m_dpi == nextDpi &&
      m_lastLayoutHorizontal == m_style.candidateHorizontal &&
      m_lastLayoutVariant == m_style.candidateLayoutVariant) {
    const UINT previousSelected = m_selectedInPage;
    const bool needsFullPaint = m_fullPaintDirty;
    m_selectedInPage = nextSelectedInPage;
    const CandidateWindowUpdateKind updateKind =
        previousSelected != m_selectedInPage
            ? CandidateWindowUpdateKind::Selection
            : (m_pendingStyleUpdate
                   ? (m_pendingLayoutStyleUpdate ? CandidateWindowUpdateKind::Layout
                                                 : CandidateWindowUpdateKind::Style)
                   : CandidateWindowUpdateKind::Content);
    if (updateKind == CandidateWindowUpdateKind::Content ||
        updateKind == CandidateWindowUpdateKind::Layout ||
        updateKind == CandidateWindowUpdateKind::Style) {
      m_selectionAnimationActive = false;
      m_pageAnimationActive = false;
    }
    const ULONGLONG showTick = GetTickCount64();
    const bool deferImmediatePaint =
        ShouldDeferImmediatePaint(updateKind, wasVisible, m_lastShowTick, showTick);
    if (!deferImmediatePaint) m_lastShowTick = showTick;
    ScheduleOverlayEnvironmentPoll();
    if (previousSelected != m_selectedInPage) {
      m_fullPaintDirty = true;
      StartSelectionAnimation(static_cast<int>(previousSelected),
                              static_cast<int>(m_selectedInPage));
    }
    if ((previousSelected != m_selectedInPage || needsFullPaint) && !deferImmediatePaint) {
      PresentLayeredWindow(false);
    } else if ((previousSelected != m_selectedInPage || needsFullPaint) && deferImmediatePaint) {
      m_fullPaintDirty = true;
      ScheduleDeferredPaint(showTick);
    }
    m_pendingStyleUpdate = false;
    m_pendingLayoutStyleUpdate = false;
    m_lastLayoutHorizontal = m_style.candidateHorizontal;
    m_lastLayoutVariant = m_style.candidateLayoutVariant;
    UpdateAccessibility();
    return;
  }

  const bool previousHadAnchor = m_hasAnchorRect;
  const bool sameCandidatePage = wasVisible && m_hasAnchorRect && m_title == title &&
                                 m_modeTags == modeTags && !pageChanged &&
                                 m_dpi == nextDpi && EqualRect(&m_anchorRect, &anchorRect) &&
                                 !m_pendingStyleUpdate && !m_layoutDirty &&
                                 m_lastLayoutHorizontal == m_style.candidateHorizontal &&
                                 m_lastLayoutVariant == m_style.candidateLayoutVariant;
  const bool sameInteractiveContext = m_hasAnchorRect && m_title == title &&
                                      m_modeTags == modeTags &&
                                      m_pages.DisplayCount() == pages.DisplayCount() &&
                                      EqualRect(&m_anchorRect, &anchorRect) && m_dpi == nextDpi &&
                                      m_lastLayoutHorizontal == m_style.candidateHorizontal &&
                                      m_lastLayoutVariant == m_style.candidateLayoutVariant;
  CandidateWindowUpdateKind updateKind = CandidateWindowUpdateKind::Content;
  if (m_pendingStyleUpdate) {
    updateKind = m_pendingLayoutStyleUpdate ? CandidateWindowUpdateKind::Layout
                                            : CandidateWindowUpdateKind::Style;
  } else if (m_layoutDirty || !previousHadAnchor || !EqualRect(&m_anchorRect, &anchorRect) ||
             m_dpi != nextDpi || m_lastLayoutHorizontal != m_style.candidateHorizontal ||
             m_lastLayoutVariant != m_style.candidateLayoutVariant) {
    updateKind = CandidateWindowUpdateKind::Layout;
  } else if (sameInteractiveContext && pageChanged) {
    updateKind = CandidateWindowUpdateKind::Page;
  }
  if (updateKind == CandidateWindowUpdateKind::Content ||
      updateKind == CandidateWindowUpdateKind::Layout ||
      updateKind == CandidateWindowUpdateKind::Style) {
    m_selectionAnimationActive = false;
    m_pageAnimationActive = false;
  }

  const ULONGLONG showTick = GetTickCount64();
  const bool deferImmediatePaint =
      ShouldDeferImmediatePaint(updateKind, wasVisible, m_lastShowTick, showTick);
  if (!deferImmediatePaint) m_lastShowTick = showTick;

  if ((!sameCandidatePage || itemsChanged) &&
      (m_pressedIndex >= 0 || m_rightPressedIndex >= 0 || m_pageNavPressed != 0)) {
    if (GetCapture() == m_hwnd) ReleaseCapture();
    UpdatePressedIndex(-1);
    m_rightPressedIndex = -1;
    m_pageNavPressed = 0;
  }
  const bool abbreviateChanged = m_lastDisplayAbbreviateLength != m_style.candidateAbbreviateLength;
  const SIZE previousMeasuredCardSize = m_measuredCardSize;
  const std::vector<RECT> previousItemRects = m_itemRects;
  const UINT previousSelectedInPage = m_selectedInPage;

  m_title = title;
  if (itemsChanged) m_items = pageItems;
  const auto updateColumn = [count](auto& target, const auto& source) {
    target.assign(source.begin(), source.begin() + (std::min)(count, source.size()));
    target.resize(count);
  };
  if (commentsChanged) updateColumn(m_comments, pageComments);
  if (labelsChanged) {
    updateColumn(m_labels, pageLabels);
    for (size_t i = 0; i < count; ++i) {
      if (m_labels[i].empty()) m_labels[i] = std::to_wstring(i + 1);
    }
  }
  if (pinnedItemsChanged) updateColumn(m_pinnedItems, pagePinnedItems);
  if (clipboardItemsChanged) updateColumn(m_clipboardItems, pageClipboardItems);
  UpdatePendingIndicatorTimer(pendingVisual);
  m_interactive = interactive;
  m_pendingVisual = pendingVisual;
  m_modeTags = modeTags;
  m_selectedInPage = nextSelectedInPage;
  if (itemsChanged || commentsChanged || abbreviateChanged || clipboardItemsChanged ||
      selectionChangesClipboardLayout) {
    RebuildDisplayItems();
  }
  m_pages = pages;
  m_anchorRect = anchorRect;
  m_hasAnchorRect = true;
  const UINT previousDpi = m_dpi;
  m_dpi = nextDpi;
  if (!m_titleFont || !m_bodyFont || !m_bodyStrongFont || !m_metaFont || !m_labelFont ||
      !m_chipFont || previousDpi != nextDpi) {
    m_fontsDirty = true;
  }
  if (m_fontsDirty) {
    RefreshFonts();
  }

  const RECT work = PlacementAreaForAnchor(&anchorRect, m_fullscreenOverlayPlacement);
  const int screenInset = Scale(10);
  const int maxWidth =
      std::max(Scale(260), static_cast<int>((work.right - work.left) - screenInset * 2));
  m_measuredCardSize =
      MeasureCardAndLayout(maxWidth, &m_itemRects, &m_shadowInsets, &m_cardRect);
  const SIZE naturalMeasuredCardSize = m_measuredCardSize;
  const std::vector<RECT> naturalItemRects = m_itemRects;

  const bool delayHorizontalShrink = ShouldDelayHorizontalCandidateShrink(
      m_style.candidateHorizontal, wasVisible, previousHadAnchor, previousMeasuredCardSize.cx,
      naturalMeasuredCardSize.cx, updateKind == CandidateWindowUpdateKind::Content);
  const bool keepPreviousWidth =
      wasVisible && previousHadAnchor && previousMeasuredCardSize.cx > 0 &&
      ((!m_style.candidateHorizontal && sameCandidatePage) || delayHorizontalShrink ||
       (!m_style.candidateHorizontal && updateKind != CandidateWindowUpdateKind::Style));
  if (keepPreviousWidth) {
    m_measuredCardSize.cx =
        std::min<LONG>(static_cast<LONG>(maxWidth),
                       std::max<LONG>(m_measuredCardSize.cx, previousMeasuredCardSize.cx));
  }
  if (sameCandidatePage && !HasClipboardCandidateItems(m_clipboardItems)) {
    m_measuredCardSize.cy =
        std::max<LONG>(m_measuredCardSize.cy, previousMeasuredCardSize.cy);
    if (!itemsChanged && !commentsChanged && !labelsChanged && !abbreviateChanged &&
        !pinnedItemsChanged && previousItemRects.size() == m_itemRects.size()) {
      m_itemRects = previousItemRects;
    }
  }
  m_cardRect = {m_shadowInsets.left, m_shadowInsets.top,
                m_shadowInsets.left + m_measuredCardSize.cx,
                m_shadowInsets.top + m_measuredCardSize.cy};
  m_measuredWindowSize = {m_measuredCardSize.cx + m_shadowInsets.left + m_shadowInsets.right,
                          m_measuredCardSize.cy + m_shadowInsets.top + m_shadowInsets.bottom};

  if (delayHorizontalShrink) {
    SchedulePendingHorizontalShrink(anchorRect, naturalMeasuredCardSize, naturalItemRects);
  } else {
    CancelPendingHorizontalShrink();
  }
  m_needsMeasure = false;
  m_layoutDirty = true;
  m_fullPaintDirty = true;
  m_lastLayoutHorizontal = m_style.candidateHorizontal;
  m_lastLayoutVariant = m_style.candidateLayoutVariant;

  const RECT rect = CalculateWindowRect(anchorRect, m_measuredCardSize, m_shadowInsets);
  ApplyWindowRect(rect);

  if (!wasVisible) {
    StartShowAnimation();
    PresentLayeredWindow(false);
    ShowWindow(m_hwnd, SW_SHOWNOACTIVATE);
  } else {
    if (updateKind == CandidateWindowUpdateKind::Page) {
      StartPageAnimation();
    } else if (previousSelectedInPage != m_selectedInPage &&
               RectVectorEquals(previousItemRects, m_itemRects)) {
      StartSelectionAnimation(static_cast<int>(previousSelectedInPage),
                              static_cast<int>(m_selectedInPage));
    }
    if (!deferImmediatePaint) {
      PresentLayeredWindow(false);
    } else {
      ScheduleDeferredPaint(showTick);
    }
    ShowWindow(m_hwnd, SW_SHOWNOACTIVATE);
  }
  ScheduleOverlayEnvironmentPoll();
  m_pendingStyleUpdate = false;
  m_pendingLayoutStyleUpdate = false;
  UpdateAccessibility();
}

void CCandidateWindow::Hide() {
  CancelEnvironmentRefresh();
  CancelAnimations(false);
  UpdatePendingIndicatorTimer(false);
  if (m_hwnd && m_paintTimerPending) {
    KillTimer(m_hwnd, kCandidatePaintTimerId);
    m_paintTimerPending = false;
  }
  CancelPendingHorizontalShrink();
  if (m_hwnd && GetCapture() == m_hwnd) ReleaseCapture();
  m_hotIndex = -1;
  m_pressedIndex = -1;
  m_pageNavHot = 0;
  m_pageNavPressed = 0;
  m_rightPressedIndex = -1;
  m_trackingMouse = false;
  m_pinMenuVisible = false;
  m_pinMenuIndex = 0;
  m_pinMenuItemPinned = false;
  m_pinMenuHotCommand = kPinMenuCommandNone;
  m_pinMenuPressedCommand = kPinMenuCommandNone;
  m_pinMenuRect = {};
  m_pinMenuPinRect = {};
  m_pinMenuUnpinRect = {};
  m_pinMenuRemoveRect = {};
  m_pinMenuBlockRect = {};
  m_pinMenuSourceRect = {};
  m_pagePrevRect = {};
  m_pageNextRect = {};
  m_measuredCardSize = {};
  m_measuredWindowSize = {};
  m_cardRect = {};
  m_itemRects.clear();
  m_needsMeasure = true;
  m_layeredContentValid = false;
  if (m_hwnd) ShowWindow(m_hwnd, SW_HIDE);
  m_accessibility.Hide();
}

bool CCandidateWindow::IsVisible() const {
  return m_hwnd && IsWindowVisible(m_hwnd) != FALSE;
}

bool CCandidateWindow::HasPendingPaint() const {
  return m_hwnd &&
         (m_paintTimerPending || m_animationTimerPending || m_layoutDirty || m_fullPaintDirty);
}

void CCandidateWindow::FlushPendingPaint() {
  if (!m_hwnd) return;
  if (m_paintTimerPending) {
    KillTimer(m_hwnd, kCandidatePaintTimerId);
    m_paintTimerPending = false;
  }
  if (m_layoutDirty || m_fullPaintDirty || !m_layeredContentValid) {
    PresentLayeredWindow(false);
  }
  m_lastShowTick = GetTickCount64();
}

void CCandidateWindow::SetPresentationState(bool interactive, bool pendingVisual) {
  if (m_interactive == interactive && m_pendingVisual == pendingVisual) return;
  if ((!interactive || pendingVisual) && m_hwnd) {
    if (GetCapture() == m_hwnd) ReleaseCapture();
    m_hotIndex = -1;
    m_pressedIndex = -1;
    m_pageNavHot = 0;
    m_pageNavPressed = 0;
    m_rightPressedIndex = -1;
    m_pinMenuVisible = false;
    m_pinMenuIndex = 0;
    m_pinMenuItemPinned = false;
    m_pinMenuHotCommand = kPinMenuCommandNone;
    m_pinMenuPressedCommand = kPinMenuCommandNone;
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
  }
  UpdatePendingIndicatorTimer(pendingVisual);
  m_interactive = interactive;
  m_pendingVisual = pendingVisual;
  UpdateAccessibility();
  m_fullPaintDirty = true;
  if (!m_hwnd || !IsWindowVisible(m_hwnd)) return;
  ScheduleDeferredPaint(GetTickCount64());
}

void CCandidateWindow::Destroy() {
  Hide();
  m_inputPane.Detach();
  m_accessibility.Destroy();
  ReleasePaintBuffer();
  DestroyFonts();
  if (m_hwnd) {
    DestroyWindow(m_hwnd);
    m_hwnd = nullptr;
  }
}

bool CCandidateWindow::EnsureWindow() {
  if (m_hwnd) return true;
  if (!EnsureWindowClass()) return false;
  RefreshSystemAppearance();
  const DWORD exStyle = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED |
                        (m_gameOverlay ? WS_EX_TRANSPARENT : 0) |
                        (m_style.candidateTopmost ? WS_EX_TOPMOST : 0);
  m_hwnd = CreateWindowExW(exStyle, kCandidateWndClass, L"", WS_POPUP, CW_USEDEFAULT, CW_USEDEFAULT,
                           0, 0, m_ownerHwnd, nullptr, DllOrFallbackInstance(), this);
  if (m_hwnd) m_inputPane.Attach(m_hwnd, m_ownerHwnd);
  return m_hwnd != nullptr;
}

void CCandidateWindow::SetOwnerWindow(HWND owner) {
  owner = owner && IsWindow(owner) ? GetAncestor(owner, GA_ROOT) : nullptr;
  if (owner && owner == m_hwnd) return;
  if (m_ownerHwnd == owner) return;
  if (IsVisible()) Hide();
  m_ownerHwnd = owner;
  if (m_hwnd) {
    SetWindowLongPtrW(m_hwnd, GWLP_HWNDPARENT, reinterpret_cast<LONG_PTR>(owner));
    m_inputPane.Attach(m_hwnd, owner);
  }
}

void CCandidateWindow::UpdateAccessibility() {
  if (!m_hwnd) return;
  m_accessibility.Update(m_hwnd, m_title, m_items, m_comments, m_itemRects, m_pages.DisplayPage(),
                         m_selectedInPage, m_interactive && !m_pendingVisual);
}

BYTE CCandidateWindow::CurrentWindowAlpha() const {
  const UINT opacity = m_gameOverlay ? 100u : std::clamp(m_style.candidateOpacity, 70u, 100u);
  float progress = 1.0f;
  if (m_showAnimationActive) {
    const float raw = EaseOutCubic(
        LinearAnimationProgress(GetTickCount64(), m_showAnimationStart, m_showAnimationDurationMs));
    progress = 0.35f + 0.65f * raw;
  }
  return static_cast<BYTE>(std::clamp(
      static_cast<int>(std::lround(MulDiv(static_cast<int>(opacity), 255, 100) * progress)), 0,
      255));
}

void CCandidateWindow::ApplyMouseTransparency() {
  if (!m_hwnd) return;
  const LONG_PTR current = GetWindowLongPtrW(m_hwnd, GWL_EXSTYLE);
  const LONG_PTR desired = m_gameOverlay ? (current | WS_EX_TRANSPARENT)
                                         : (current & ~static_cast<LONG_PTR>(WS_EX_TRANSPARENT));
  if (desired == current) return;
  SetWindowLongPtrW(m_hwnd, GWL_EXSTYLE, desired);
  SetWindowPos(m_hwnd, nullptr, 0, 0, 0, 0,
               SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER |
                   SWP_FRAMECHANGED);
}

void CCandidateWindow::RefreshFonts() {
  if (m_dpi == 0) m_dpi = CurrentDpi(m_hwnd);

  const UINT bodyPt = std::clamp(m_style.candidateFontSize, 10u, 28u);
  const UINT titlePt = bodyPt > 11 ? bodyPt - 2 : bodyPt;
  const UINT metaPt = bodyPt > 12 ? bodyPt - 3 : 9u;
  const UINT labelPt = std::max(9u, bodyPt - 3);
  const UINT chipPt = bodyPt > 11 ? bodyPt - 3 : 8u;
  const int bodyWeight = ResolveFontWeight(m_style.candidateFontWeight, 500, 300, 700);
  const int strongWeight = ResolveFontWeight(m_style.candidateSelectedFontWeight, 600, 400, 800);
  const int labelWeight = ResolveFontWeight(m_style.candidateLabelFontWeight, 600, 400, 800);
  const int chipWeight = ResolveFontWeight(m_style.candidateChipFontWeight, 500, 350, 700);

  const std::filesystem::path customFontPath =
      !m_style.candidateFontFile.empty() ? ResolveCandidateFontPath(m_style.candidateFontFile)
                                         : std::filesystem::path();
  const std::wstring effectiveFontFile =
      !m_style.candidateFontFile.empty() ? m_style.candidateFontFile : kDefaultCandidateFontFace;
  const PreparedFontEntry prepared = EnsurePreparedFontEntry(customFontPath);
  const std::wstring customFontFace =
      ResolveConfiguredFontFaceName(m_style.candidateFontFile, customFontPath, prepared);

  if (!m_fontsDirty && m_resourcesPrepared && m_lastFontDpi == m_dpi &&
      m_lastFontFace == customFontFace && m_lastFontSize == bodyPt &&
      m_lastFontWeight == bodyWeight && m_lastSelectedWeight == strongWeight &&
      m_lastLabelWeight == labelWeight && m_lastChipWeight == chipWeight &&
      m_lastFontFile == effectiveFontFile) {
    return;
  }

  DestroyFonts();
  m_customFontPath = customFontPath;
  m_customFontFace = customFontFace;

  const UINT fontDpi = static_cast<UINT>(std::clamp(
      MulDiv(static_cast<int>(m_dpi),
             static_cast<int>(std::clamp(m_style.candidateScalePercent, 50u, 200u)), 100),
      48, 1536));
  auto makeFont = [&](UINT points, LONG weight) -> HFONT {
    return CreateFontW(PointSizeToPixels(points, fontDpi), 0, 0, 0, weight, FALSE, FALSE, FALSE,
                       DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
                       CLEARTYPE_NATURAL_QUALITY, DEFAULT_PITCH | FF_SWISS,
                       m_customFontFace.c_str());
  };

  m_titleFont = makeFont(titlePt, FW_NORMAL);
  m_bodyFont = makeFont(bodyPt, bodyWeight);
  m_bodyStrongFont = makeFont(bodyPt, strongWeight);
  m_metaFont = makeFont(metaPt, FW_NORMAL);
  m_labelFont = makeFont(labelPt, labelWeight);
  m_chipFont = makeFont(chipPt, chipWeight);

  if (m_customFontFace != kDefaultCandidateFontFace) {
    HDC dc = GetDC(m_hwnd ? m_hwnd : nullptr);
    const bool ok = dc && FontSupportsProbeText(dc, m_bodyStrongFont);
    if (dc) ReleaseDC(m_hwnd ? m_hwnd : nullptr, dc);
    if (!ok) {
      DestroyFonts();
      m_customFontFace = kDefaultCandidateFontFace;
      m_titleFont = makeFont(titlePt, FW_NORMAL);
      m_bodyFont = makeFont(bodyPt, bodyWeight);
      m_bodyStrongFont = makeFont(bodyPt, strongWeight);
      m_metaFont = makeFont(metaPt, FW_NORMAL);
      m_labelFont = makeFont(labelPt, labelWeight);
      m_chipFont = makeFont(chipPt, chipWeight);
    }
  }
  m_lastFontDpi = m_dpi;
  m_lastFontFace = m_customFontFace;
  m_lastFontSize = bodyPt;
  m_lastFontWeight = bodyWeight;
  m_lastSelectedWeight = strongWeight;
  m_lastLabelWeight = labelWeight;
  m_lastChipWeight = chipWeight;
  m_lastFontFile = effectiveFontFile;
  m_fontsDirty = false;
  m_resourcesPrepared = true;
}

void CCandidateWindow::DestroyFonts() {
  DeleteGdiObject(m_titleFont);
  DeleteGdiObject(m_bodyFont);
  DeleteGdiObject(m_bodyStrongFont);
  DeleteGdiObject(m_metaFont);
  DeleteGdiObject(m_labelFont);
  DeleteGdiObject(m_chipFont);
  m_titleFont = nullptr;
  m_bodyFont = nullptr;
  m_bodyStrongFont = nullptr;
  m_metaFont = nullptr;
  m_labelFont = nullptr;
  m_chipFont = nullptr;
  m_customFontPath.clear();
  m_customFontFace.clear();
  m_measuredCardSize = {};
  m_measuredWindowSize = {};
  m_fontsDirty = true;
  m_resourcesPrepared = false;
  m_renderResourcesPrimed = false;
  ClearMeasuredTextCaches();
}

void CCandidateWindow::RebuildDisplayItems() {
  m_displayItems.clear();
  m_displayItems.reserve(m_items.size());
  const bool clipboardMode =
      !m_style.candidateHorizontal && HasClipboardCandidateItems(m_clipboardItems);
  m_clipboardCommentParts.clear();
  m_clipboardCommentParts.reserve(m_items.size());
  for (size_t i = 0; i < m_items.size(); ++i) {
    const bool clipboardItem = i < m_clipboardItems.size() && m_clipboardItems[i];
    m_clipboardCommentParts.push_back((clipboardMode && i < m_comments.size())
                                          ? SplitClipboardComment(m_comments[i])
                                          : ClipboardCommentParts{});
    if (clipboardItem && !m_style.candidateHorizontal) {
      const size_t maxLines = i == static_cast<size_t>(m_selectedInPage) ? 3 : 2;
      m_displayItems.push_back(ClipboardCandidatePreviewForDisplay(m_items[i], maxLines));
      continue;
    }

    m_displayItems.push_back(
        AbbreviateCandidateForDisplay(m_items[i], m_style.candidateAbbreviateLength));
  }
  m_lastDisplayAbbreviateLength = m_style.candidateAbbreviateLength;
}

int CCandidateWindow::Scale(int value) const {
  const int dpi = static_cast<int>(m_dpi == 0 ? 96u : m_dpi);
  const int scale = static_cast<int>(std::clamp(m_style.candidateScalePercent, 50u, 200u));
  return MulDiv(value, dpi * scale, 9600);
}

SIZE CCandidateWindow::MeasureCardAndLayout(int maxWidth, std::vector<RECT>* outRects,
                                            CandidateShadowInsets* outInsets, RECT* outCardRect) {
  GetDirectTextRenderer().ConfigureCustomFont(m_customFontPath, m_customFontFace);
  const CandidateShadowInsets insets = ComputeShadowInsets();
  if (m_style.candidateHorizontal && m_style.candidateFieldWidthDip)
    maxWidth = std::min(maxWidth, Scale(static_cast<int>(m_style.candidateFieldWidthDip)));
  const LayoutSpec spec = ResolveLayoutSpec(m_style);
  const int outerPadX = Scale(spec.outerPadX);
  const int outerPadY = Scale(spec.outerPadY);
  const int headerPadX = Scale(spec.headerPadX);
  const int headerPadY = Scale(spec.headerPadY);
  const int headerGap = Scale(spec.headerGap);
  const int itemGap = Scale(spec.itemGap);
  const int itemPadX = Scale(spec.itemPadX);
  const int itemPadY = Scale(spec.itemPadY);
  int labelWidth = Scale(spec.labelWidth);
  const int labelGap = Scale(spec.labelGap);
  const int commentGap = Scale(spec.commentGap);
  int minWidth = Scale(spec.minWidth);
  int preferredWidth = Scale(spec.preferredWidth);
  int maxPreferredWidth = Scale(spec.maxWidth);
  const int minHorizontalCardWidth = Scale(spec.minHorizontalCardWidth);

  HDC screenDc = GetDC(m_hwnd ? m_hwnd : nullptr);
  if (!screenDc) {
    if (outInsets) *outInsets = insets;
    if (outCardRect) {
      *outCardRect = {insets.left, insets.top, insets.left + minWidth, insets.top + Scale(120)};
    }
    return {minWidth, Scale(120)};
  }

  const bool isHorizontal = m_style.candidateHorizontal;
  const bool clipboardMode = !isHorizontal && HasClipboardCandidateItems(m_clipboardItems);
  const bool horizontalPageIndicator = isHorizontal && m_pages.DisplayCount() > 1;
  const int horizontalPageIndicatorGap =
      horizontalPageIndicator ? Scale(kHorizontalPageBadgeGap) : 0;
  if (clipboardMode) {
    minWidth = std::max(minWidth, Scale(420));
    preferredWidth = std::max(preferredWidth, Scale(560));
    maxPreferredWidth = std::max(maxPreferredWidth, Scale(720));
    labelWidth = Scale(22);
  }
  const bool useHorizontalCompact =
      isHorizontal && (m_style.candidateHorizontalCompact || m_style.skinLoaded);
  int compact1 = 0;
  if (isHorizontal) {
    compact1 = HorizontalCompactDeltaForDpi(m_style, m_dpi);
  }
  const int compact2 = useHorizontalCompact ? std::max(Scale(2), compact1 * 2) : 0;
  const int hOuterPadX = isHorizontal ? std::max(0, outerPadX - compact1) : outerPadX;
  const int hOuterPadY = isHorizontal ? std::max(0, outerPadY - compact1) : outerPadY;
  const int hItemGap = isHorizontal ? std::max(0, itemGap - compact1) : itemGap;
  const int hItemPadX = isHorizontal ? std::max(0, itemPadX - compact1) : itemPadX;
  const int hItemPadY = isHorizontal ? std::max(0, itemPadY - compact1) : itemPadY;
  const int hBadgeHeight = isHorizontal ? std::max(Scale(18), Scale(22) - compact2) : Scale(22);

  const bool showPageBadge = m_pages.DisplayCount() > 1;
  const std::wstring pageText = CandidatePageIndicatorText(m_pages);
  const SIZE pageSize =
      showPageBadge ? MeasureSingleLine(screenDc, m_metaFont, pageText, m_dpi, true) : SIZE{};
  const SIZE titleSize = MeasureSingleLine(screenDc, m_titleFont, m_title, m_dpi);
  const int modeChipGap = Scale(4);
  const int modeChipPadX = Scale(m_style.skinLoaded ? 6 : 7);
  int modeChipWidth = 0;
  for (const auto& tag : m_modeTags) {
    if (tag.empty()) continue;
    const SIZE tagSize = MeasureSingleLine(screenDc, m_chipFont, tag, m_dpi);
    modeChipWidth += std::max(Scale(28), static_cast<int>(tagSize.cx) + modeChipPadX * 2);
    modeChipWidth += modeChipGap;
  }
  if (modeChipWidth > 0) modeChipWidth -= modeChipGap;
  const int chevronPairWidth = Scale(34);
  const int pageBadgeWidth = showPageBadge
                                 ? std::max(Scale(kHorizontalPageBadgeMinWidth),
                                            static_cast<int>(pageSize.cx) + chevronPairWidth +
                                                Scale(8))
                                 : 0;
  const int horizontalPageIndicatorWidth = horizontalPageIndicator ? pageBadgeWidth : 0;
  const int horizontalPageIndicatorHeight =
      horizontalPageIndicator ? std::max(hBadgeHeight, static_cast<int>(pageSize.cy) +
                                                           Scale(kHorizontalPageBadgePaddingY))
                              : 0;
  // Full-bleed vertical header includes balanced top/bottom breathing room.
  const int headerHeight =
      std::max(Scale(m_style.candidateDensity == SrfCandidateDensity::Compact ? 30 : 34),
               static_cast<int>(titleSize.cy) + headerPadY * 2 + Scale(4));
  const int headerRightExtras =
      modeChipWidth + (!isHorizontal && showPageBadge ? pageBadgeWidth + Scale(12) : 0);
  const int headerMinWidth =
      !HasCandidateHeader() ? 0 : titleSize.cx + headerRightExtras + headerPadX * 2 + Scale(12);
  const int layoutWidthCap = m_style.candidateHorizontal ? maxWidth : maxPreferredWidth;
  const int usableMaxWidth = std::max(minWidth, std::min(maxWidth, layoutWidthCap));
  if (m_displayItems.size() != m_items.size()) RebuildDisplayItems();
  const std::vector<std::wstring>& displayItems = m_displayItems;

  int cardWidth = std::clamp(preferredWidth, minWidth, usableMaxWidth);
  if (isHorizontal) {
    const int configuredCount =
        static_cast<int>(std::clamp(m_style.candidateHorizontalCount, 3u, 9u));
    const int visibleTarget = std::max(
        1, std::min(configuredCount, static_cast<int>(std::max<size_t>(1, m_items.size()))));
    const int stripBaseGap = m_style.candidateLayoutVariant == SrfCandidateLayoutVariant::Card ? 8
                             : m_style.candidateDensity == SrfCandidateDensity::Compact        ? 2
                                                                                               : 6;
    const int stripGap = std::max(Scale(stripBaseGap), hItemGap + Scale(stripBaseGap));
    int desiredItemsWidth = 0;
    for (int i = 0; i < visibleTarget; ++i) {
      const std::wstring label = i < static_cast<int>(m_labels.size())
                                     ? m_labels[static_cast<size_t>(i)]
                                     : std::to_wstring(i + 1);
      const int labelW = std::max(
          Scale(10),
          static_cast<int>(MeasureLabelCached(screenDc, label, static_cast<size_t>(i)).cx));
      const HFONT measureBodyFont =
          i == static_cast<int>(m_selectedInPage) && m_bodyStrongFont ? m_bodyStrongFont
                                                                      : m_bodyFont;
      const int textW =
          i < static_cast<int>(displayItems.size())
              ? static_cast<int>(MeasureSingleLine(screenDc, measureBodyFont,
                                                   displayItems[static_cast<size_t>(i)], m_dpi)
                                     .cx)
              : 0;
      const int commentW =
          (i == static_cast<int>(m_selectedInPage) && i < static_cast<int>(m_comments.size()) &&
           !m_comments[static_cast<size_t>(i)].empty())
              ? static_cast<int>(MeasureSingleLine(screenDc, m_metaFont,
                                                   m_comments[static_cast<size_t>(i)], m_dpi)
                                     .cx)
              : 0;
      const int rawItemW = hItemPadX * 2 + labelW + labelGap + std::max(textW, commentW) + Scale(4);
      desiredItemsWidth += std::max(rawItemW, Scale(36));
      if (i + 1 < visibleTarget) desiredItemsWidth += stripGap;
    }
    const int desiredCardWidth = hOuterPadX * 2 + desiredItemsWidth +
                                 horizontalPageIndicatorWidth + horizontalPageIndicatorGap;
    cardWidth = std::clamp(std::max(cardWidth, desiredCardWidth), minWidth, usableMaxWidth);
  }
  cardWidth = std::max(cardWidth, std::min(usableMaxWidth, headerMinWidth));

  if (!m_items.empty() && !m_style.candidateHorizontal) {
    int widestItem = 0;
    int widestComment = 0;
    for (size_t i = 0; i < m_items.size(); ++i) {
      if (i < m_clipboardItems.size() && m_clipboardItems[i]) {
        size_t start = 0;
        while (start <= displayItems[i].size()) {
          const size_t end = displayItems[i].find(L'\n', start);
          const std::wstring line = displayItems[i].substr(
              start, end == std::wstring::npos ? std::wstring::npos : end - start);
          widestItem =
              std::max(widestItem,
                       static_cast<int>(MeasureSingleLine(screenDc, m_bodyFont, line, m_dpi).cx));
          if (end == std::wstring::npos) break;
          start = end + 1;
        }
      } else {
        widestItem = std::max(
            widestItem,
            static_cast<int>(MeasureSingleLine(screenDc, m_bodyFont, displayItems[i], m_dpi).cx));
      }
      if (i == static_cast<size_t>(m_selectedInPage) ||
          (i < m_clipboardItems.size() && m_clipboardItems[i])) {
        widestComment = std::max(
            widestComment,
            static_cast<int>(MeasureSingleLine(screenDc, m_metaFont, m_comments[i], m_dpi).cx));
      }
    }
    const int desired = outerPadX * 2 + itemPadX * 2 + labelWidth + labelGap +
                        std::max(widestItem, widestComment) + Scale(20);
    cardWidth = std::max(cardWidth, std::min(usableMaxWidth, desired));
  }
  cardWidth = std::clamp(cardWidth, minWidth, usableMaxWidth);
  if (m_pinMenuVisible) {
    cardWidth = std::clamp(std::max(cardWidth, Scale(398)), minWidth, usableMaxWidth);
  }

  std::vector<RECT> localRects;
  auto& rects = outRects ? *outRects : localRects;
  rects.clear();

  const int areaLeft = isHorizontal ? hOuterPadX : outerPadX;
  const int horizontalTrailingReserve = horizontalPageIndicatorWidth + horizontalPageIndicatorGap;
  const int areaWidth =
      std::max(Scale(100), cardWidth - (isHorizontal ? hOuterPadX : outerPadX) * 2 -
                               (isHorizontal ? horizontalTrailingReserve : 0));
  int y = HasCandidateHeader() ? headerHeight + std::max(Scale(4), headerGap)
                               : (isHorizontal ? hOuterPadY : outerPadY);

  if (!isHorizontal) {
    const int badgeHeight = Scale(22);
    for (size_t i = 0; i < m_items.size(); ++i) {
      if (clipboardMode && i > 0 && i < m_pinnedItems.size() && i - 1 < m_pinnedItems.size() &&
          m_pinnedItems[i - 1] && !m_pinnedItems[i]) {
        y += Scale(20);
      }
      const int textWidth = std::max(Scale(72), areaWidth - itemPadX * 2 - labelWidth - labelGap);
      int mainHeight = std::max(
          Scale(18), MeasureWrappedHeight(screenDc, m_bodyFont, displayItems[i], textWidth, m_dpi));
      if (clipboardMode) {
        const int lineHeight =
            MeasureWrappedHeight(screenDc, m_bodyFont, L"\u793a\u4f8b", textWidth, m_dpi);
        const int maxLines = i == static_cast<size_t>(m_selectedInPage) ? 3 : 2;
        mainHeight = std::min(mainHeight, std::max(Scale(18), lineHeight) * maxLines);
      }
      int commentHeight = 0;
      if (!m_comments[i].empty() && (clipboardMode || i == static_cast<size_t>(m_selectedInPage))) {
        if (clipboardMode) {
          const ClipboardCommentParts parts = i < m_clipboardCommentParts.size()
                                                  ? m_clipboardCommentParts[i]
                                                  : ClipboardCommentParts{};
          const SIZE detailSize = MeasureSingleLine(screenDc, m_metaFont, parts.detail, m_dpi);
          const SIZE typeSize = MeasureSingleLine(screenDc, m_chipFont, parts.type, m_dpi);
          commentHeight = std::max<int>(Scale(16), std::max(detailSize.cy, typeSize.cy));
        } else {
          commentHeight =
              MeasureWrappedHeight(screenDc, m_metaFont, m_comments[i], textWidth, m_dpi);
        }
      }
      const int contentHeight =
          itemPadY * 2 + mainHeight + (commentHeight > 0 ? commentGap + commentHeight : 0);
      const int badgeMinHeight = itemPadY * 2 + std::max(badgeHeight, labelWidth);
      const int rowFloor = m_style.candidateDensity == SrfCandidateDensity::Compact       ? 26
                           : m_style.candidateDensity == SrfCandidateDensity::Comfortable ? 34
                                                                                          : 30;
      const int rowHeight = std::max(Scale(rowFloor), std::max(contentHeight, badgeMinHeight));
      rects.push_back({areaLeft, y, areaLeft + areaWidth, y + rowHeight});
      y += rowHeight + itemGap;
    }
  } else {
    const int configuredCount =
        static_cast<int>(std::clamp(m_style.candidateHorizontalCount, 3u, 9u));
    const int chosenN = std::min(configuredCount, static_cast<int>(m_items.size()));
    const int stripBaseGap = m_style.candidateLayoutVariant == SrfCandidateLayoutVariant::Card ? 8
                             : m_style.candidateDensity == SrfCandidateDensity::Compact        ? 2
                                                                                               : 6;
    const int usedGap = std::max(Scale(stripBaseGap), hItemGap + Scale(stripBaseGap));

    if (chosenN > 0) {
      std::vector<int> itemWidths;
      itemWidths.reserve(static_cast<size_t>(chosenN));
      int totalWidth = usedGap * std::max(0, chosenN - 1);
      int maxItemH = horizontalPageIndicatorHeight;
      for (int idx = 0; idx < chosenN; ++idx) {
        const size_t i = static_cast<size_t>(idx);
        const std::wstring label = i < m_labels.size() ? m_labels[i] : std::to_wstring(idx + 1);
        const SIZE labelSize = MeasureLabelCached(screenDc, label, i);
        const HFONT measureBodyFont =
            idx == static_cast<int>(m_selectedInPage) && m_bodyStrongFont ? m_bodyStrongFont
                                                                          : m_bodyFont;
        const SIZE itemSize = MeasureSingleLine(screenDc, measureBodyFont, displayItems[i], m_dpi);
        const bool hasComment = idx == static_cast<int>(m_selectedInPage) &&
                                i < m_comments.size() && !m_comments[i].empty();
        const SIZE commentSize =
            hasComment ? MeasureSingleLine(screenDc, m_metaFont, m_comments[i], m_dpi) : SIZE{};
        const int rawItemW =
            hItemPadX * 2 + std::max(Scale(10), static_cast<int>(labelSize.cx)) + labelGap +
            std::max(static_cast<int>(itemSize.cx), static_cast<int>(commentSize.cx)) + Scale(4);
        const int itemW = std::max(rawItemW, Scale(36));
        itemWidths.push_back(itemW);
        totalWidth += itemW;

        const int mainH =
            std::max({Scale(18), static_cast<int>(labelSize.cy), static_cast<int>(itemSize.cy)});
        const int commentH = hasComment ? std::max(Scale(12), static_cast<int>(commentSize.cy)) : 0;
        const int stackH = mainH + (commentH > 0 ? commentGap + commentH : 0);
        const int itemFloor = m_style.candidateDensity == SrfCandidateDensity::Compact       ? 28
                              : m_style.candidateDensity == SrfCandidateDensity::Comfortable ? 36
                                                                                             : 32;
        const int itemH = std::max(commentH > 0 ? Scale(itemFloor + 12) : Scale(itemFloor),
                                   hItemPadY * 2 + stackH + Scale(3));
        maxItemH = std::max(maxItemH, itemH);
      }

      if (totalWidth > areaWidth) {
        const int availableItemsWidth =
            std::max(Scale(36), areaWidth - usedGap * std::max(0, chosenN - 1));
        // Keep the selected phrase readable while other items can give up space.
        const int minItemWidth = std::min(std::max(Scale(56), minHorizontalCardWidth),
                                          availableItemsWidth / chosenN);
        int excess = totalWidth - areaWidth;
        for (int pass = 0; pass < 2 && excess > 0; ++pass) {
          for (int idx = chosenN - 1; idx >= 0 && excess > 0; --idx) {
            if ((static_cast<UINT>(idx) == m_selectedInPage) != (pass == 1)) continue;
            int& width = itemWidths[static_cast<size_t>(idx)];
            const int shrink = std::clamp(width - minItemWidth, 0, excess);
            width -= shrink;
            excess -= shrink;
          }
        }
      }

      // Give every horizontal item a uniform height so comments never create jagged stair steps.
      int x = areaLeft;
      for (int idx = 0; idx < chosenN; ++idx) {
        const int itemW = itemWidths[static_cast<size_t>(idx)];
        RECT rect = {x, y, x + itemW, y + maxItemH};
        rects.push_back(rect);
        x = rect.right + usedGap;
      }
      y += maxItemH;
    }

    int contentRight = hOuterPadX;
    for (const RECT& r : rects) {
      contentRight = std::max(contentRight, static_cast<int>(r.right));
    }
    cardWidth =
        std::clamp(std::max({contentRight + hOuterPadX + horizontalTrailingReserve, minWidth, headerMinWidth}),
                   minWidth, usableMaxWidth);
  }

  ReleaseDC(m_hwnd ? m_hwnd : nullptr, screenDc);
  const int contentBottom =
      rects.empty() ? (isHorizontal ? hOuterPadY + Scale(30) : headerHeight)
                    : (isHorizontal ? std::max(static_cast<int>(rects.back().bottom),
                                               hOuterPadY + horizontalPageIndicatorHeight)
                                    : static_cast<int>(rects.back().bottom));
  int finalBottom = contentBottom + (isHorizontal ? hOuterPadY : outerPadY);
  if (clipboardMode) {
    finalBottom += Scale(8) + Scale(28);
  }

  // Convert card-local coordinates to HWND client coordinates (shifted by shadow insets).
  for (RECT& r : rects) {
    OffsetRect(&r, insets.left, insets.top);
  }
  RECT cardRect = {insets.left, insets.top, insets.left + cardWidth, insets.top + finalBottom};
  if (m_pinMenuVisible) {
    LayoutPinMenuRect(cardRect, insets.top + contentBottom);
    finalBottom = (m_pinMenuRect.bottom - insets.top) + (isHorizontal ? hOuterPadY : outerPadY);
    cardRect.bottom = insets.top + finalBottom;
  } else {
    m_pinMenuRect = {};
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = {};
    m_pinMenuRemoveRect = {};
    m_pinMenuBlockRect = {};
    m_pinMenuSourceRect = {};
  }

  if (outInsets) *outInsets = insets;
  if (outCardRect) *outCardRect = cardRect;
  return {cardWidth, finalBottom};
}

RECT CCandidateWindow::CalculateWindowRect(const RECT& anchorRect, SIZE cardSize,
                                           const CandidateShadowInsets& insets) {
  const RECT work = PlacementAreaForAnchor(&anchorRect, m_fullscreenOverlayPlacement);
  const RECT pane = m_inputPane.Location(m_hwnd);
  const auto avoidPane = [&](RECT rect) { return SrfAvoidInputPane(rect, pane, work, Scale(6)); };
  const int screenMargin = Scale(10);
  const int gap = Scale(6);
  if (cardSize.cx <= 0 || cardSize.cy <= 0) {
    const int maxWidth =
        std::max(Scale(260), static_cast<int>((work.right - work.left) - screenMargin * 2));
    cardSize = MeasureCardAndLayout(maxWidth, nullptr, nullptr, nullptr);
  }

  const int minX = static_cast<int>(work.left) + screenMargin;
  const int maxX = std::max<int>(minX, static_cast<int>(work.right) - screenMargin - cardSize.cx);
  const int minY = static_cast<int>(work.top) + screenMargin;
  const int maxY = std::max<int>(minY, static_cast<int>(work.bottom) - screenMargin - cardSize.cy);
  int anchoredX = static_cast<int>(anchorRect.left);
  switch (m_style.candidateOverlayAnchor) {
    case SrfOverlayAnchor::TopCenter:
    case SrfOverlayAnchor::BottomCenter:
      anchoredX -= cardSize.cx / 2;
      break;
    case SrfOverlayAnchor::TopRight:
    case SrfOverlayAnchor::BottomRight:
      anchoredX -= cardSize.cx;
      break;
    default:
      break;
  }
  const int preferredX = std::clamp(anchoredX, minX, maxX);

  int x = preferredX;
  int y = static_cast<int>(anchorRect.bottom) + gap;
  RECT cardScreen = {};
  if (y <= maxY) {
    cardScreen = avoidPane({x, y, x + cardSize.cx, y + cardSize.cy});
  } else {
    y = static_cast<int>(anchorRect.top) - gap - cardSize.cy;
    if (y >= minY) {
      cardScreen = avoidPane({x, y, x + cardSize.cx, y + cardSize.cy});
    } else if (SidePlaceCandidateWindow(true, anchorRect, cardSize, work, screenMargin, gap, &x,
                                        &y) ||
               SidePlaceCandidateWindow(false, anchorRect, cardSize, work, screenMargin, gap, &x,
                                        &y)) {
      cardScreen = avoidPane({x, y, x + cardSize.cx, y + cardSize.cy});
    } else {
      x = preferredX;
      y = std::clamp(static_cast<int>(anchorRect.bottom) + gap, minY, maxY);
      cardScreen = avoidPane({x, y, x + cardSize.cx, y + cardSize.cy});
    }
  }

  return {cardScreen.left - insets.left, cardScreen.top - insets.top,
          cardScreen.right + insets.right, cardScreen.bottom + insets.bottom};
}

void CCandidateWindow::ApplyWindowRect(const RECT& rect) {
  m_targetWindowRect = rect;
  m_hasTargetWindowRect = true;
  float showProgress = 1.0f;
  if (m_showAnimationActive) {
    showProgress = EaseOutCubic(
        LinearAnimationProgress(GetTickCount64(), m_showAnimationStart, m_showAnimationDurationMs));
  }
  ApplyAnimatedWindowRect(showProgress);
}

void CCandidateWindow::ApplyAnimatedWindowRect(float showProgress) {
  if (!m_hwnd || !m_hasTargetWindowRect) return;
  RECT rect = m_targetWindowRect;
  (void)showProgress;
  const int w = std::max<int>(1, rect.right - rect.left);
  const int h = std::max<int>(1, rect.bottom - rect.top);
  RECT current = {};
  const bool haveCurrentRect = GetWindowRect(m_hwnd, &current) != FALSE;
  const bool rectUnchanged = haveCurrentRect && EqualRect(&current, &rect);
  UINT flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
  if (rectUnchanged) {
    flags |= SWP_NOMOVE | SWP_NOSIZE;
  }
  SetWindowPos(m_hwnd, m_style.candidateTopmost ? HWND_TOPMOST : HWND_NOTOPMOST, rect.left,
               rect.top, w, h, flags);
}

void CCandidateWindow::ReleasePaintBuffer() {
  if (m_paintMemDc && m_paintOldBitmap) {
    SelectObject(m_paintMemDc, m_paintOldBitmap);
    m_paintOldBitmap = nullptr;
  }
  DeleteGdiObject(m_paintBitmap);
  if (m_paintMemDc) {
    DeleteDC(m_paintMemDc);
    m_paintMemDc = nullptr;
  }
  m_paintBitmap = nullptr;
  m_paintBits = nullptr;
  m_paintBufferW = 0;
  m_paintBufferH = 0;
  m_layeredContentValid = false;
}

bool CCandidateWindow::EnsurePaintBuffer(int w, int h) {
  if (w <= 0 || h <= 0) return false;
  if (m_paintMemDc && m_paintBitmap && m_paintBits && m_paintBufferW == w && m_paintBufferH == h) {
    return true;
  }
  ReleasePaintBuffer();

  BITMAPINFO bmi = {};
  bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  bmi.bmiHeader.biWidth = w;
  bmi.bmiHeader.biHeight = -h;
  bmi.bmiHeader.biPlanes = 1;
  bmi.bmiHeader.biBitCount = 32;
  bmi.bmiHeader.biCompression = BI_RGB;
  void* bits = nullptr;
  m_paintBitmap = CreateDIBSection(nullptr, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0);
  if (!m_paintBitmap || !bits) {
    ReleasePaintBuffer();
    return false;
  }
  m_paintMemDc = CreateCompatibleDC(nullptr);
  if (!m_paintMemDc) {
    ReleasePaintBuffer();
    return false;
  }
  m_paintOldBitmap = static_cast<HBITMAP>(SelectObject(m_paintMemDc, m_paintBitmap));
  m_paintBits = bits;
  m_paintBufferW = w;
  m_paintBufferH = h;
  m_layeredContentValid = false;
  return true;
}

std::wstring_view CCandidateWindow::SelectionIndicator() const {
  if (m_style.skinLoaded && !m_style.skinSelectedIndicator.empty()) {
    return m_style.skinSelectedIndicator;
  }
  return DefaultCandidateSelectedIndicator(m_style.candidateHorizontal);
}

RECT CCandidateWindow::SelectionBarRect(const RECT& rect, std::wstring_view indicator) const {
  const int itemW = rect.right - rect.left;
  const int itemH = rect.bottom - rect.top;
  if (itemW <= 0 || itemH <= 0) return {};
  const bool highContrast =
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast;
  const int defaultWidth = IsDarkSurface(m_colors->windowBg) || highContrast ? 3 : 2;
  const int accentWidthPx = Scale(m_style.skinLoaded && m_style.skinSelectedAccentWidth >= 0
                                      ? m_style.skinSelectedAccentWidth
                                      : defaultWidth);

  if (indicator == L"bottom_bar" && accentWidthPx > 0) {
    const int barH = std::min(accentWidthPx, std::max(2, Scale(2)));
    const int barW = std::clamp(itemW * 44 / 100, Scale(14), std::max(Scale(14), itemW - Scale(14)));
    const int left = rect.left + (itemW - barW) / 2;
    const int bottom = rect.bottom - Scale(1);
    return {left, std::max<int>(rect.top, bottom - barH), left + barW, bottom};
  } else if (indicator == L"left_bar" && accentWidthPx > 0) {
    const int barW = std::min(accentWidthPx, std::max(Scale(2), itemW / 6));
    const int barH = std::clamp(itemH * 54 / 100, Scale(12), std::max(Scale(12), itemH - Scale(8)));
    const int top = rect.top + (itemH - barH) / 2;
    const int left = rect.left + Scale(3);
    return {left, top, left + barW, top + barH};
  }
  return {};
}

void CCandidateWindow::PaintSelectionIndicatorD2D(const RECT& rect, std::wstring_view indicator,
                                                  float itemRadiusPx, float strokePx,
                                                  COLORREF accentColor, float alpha) {
  if (indicator == L"none" || alpha <= 0.001f) return;
  DirectTextRenderer& d2d = GetDirectTextRenderer();
  if (indicator == L"outline") {
    d2d.DrawRoundedRectPx(rect, itemRadiusPx, accentColor, strokePx, alpha);
  } else {
    const RECT bar = SelectionBarRect(rect, indicator);
    if (!IsRectEmpty(&bar)) {
      const float radius =
          static_cast<float>(std::min(bar.right - bar.left, bar.bottom - bar.top)) * 0.5f;
      d2d.FillRoundedRectPx(bar, radius, accentColor, alpha);
    }
  }
}

void CCandidateWindow::PaintPageControlsD2D(HDC measureDc, const RECT& areaRect, float strokePx,
                                            float badgeRadiusPx, float alpha) {
  if (m_pages.DisplayCount() <= 1 || areaRect.right <= areaRect.left ||
      areaRect.bottom <= areaRect.top) {
    m_pagePrevRect = {};
    m_pageNextRect = {};
    return;
  }

  DirectTextRenderer& d2d = GetDirectTextRenderer();
  const CandidateColors& colors = *m_colors;
  const bool highContrast =
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast;

  const std::wstring pageText = CandidatePageIndicatorText(m_pages);
  const SIZE pageSize = MeasureSingleLineCached(measureDc, m_metaFont, pageText);
  const int areaW = areaRect.right - areaRect.left;
  const int areaH = areaRect.bottom - areaRect.top;
  const int pillH = std::min(areaH, std::max(Scale(22), static_cast<int>(pageSize.cy) + Scale(6)));
  const int pillTop = areaRect.top + (areaH - pillH) / 2;
  const RECT pillRect = {areaRect.left, pillTop, areaRect.right, pillTop + pillH};

  const int btnW = std::clamp(Scale(17), Scale(13), std::max(Scale(13), (areaW - static_cast<int>(pageSize.cx) - Scale(4)) / 2));
  m_pagePrevRect = {pillRect.left, pillRect.top, pillRect.left + btnW, pillRect.bottom};
  m_pageNextRect = {pillRect.right - btnW, pillRect.top, pillRect.right, pillRect.bottom};
  const RECT textRect = {m_pagePrevRect.right, pillRect.top, m_pageNextRect.left, pillRect.bottom};

  // Light borderless pill container so pagination reads cleanly without visual weight.
  if (highContrast) {
    d2d.FillRoundedRectPx(pillRect, badgeRadiusPx, colors.badgeBg, alpha);
    d2d.DrawRoundedRectPx(pillRect, badgeRadiusPx, colors.badgeBorder, strokePx, alpha);
  } else if (!UseMinimalControls()) {
    d2d.FillRoundedRectPx(pillRect, badgeRadiusPx, colors.badgeBg, alpha * 0.55f);
  }

  auto drawChevronButton = [&](const RECT& btnRect, int dir) {
    const bool enabled = PageNavEnabled(dir);
    const bool hot = enabled && m_pageNavHot == dir;
    const bool pressed = enabled && m_pageNavPressed == dir;
    if (pressed) {
      d2d.FillRoundedRectPx(btnRect, std::max(2.0f, badgeRadiusPx - 1.0f), colors.pressedBg, alpha);
    } else if (hot) {
      d2d.FillRoundedRectPx(btnRect, std::max(2.0f, badgeRadiusPx - 1.0f), colors.hoverBg, alpha);
    }
    const COLORREF iconColor =
        pressed ? colors.selectedText : (hot ? colors.text : colors.badgeText);
    const float iconAlpha = enabled ? alpha : alpha * 0.30f;
    d2d.DrawChevronIconPx(btnRect, dir > 0, iconColor, std::max(1.25f, strokePx), iconAlpha);
  };

  drawChevronButton(m_pagePrevRect, -1);
  drawChevronButton(m_pageNextRect, 1);

  d2d.DrawTextBlock(measureDc, m_metaFont, colors.badgeText, pageText, textRect,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi, alpha, true);
}

void CCandidateWindow::PaintVerticalHeaderD2D(HDC measureDc, const RECT& cardRect,
                                              float cardRadiusPx, float strokePx,
                                              float badgeRadiusPx) {
  DirectTextRenderer& d2d = GetDirectTextRenderer();
  const CandidateColors& colors = *m_colors;
  const LayoutSpec spec = ResolveLayoutSpec(m_style);
  const int headerPadX = Scale(spec.headerPadX);
  const int headerPadY = Scale(spec.headerPadY);
  const bool highContrast =
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast;

  const SIZE titleSize = MeasureSingleLineCached(measureDc, m_titleFont, m_title);
  const int headerHeight =
      std::max(Scale(m_style.candidateDensity == SrfCandidateDensity::Compact ? 30 : 34),
               static_cast<int>(titleSize.cy) + headerPadY * 2 + Scale(4));
  const RECT headerRect = {cardRect.left, cardRect.top, cardRect.right,
                           std::min(cardRect.bottom, cardRect.top + headerHeight)};

  // Full-bleed header clipped cleanly to the card's anti-aliased rounded corners.
  const bool clipped = d2d.PushRoundedRectClipPx(cardRect, cardRadiusPx);
  if (colors.headerBgTo != CLR_INVALID) {
    d2d.FillGradientRectPx(headerRect, colors.headerBg, colors.headerBgTo, 1.0f);
  } else {
    d2d.FillRectPx(headerRect, colors.headerBg, 1.0f);
  }
  if (clipped) d2d.PopRoundedRectClip();

  // Crisp hairline separator below header.
  const COLORREF headerDividerColor = highContrast ? colors.border : colors.divider;
  const float headerDividerAlpha = highContrast ? 1.0f : std::max(0.28f, colors.dividerOpacity);
  d2d.DrawLinePx(static_cast<float>(cardRect.left) + strokePx,
                 static_cast<float>(headerRect.bottom) - strokePx * 0.5f,
                 static_cast<float>(cardRect.right) - strokePx,
                 static_cast<float>(headerRect.bottom) - strokePx * 0.5f, headerDividerColor,
                 strokePx, headerDividerAlpha);

  const bool showPageBadge = !m_style.candidateHorizontal && m_pages.DisplayCount() > 1;
  int rightBound = headerRect.right - headerPadX;
  if (showPageBadge) {
    const std::wstring pageText = CandidatePageIndicatorText(m_pages);
    const SIZE pageTextSize = MeasureSingleLineCached(measureDc, m_metaFont, pageText);
    const int pageWidth =
        std::max(Scale(kHorizontalPageBadgeMinWidth),
                 static_cast<int>(pageTextSize.cx) + Scale(34) + Scale(8));
    const RECT pageArea = {std::max<int>(headerRect.left + headerPadX, rightBound - pageWidth),
                           headerRect.top + Scale(3), rightBound, headerRect.bottom - Scale(3)};
    PaintPageControlsD2D(measureDc, pageArea, strokePx, badgeRadiusPx, 1.0f);
    rightBound = pageArea.left - Scale(8);
  } else {
    m_pagePrevRect = {};
    m_pageNextRect = {};
  }

  const int modeChipGap = Scale(4);
  const int modeChipPadX = Scale(m_style.skinLoaded ? 6 : 7);
  const int modeChipHeight = std::clamp(
      static_cast<int>(headerRect.bottom - headerRect.top) - Scale(10), Scale(18), Scale(24));
  int modeChipX = rightBound;
  for (size_t idx = m_modeTags.size(); idx > 0; --idx) {
    const std::wstring& tag = m_modeTags[idx - 1];
    if (tag.empty()) continue;
    const SIZE tagSize = MeasureSingleLine(measureDc, m_chipFont, tag, m_dpi);
    const int chipWidth = std::max(Scale(28), static_cast<int>(tagSize.cx) + modeChipPadX * 2);
    modeChipX -= chipWidth;
    const int chipTop =
        headerRect.top + (static_cast<int>(headerRect.bottom - headerRect.top) - modeChipHeight) / 2;
    const RECT chipRect = {modeChipX, chipTop, modeChipX + chipWidth, chipTop + modeChipHeight};
    const bool active = tag == L"\u4e2d" || tag == L"\u5168\u89d2" || tag == L"\u4e2d\u6807" ||
                        tag == L"\u53cc\u62fc" || tag == L"\u6a21\u7cca";
    const COLORREF chipFill = active ? colors.chipActiveBg : colors.chipBg;
    const COLORREF chipBorder = active ? colors.chipActiveBorder : colors.chipBorder;
    const COLORREF chipText = active ? colors.chipActiveText : colors.chipText;
    d2d.FillRoundedRectPx(chipRect, badgeRadiusPx, chipFill, 1.0f);
    d2d.DrawRoundedRectPx(chipRect, badgeRadiusPx, chipBorder, strokePx,
                          highContrast ? 1.0f : 0.65f);
    d2d.DrawTextBlock(measureDc, m_chipFont, chipText, tag, chipRect,
                      DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi);
    modeChipX -= modeChipGap;
  }

  const RECT titleRect = {
      headerRect.left + headerPadX, headerRect.top + Scale(2),
      std::max<int>(static_cast<int>(headerRect.left + headerPadX), modeChipX - Scale(6)),
      headerRect.bottom - Scale(2)};
  const COLORREF headerBackgrounds[] = {
      colors.headerBg, colors.headerBgTo == CLR_INVALID ? colors.headerBg : colors.headerBgTo};
  const COLORREF headerText = EnsureReadableTextColor(colors.text, headerBackgrounds, 2, 4.5);
  d2d.DrawTextBlock(measureDc, m_titleFont, headerText, m_title, titleRect,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi);
}

void CCandidateWindow::PaintPinMenuD2D(float strokePx, float itemRadiusPx) {
  if (!m_pinMenuVisible || m_pinMenuRect.right <= m_pinMenuRect.left ||
      m_pinMenuRect.bottom <= m_pinMenuRect.top) {
    return;
  }
  DirectTextRenderer& d2d = GetDirectTextRenderer();
  const CandidateColors& colors = *m_colors;
  const bool highContrast =
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast;

  const float menuRadius = std::max(static_cast<float>(Scale(5)), itemRadiusPx * 0.85f);
  const float btnRadius = std::max(static_cast<float>(Scale(4)), menuRadius - 2.0f);

  // Subtle hairline above toolbar
  d2d.DrawLinePx(static_cast<float>(m_pinMenuRect.left + Scale(4)),
                 static_cast<float>(m_pinMenuRect.top - Scale(3)),
                 static_cast<float>(m_pinMenuRect.right - Scale(4)),
                 static_cast<float>(m_pinMenuRect.top - Scale(3)), colors.divider, strokePx,
                 highContrast ? 1.0f : std::max(0.25f, colors.dividerOpacity));

  d2d.FillRoundedRectPx(m_pinMenuRect, menuRadius, colors.headerBg, 1.0f);
  d2d.DrawRoundedRectPx(m_pinMenuRect, menuRadius, colors.border, strokePx,
                        highContrast ? 1.0f : colors.borderOpacity * 0.55f);

  auto drawButton = [&](const RECT& rect, int command, const wchar_t* text) {
    if (rect.right <= rect.left || rect.bottom <= rect.top) return;
    const bool enabled = PinMenuCommandEnabled(command);
    const bool hot = enabled && m_pinMenuHotCommand == command;
    const bool pressed = enabled && m_pinMenuPressedCommand == command;
    const COLORREF bgRef =
        pressed ? colors.pressedBg : (hot ? colors.hoverBg : colors.headerBg);
    if (pressed) {
      d2d.FillRoundedRectPx(rect, btnRadius, colors.pressedBg, 1.0f);
      if (highContrast) d2d.DrawRoundedRectPx(rect, btnRadius, colors.pressedBorder, strokePx, 1.0f);
    } else if (hot) {
      d2d.FillRoundedRectPx(rect, btnRadius, colors.hoverBg, 1.0f);
      d2d.DrawRoundedRectPx(rect, btnRadius, colors.hoverBorder, strokePx,
                            highContrast ? 1.0f : 0.6f);
    } else if (highContrast) {
      d2d.DrawRoundedRectPx(rect, btnRadius, colors.itemBorder, strokePx, 1.0f);
    }
    const COLORREF rawText =
        !enabled ? colors.mutedText : (pressed ? colors.selectedText : colors.text);
    const COLORREF textColor = EnsureReadableTextColor(rawText, &bgRef, 1, 4.5);
    d2d.DrawTextBlock(nullptr, m_metaFont, textColor, text, rect,
                      DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                      enabled ? 1.0f : 0.5f);
  };

  if (m_pinMenuItemPinned) {
    drawButton(m_pinMenuUnpinRect, kPinMenuCommandUnpin, L"\u53d6\u6d88\u56fa\u5b9a");
  } else {
    drawButton(m_pinMenuPinRect, kPinMenuCommandPin, L"\u56fa\u5b9a\u7f6e\u9876");
  }
  drawButton(m_pinMenuRemoveRect, kPinMenuCommandRemove, L"\u5220\u7528\u6237\u8bcd");
  drawButton(m_pinMenuBlockRect, kPinMenuCommandBlock, L"\u5c4f\u853d\u8be5\u8bcd");
  drawButton(m_pinMenuTermRect, kSrfCandidateWindowMenuTerm, L"HY2 术语");
    drawButton(m_pinMenuSourceRect, kPinMenuCommandSource, L"\u67e5\u770b\u6765\u6e90");
}

bool CCandidateWindow::PaintD2DFrame(HDC dibDc, int w, int h) {
  DirectTextRenderer& d2d = GetDirectTextRenderer();
  d2d.ConfigureCustomFont(m_customFontPath, m_customFontFace);

  if (m_needsMeasure || m_itemRects.empty() || w != m_measuredWindowSize.cx ||
      h != m_measuredWindowSize.cy) {
    const CandidateShadowInsets insets = ComputeShadowInsets();
    const int availCardW = std::max(Scale(120), w - insets.left - insets.right);
    m_measuredCardSize =
        MeasureCardAndLayout(availCardW, &m_itemRects, &m_shadowInsets, &m_cardRect);
    m_measuredWindowSize = {w, h};
    m_cardRect = {m_shadowInsets.left, m_shadowInsets.top,
                  std::max(m_shadowInsets.left + 1, w - m_shadowInsets.right),
                  std::max(m_shadowInsets.top + 1, h - m_shadowInsets.bottom)};
    m_needsMeasure = false;
    m_lastLayoutHorizontal = m_style.candidateHorizontal;
    m_lastLayoutVariant = m_style.candidateLayoutVariant;
  }
  if (m_displayItems.size() != m_items.size()) RebuildDisplayItems();

  if (!d2d.BeginFrame(dibDc, w, h, m_dpi)) return false;

  const bool isHorizontal = m_style.candidateHorizontal;
  const bool clipboardMode = !isHorizontal && HasClipboardCandidateItems(m_clipboardItems);
  const bool highContrast =
      m_style.themeMode == SrfThemeMode::HighContrast || m_systemHighContrast;
  const bool isCardLayout = m_style.candidateLayoutVariant == SrfCandidateLayoutVariant::Card;
  const CandidateColors& colors = *m_colors;
  const LayoutSpec spec = ResolveLayoutSpec(m_style);
  const bool isDark = IsDarkSurface(colors.windowBg);

  const float strokePx = StrokeWidthPxForDpi(m_dpi);
  const float cardRadiusPx = static_cast<float>(Scale(
      m_style.skinCornerRadius >= 0 ? m_style.skinCornerRadius
                                                          : spec.cornerRadius));
  const float itemRadiusPx = static_cast<float>(Scale(
      m_style.skinLoaded && m_style.skinRowCornerRadius >= 0 ? m_style.skinRowCornerRadius
                                                             : spec.itemRadius));
  const float badgeRadiusPx = static_cast<float>(Scale(
      m_style.skinLoaded && m_style.skinBadgeCornerRadius >= 0 ? m_style.skinBadgeCornerRadius
                                                               : spec.badgeRadius));

  const int outerPadX = Scale(spec.outerPadX);
  const int outerPadY = Scale(spec.outerPadY);
  const int itemPadX = Scale(spec.itemPadX);
  const int itemPadY = Scale(spec.itemPadY);
  int labelWidth = Scale(spec.labelWidth);
  const int labelGap = Scale(spec.labelGap);
  const int commentGap = Scale(spec.commentGap);
  if (clipboardMode) labelWidth = Scale(22);

  const int compact1 = isHorizontal ? HorizontalCompactDeltaForDpi(m_style, m_dpi) : 0;
  const int hOuterPadX = isHorizontal ? std::max(0, outerPadX - compact1) : outerPadX;
  const int hItemPadX = isHorizontal ? std::max(0, itemPadX - compact1) : itemPadX;
  const int hItemPadY = isHorizontal ? std::max(0, itemPadY - compact1) : itemPadY;

  // --- Layer 0: Dual-layer overhead shadow (cached ID2D1Bitmap) ---
  if (m_shadowInsets.spread > 0 && !highContrast) {
    DirectShadowParams shadow = {};
    shadow.windowW = w;
    shadow.windowH = h;
    shadow.cardRect = m_cardRect;
    shadow.radiusPx = cardRadiusPx;
    shadow.spreadPx = m_shadowInsets.spread;
    shadow.offsetYPx = m_shadowInsets.offsetY;
    shadow.shadowOpacity = colors.shadowOpacity;
    shadow.darkTheme = isDark;
    d2d.DrawDualLayerShadow(shadow);
  }

  // --- Layer 1: Anti-aliased card background ---
  if (colors.windowBgTo != CLR_INVALID) {
    d2d.FillGradientRoundedRectPx(m_cardRect, cardRadiusPx, colors.windowBg, colors.windowBgTo,
                                  1.0f);
  } else {
    d2d.FillRoundedRectPx(m_cardRect, cardRadiusPx, colors.windowBg, 1.0f);
  }

  // --- Layer 2: Vertical full-bleed header + clipboard footer/section ---
  if (HasCandidateHeader()) {
    PaintVerticalHeaderD2D(dibDc, m_cardRect, cardRadiusPx, strokePx, badgeRadiusPx);

    if (clipboardMode) {
      for (size_t i = 0; i + 1 < m_itemRects.size() && i + 1 < m_pinnedItems.size(); ++i) {
        if (!m_pinnedItems[i] || m_pinnedItems[i + 1]) continue;
        const int centerY = (m_itemRects[i].bottom + m_itemRects[i + 1].top) / 2;
        const RECT recentRect = {m_cardRect.left + outerPadX + Scale(10), centerY - Scale(8),
                                 m_cardRect.left + outerPadX + Scale(48), centerY + Scale(8)};
        d2d.DrawTextBlock(dibDc, m_metaFont, colors.mutedText, L"\u6700\u8fd1", recentRect,
                          DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi);
        d2d.DrawLinePx(static_cast<float>(recentRect.right + Scale(6)),
                       static_cast<float>(centerY),
                       static_cast<float>(m_cardRect.right - outerPadX - Scale(8)),
                       static_cast<float>(centerY), colors.divider, strokePx,
                       highContrast ? 1.0f : colors.dividerOpacity);
        break;
      }

      const int footerHeight = Scale(28);
      const RECT footerRect = {m_cardRect.left + outerPadX + Scale(8),
                               m_cardRect.bottom - outerPadY - footerHeight,
                               m_cardRect.right - outerPadX - Scale(8),
                               m_cardRect.bottom - outerPadY};
      d2d.DrawLinePx(static_cast<float>(footerRect.left),
                     static_cast<float>(footerRect.top - Scale(4)),
                     static_cast<float>(footerRect.right),
                     static_cast<float>(footerRect.top - Scale(4)), colors.divider, strokePx,
                     highContrast ? 1.0f : colors.dividerOpacity);
      d2d.DrawTextBlock(dibDc, m_metaFont, colors.mutedText,
                        L"\u2191\u2193 \u9009\u62e9   PgUp/PgDn \u7ffb\u9875   Enter \u7c98\u8d34   "
                        L"Esc \u5173\u95ed",
                        footerRect, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi);
    }
  }

  // --- Layer 3: Subtle dividers & Card-variant item backdrops ---
  const ULONGLONG animationNow = GetTickCount64();
  const float selectionProgress =
      m_selectionAnimationActive
          ? EaseOutCubic(LinearAnimationProgress(animationNow, m_selectionAnimationStart,
                                                 m_selectionAnimationDurationMs))
          : 1.0f;
  const float hoverProgress =
      m_hoverAnimationActive ? EaseOutCubic(LinearAnimationProgress(
                                   animationNow, m_hoverAnimationStart, m_hoverAnimationDurationMs))
                             : 1.0f;
  const float pressProgress =
      m_pressAnimationActive ? EaseOutCubic(LinearAnimationProgress(
                                   animationNow, m_pressAnimationStart, m_pressAnimationDurationMs))
                             : 1.0f;
  const float pageProgress =
      m_pageAnimationActive ? EaseOutCubic(LinearAnimationProgress(
                                  animationNow, m_pageAnimationStart, m_pageAnimationDurationMs))
                            : 1.0f;
  const float pageAlpha = m_pageAnimationActive ? (0.35f + 0.65f * pageProgress) : 1.0f;

  const COLORREF accentColor =
      colors.selectedOutline != CLR_INVALID ? colors.selectedOutline : colors.selectedBorder;
  const float selectedRingOpacity = (m_style.skinLoaded && m_style.skinSelectedRingOpacity >= 0.0f)
                                        ? m_style.skinSelectedRingOpacity
                                        : 0.0f;
  const std::wstring_view selectedIndicator = SelectionIndicator();

  if (!isHorizontal && !isCardLayout) {
    for (size_t i = 0; i + 1 < m_itemRects.size(); ++i) {
      // Omit dividers touching the selected pill so the highlight looks clean and floating.
      if (!m_selectionAnimationActive &&
          (static_cast<UINT>(i) == m_selectedInPage ||
           static_cast<UINT>(i + 1) == m_selectedInPage)) {
        continue;
      }
      const int divY = (m_itemRects[i].bottom + m_itemRects[i + 1].top) / 2;
      d2d.DrawLinePx(static_cast<float>(m_cardRect.left + outerPadX + Scale(10)),
                     static_cast<float>(divY),
                     static_cast<float>(m_cardRect.right - outerPadX - Scale(10)),
                     static_cast<float>(divY), colors.divider, strokePx,
                     highContrast ? 0.85f : colors.dividerOpacity * 0.72f);
    }
  }

  // Draw base unselected card surfaces for Card layout + hover/press fills for non-selected items.
  for (size_t i = 0; i < m_itemRects.size(); ++i) {
    const RECT& rect = m_itemRects[i];
    const bool isSelected = static_cast<UINT>(i) == m_selectedInPage;
    const bool isHot = static_cast<int>(i) == m_hotIndex;
    const bool isPressed = static_cast<int>(i) == m_pressedIndex;
    const float hoverWeight =
        m_hoverAnimationActive
            ? IndexTransitionWeight(i, m_hoverAnimationFrom, m_hoverAnimationTo, hoverProgress)
            : (isHot ? 1.0f : 0.0f);
    const float pressWeight =
        m_pressAnimationActive
            ? IndexTransitionWeight(i, m_pressAnimationFrom, m_pressAnimationTo, pressProgress)
            : (isPressed ? 1.0f : 0.0f);

    if (isCardLayout) {
      const COLORREF baseCardFill = colors.itemBg;
      d2d.FillRoundedRectPx(rect, itemRadiusPx, baseCardFill, pageAlpha);
      d2d.DrawRoundedRectPx(rect, itemRadiusPx, colors.itemBorder, strokePx,
                            highContrast ? 1.0f : pageAlpha * 0.55f);
    }

    if (!isSelected && (hoverWeight > 0.001f || pressWeight > 0.001f)) {
      const COLORREF baseSurface = isCardLayout ? colors.itemBg : colors.windowBg;
      COLORREF interactFill = AlphaBlendColor(colors.hoverBg, baseSurface, hoverWeight);
      interactFill = AlphaBlendColor(colors.pressedBg, interactFill, pressWeight);
      const float interactAlpha = std::max(hoverWeight, pressWeight) * pageAlpha;
      d2d.FillRoundedRectPx(rect, itemRadiusPx, interactFill, interactAlpha);
      if (highContrast || hoverWeight > 0.05f || pressWeight > 0.05f) {
        const COLORREF interactBorder =
            pressWeight > hoverWeight ? colors.pressedBorder : colors.hoverBorder;
        d2d.DrawRoundedRectPx(rect, itemRadiusPx, interactBorder, strokePx,
                              highContrast ? 1.0f : interactAlpha * 0.65f);
      }
    }
  }

  // --- Layer 4: Smooth Sliding Selection Pill + Capsule Indicator ---
  const bool canSlideSelection =
      m_selectionAnimationActive && m_selectionAnimationFrom >= 0 && m_selectionAnimationTo >= 0 &&
      static_cast<size_t>(m_selectionAnimationFrom) < m_itemRects.size() &&
      static_cast<size_t>(m_selectionAnimationTo) < m_itemRects.size();
  const bool hasSelectedRect = m_selectedInPage < m_itemRects.size();
  if (canSlideSelection || hasSelectedRect) {
    const RECT pillRect =
        canSlideSelection
            ? InterpolateRect(m_itemRects[static_cast<size_t>(m_selectionAnimationFrom)],
                              m_itemRects[static_cast<size_t>(m_selectionAnimationTo)],
                              selectionProgress)
            : m_itemRects[m_selectedInPage];
    const float selPressWeight =
        m_pressAnimationActive
            ? IndexTransitionWeight(m_selectedInPage, m_pressAnimationFrom, m_pressAnimationTo,
                                    pressProgress)
            : (static_cast<int>(m_selectedInPage) == m_pressedIndex ? 1.0f : 0.0f);
    const COLORREF pillFill = AlphaBlendColor(colors.pressedBg, colors.selectedBg, selPressWeight);
    const COLORREF pillBorder =
        AlphaBlendColor(colors.pressedBorder, colors.selectedBorder, selPressWeight);

    d2d.FillRoundedRectPx(pillRect, itemRadiusPx, pillFill, pageAlpha);
    if (highContrast) {
      d2d.DrawRoundedRectPx(pillRect, itemRadiusPx, pillBorder, strokePx, 1.0f);
    } else if (selectedRingOpacity > 0.001f) {
      d2d.DrawRoundedRectPx(pillRect, itemRadiusPx, accentColor, strokePx,
                            selectedRingOpacity * pageAlpha);
    } else if (m_style.skinLoaded && m_style.skinSelectedRingOpacity < 0.0f) {
      d2d.DrawRoundedRectPx(pillRect, itemRadiusPx, pillBorder, strokePx, 0.32f * pageAlpha);
    }

    PaintSelectionIndicatorD2D(pillRect, selectedIndicator, itemRadiusPx, strokePx, accentColor,
                               pageAlpha);
  }

  // --- Layer 5: Candidate Row Foregrounds (Baseline-Aligned Labels, Badges, Text, Comments, Icons) ---
  float bodyAscentPx = 0.0f;
  float bodyLineHPx = 0.0f;
  float bodyStrongAscentPx = 0.0f;
  float bodyStrongLineHPx = 0.0f;
  float labelAscentPx = 0.0f;
  float labelLineHPx = 0.0f;
  const bool hasBaselineMetrics =
      isHorizontal &&
      d2d.GetFontBaselineMetrics(dibDc, m_bodyFont, m_dpi, &bodyAscentPx, &bodyLineHPx) &&
      d2d.GetFontBaselineMetrics(dibDc, m_bodyStrongFont ? m_bodyStrongFont : m_bodyFont, m_dpi,
                                 &bodyStrongAscentPx, &bodyStrongLineHPx) &&
      d2d.GetFontBaselineMetrics(dibDc, m_labelFont, m_dpi, &labelAscentPx, &labelLineHPx);

  for (size_t i = 0; i < m_itemRects.size(); ++i) {
    const RECT& rect = m_itemRects[i];
    const bool isSelected = static_cast<UINT>(i) == m_selectedInPage;
    const bool isHot = static_cast<int>(i) == m_hotIndex;
    const bool isPressed = static_cast<int>(i) == m_pressedIndex;

    const float selectionWeight =
        m_selectionAnimationActive
            ? IndexTransitionWeight(i, m_selectionAnimationFrom, m_selectionAnimationTo,
                                    selectionProgress)
            : (isSelected ? 1.0f : 0.0f);
    const float hoverWeight =
        m_hoverAnimationActive
            ? IndexTransitionWeight(i, m_hoverAnimationFrom, m_hoverAnimationTo, hoverProgress)
            : (isHot ? 1.0f : 0.0f);
    const float pressWeight =
        m_pressAnimationActive
            ? IndexTransitionWeight(i, m_pressAnimationFrom, m_pressAnimationTo, pressProgress)
            : (isPressed ? 1.0f : 0.0f);

    const COLORREF rowBaseSurface = isCardLayout ? colors.itemBg : colors.windowBg;
    COLORREF effectiveFill = AlphaBlendColor(colors.hoverBg, rowBaseSurface, hoverWeight);
    effectiveFill = AlphaBlendColor(colors.selectedBg, effectiveFill, selectionWeight);
    effectiveFill = AlphaBlendColor(colors.pressedBg, effectiveFill, pressWeight);
    const bool filledRow = isCardLayout || selectionWeight > 0.001f || pressWeight > 0.001f ||
                           hoverWeight > 0.001f;

    COLORREF textColor = AlphaBlendColor(colors.selectedText, colors.text, selectionWeight);
    COLORREF mutedColor =
        AlphaBlendColor(colors.selectedMutedText, colors.mutedText, selectionWeight);
    if (colors.hoverText != CLR_INVALID && hoverWeight > 0.001f) {
      const float hoverTextWeight = hoverWeight * (1.0f - selectionWeight) * (1.0f - pressWeight);
      textColor = AlphaBlendColor(colors.hoverText, textColor, hoverTextWeight);
    }
    textColor = CandidateRowTextColor(textColor, colors, filledRow, effectiveFill, 4.5);
    mutedColor = CandidateRowTextColor(mutedColor, colors, filledRow, effectiveFill, 4.5);

    HFONT bodyFontForState = isSelected && m_bodyStrongFont ? m_bodyStrongFont : m_bodyFont;
    const std::wstring labelText = i < m_labels.size() ? m_labels[i] : std::wstring();

    if (isHorizontal) {
      const SIZE labelSize = MeasureLabelCached(dibDc, labelText, i);
      const int labelW = std::max(Scale(10), static_cast<int>(labelSize.cx));
      const int contentLeft = rect.left + hItemPadX;
      const int contentRight = std::max(contentLeft, static_cast<int>(rect.right) - hItemPadX);
      const int contentTop = rect.top + hItemPadY;
      const int contentBottom = std::max(contentTop, static_cast<int>(rect.bottom) - hItemPadY);
      const int labelRight = std::min(contentRight, contentLeft + labelW);
      const int textLeft = std::min(contentRight, labelRight + labelGap);
      const bool hasComment = isSelected && i < m_comments.size() && !m_comments[i].empty();

      // Light surfaces reserve the accent for the selection indicator.
      COLORREF inlineLabelColor = mutedColor;
      if (isDark && selectionWeight > 0.5f && !highContrast) {
        const COLORREF preferredNum = AlphaBlendColor(accentColor, colors.selectedMutedText, 0.45f);
        inlineLabelColor = CandidateRowTextColor(preferredNum, colors, true, effectiveFill, 4.5);
      }

      const float curBodyAscent = isSelected ? bodyStrongAscentPx : bodyAscentPx;
      const float curBodyLineH = isSelected ? bodyStrongLineHPx : bodyLineHPx;

      if (hasComment) {
        const SIZE bodySize = MeasureSingleLine(dibDc, bodyFontForState, m_displayItems[i], m_dpi);
        const SIZE commentSize = MeasureSingleLine(dibDc, m_metaFont, m_comments[i], m_dpi);
        const int mainH =
            std::max({Scale(18), static_cast<int>(labelSize.cy), static_cast<int>(bodySize.cy)});
        const int commentH = std::max(Scale(12), static_cast<int>(commentSize.cy));
        const int stackH = mainH + commentGap + commentH;
        const int availableH = contentBottom - contentTop;
        const int stackTop = contentTop + std::max(0, (availableH - stackH) / 2);
        const int mainTop = std::min(contentBottom, stackTop + commentH + commentGap);
        const RECT commentRect = {textLeft, stackTop, contentRight,
                                  std::min(contentBottom, stackTop + commentH)};
        d2d.DrawTextBlock(dibDc, m_metaFont, mutedColor, m_comments[i], commentRect,
                          DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi, pageAlpha);
        if (hasBaselineMetrics) {
          const int bTop = mainTop + std::max(0, (mainH - static_cast<int>(std::ceil(curBodyLineH))) / 2);
          const int lTop = std::clamp(
              bTop + static_cast<int>(std::lround(curBodyAscent - labelAscentPx)), mainTop,
              std::max(mainTop, contentBottom - static_cast<int>(std::ceil(labelLineHPx))));
          const RECT labelRect = {contentLeft, lTop, labelRight,
                                  std::min(contentBottom, lTop + static_cast<int>(std::ceil(labelLineHPx)) + 2)};
          const RECT textRect = {textLeft, bTop, contentRight,
                                 std::min(contentBottom, bTop + static_cast<int>(std::ceil(curBodyLineH)) + 2)};
          d2d.DrawTextBlock(dibDc, m_labelFont, inlineLabelColor, labelText, labelRect,
                            DT_LEFT | DT_SINGLELINE | DT_TOP | DT_END_ELLIPSIS, m_dpi, pageAlpha,
                            true);
          d2d.DrawTextBlock(dibDc, bodyFontForState, textColor, m_displayItems[i], textRect,
                            DT_LEFT | DT_SINGLELINE | DT_TOP | DT_END_ELLIPSIS, m_dpi, pageAlpha);
        } else {
          const RECT labelRect = {contentLeft, mainTop, labelRight, contentBottom};
          const RECT textRect = {textLeft, mainTop, contentRight, contentBottom};
          d2d.DrawTextBlock(dibDc, m_labelFont, inlineLabelColor, labelText, labelRect,
                            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                            pageAlpha, true);
          d2d.DrawTextBlock(dibDc, bodyFontForState, textColor, m_displayItems[i], textRect,
                            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                            pageAlpha);
        }
      } else if (hasBaselineMetrics) {
        const int availH = contentBottom - contentTop;
        const int bodyH = static_cast<int>(std::ceil(curBodyLineH));
        const int lblH = static_cast<int>(std::ceil(labelLineHPx));
        const int bottomBarLift = selectedIndicator == L"bottom_bar" ? Scale(1) : 0;
        const int bTop = std::max(contentTop, contentTop + (availH - bodyH) / 2 - bottomBarLift);
        const int lTop = std::clamp(
            bTop + static_cast<int>(std::lround(curBodyAscent - labelAscentPx)), contentTop,
            std::max(contentTop, contentBottom - lblH));
        const RECT labelRect = {contentLeft, lTop, labelRight,
                                std::min(contentBottom + Scale(2), lTop + lblH + 2)};
        const RECT textRect = {textLeft, bTop, contentRight,
                               std::min(contentBottom + Scale(2), bTop + bodyH + 2)};
        d2d.DrawTextBlock(dibDc, m_labelFont, inlineLabelColor, labelText, labelRect,
                          DT_LEFT | DT_SINGLELINE | DT_TOP | DT_END_ELLIPSIS, m_dpi, pageAlpha,
                          true);
        d2d.DrawTextBlock(dibDc, bodyFontForState, textColor, m_displayItems[i], textRect,
                          DT_LEFT | DT_SINGLELINE | DT_TOP | DT_END_ELLIPSIS, m_dpi, pageAlpha);
      } else {
        const RECT labelRect = {contentLeft, contentTop, labelRight, contentBottom};
        const RECT textRect = {textLeft, contentTop, contentRight, contentBottom};
        d2d.DrawTextBlock(dibDc, m_labelFont, inlineLabelColor, labelText, labelRect,
                          DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi, pageAlpha,
                          true);
        d2d.DrawTextBlock(dibDc, bodyFontForState, textColor, m_displayItems[i], textRect,
                          DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi, pageAlpha);
      }
    } else {
      // Vertical row: refined number badge + text + optional comment / clipboard metadata.
      const int badgeH = clipboardMode ? Scale(19) : std::min(Scale(22), std::max(Scale(18), labelWidth - Scale(2)));
      const int badgeW = clipboardMode ? Scale(20) : std::max(Scale(20), labelWidth - Scale(2));
      const int badgeLeft = rect.left + itemPadX + (labelWidth - badgeW) / 2;
      int badgeTop = rect.top + itemPadY;
      if (!clipboardMode && (i >= m_comments.size() || m_comments[i].empty() || !isSelected)) {
        badgeTop = rect.top + (static_cast<int>(rect.bottom - rect.top) - badgeH) / 2;
      }
      RECT badgeRect = {badgeLeft, badgeTop, badgeLeft + badgeW, badgeTop + badgeH};
      badgeRect.bottom = std::min(badgeRect.bottom, rect.bottom - itemPadY);

      auto makeSelectedSubtlePillBg = [](COLORREF fill, COLORREF fg) -> COLORREF {
        if (RelativeLuminance(fg) > RelativeLuminance(fill)) {
          return AlphaBlendColor(RGB(0, 0, 0), fill, 0.22f);
        }
        return RelativeLuminance(fill) > 0.72 ? AlphaBlendColor(fg, fill, 0.09f)
                                              : AlphaBlendColor(RGB(255, 255, 255), fill, 0.30f);
      };

      COLORREF badgeTextCol = mutedColor;
      if (!labelText.empty()) {
        if (!clipboardMode && UseMinimalControls()) {
          badgeTextCol = CandidateRowTextColor(mutedColor, colors, isSelected, effectiveFill, 4.5);
        } else if (selectionWeight > 0.5f) {
          const COLORREF selBadgeBg =
              highContrast ? colors.selectedBg
                           : makeSelectedSubtlePillBg(effectiveFill, colors.selectedText);
          d2d.FillRoundedRectPx(badgeRect, badgeRadiusPx, selBadgeBg, pageAlpha);
          if (highContrast) {
            d2d.DrawRoundedRectPx(badgeRect, badgeRadiusPx, colors.selectedBorder, strokePx, 1.0f);
          }
          badgeTextCol = EnsureReadableTextColor(colors.selectedText, &selBadgeBg, 1, 4.5);
        } else {
          const COLORREF normBadgeBg =
              highContrast ? colors.badgeBg : AlphaBlendColor(colors.badgeBg, effectiveFill, 0.72f);
          d2d.FillRoundedRectPx(badgeRect, badgeRadiusPx, normBadgeBg, pageAlpha);
          if (highContrast || isCardLayout) {
            d2d.DrawRoundedRectPx(badgeRect, badgeRadiusPx, colors.badgeBorder, strokePx,
                                  highContrast ? 1.0f : 0.45f * pageAlpha);
          }
          badgeTextCol = EnsureReadableTextColor(colors.badgeText, &normBadgeBg, 1, 4.5);
        }
        d2d.DrawTextBlock(dibDc, m_labelFont, badgeTextCol, labelText, badgeRect,
                          DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                          pageAlpha, true);
      }

      const RECT textRect = {rect.left + itemPadX + labelWidth + labelGap, rect.top + itemPadY,
                             rect.right - itemPadX, rect.bottom - itemPadY};
      const ClipboardCommentParts clipboardComment =
          i < m_clipboardCommentParts.size() ? m_clipboardCommentParts[i] : ClipboardCommentParts{};
      int commentHeight = 0;
      if (i < m_comments.size() && !m_comments[i].empty() && (clipboardMode || isSelected)) {
        if (clipboardMode) {
          const SIZE detailSize =
              MeasureSingleLine(dibDc, m_metaFont, clipboardComment.detail, m_dpi);
          const SIZE typeSize = MeasureSingleLine(dibDc, m_chipFont, clipboardComment.type, m_dpi);
          commentHeight = std::max<int>(Scale(16), std::max(detailSize.cy, typeSize.cy));
        } else {
          commentHeight = MeasureWrappedHeight(dibDc, m_metaFont, m_comments[i],
                                               textRect.right - textRect.left, m_dpi);
        }
      }
      RECT mainRect = textRect;
      if (commentHeight > 0) {
        mainRect.bottom = std::max(mainRect.top, textRect.bottom - commentHeight - commentGap);
      }
      const UINT mainAlign =
          (!clipboardMode && commentHeight == 0)
              ? (DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS)
              : (DT_LEFT | DT_TOP | DT_WORDBREAK | DT_END_ELLIPSIS);
      d2d.DrawTextBlock(dibDc, bodyFontForState, textColor, m_displayItems[i], mainRect, mainAlign,
                        m_dpi, pageAlpha);

      if (commentHeight > 0) {
        const RECT commentRect = {textRect.left, mainRect.bottom + commentGap, textRect.right,
                                  textRect.bottom};
        if (clipboardMode) {
          int detailRight = commentRect.right;
          if (!clipboardComment.type.empty()) {
            const SIZE typeSize =
                MeasureSingleLine(dibDc, m_chipFont, clipboardComment.type, m_dpi);
            const int chipWidth = std::max(Scale(34), static_cast<int>(typeSize.cx) + Scale(12));
            const RECT typeRect = {std::max(commentRect.left, commentRect.right - chipWidth),
                                   commentRect.top, commentRect.right, commentRect.bottom};
            const COLORREF typeBg =
                isSelected
                    ? (highContrast ? colors.selectedBg
                                    : makeSelectedSubtlePillBg(effectiveFill, colors.selectedText))
                    : colors.chipBg;
            const COLORREF typeTxt = EnsureReadableTextColor(
                isSelected ? colors.selectedMutedText : colors.chipText, &typeBg, 1, 4.5);
            d2d.FillRoundedRectPx(typeRect, badgeRadiusPx, typeBg, pageAlpha);
            if (highContrast) {
              d2d.DrawRoundedRectPx(typeRect, badgeRadiusPx, colors.chipBorder, strokePx, 1.0f);
            }
            d2d.DrawTextBlock(dibDc, m_chipFont, typeTxt, clipboardComment.type, typeRect,
                              DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                              pageAlpha);
            detailRight = typeRect.left - Scale(8);
          }
          RECT detailRect = {commentRect.left, commentRect.top,
                             std::max<int>(static_cast<int>(commentRect.left), detailRight),
                             commentRect.bottom};
          if (i < m_pinnedItems.size() && m_pinnedItems[i]) {
            const int iconSize = std::clamp(static_cast<int>(detailRect.bottom - detailRect.top),
                                            Scale(12), Scale(15));
            const int iconTop =
                detailRect.top + (static_cast<int>(detailRect.bottom - detailRect.top) - iconSize) / 2;
            const RECT iconRect = {detailRect.left, iconTop, detailRect.left + iconSize,
                                   iconTop + iconSize};
            d2d.DrawPinIconPx(iconRect, mutedColor, strokePx, pageAlpha);
            detailRect.left = std::min(detailRect.right, iconRect.right + Scale(4));
          }
          d2d.DrawTextBlock(dibDc, m_metaFont, mutedColor, clipboardComment.detail, detailRect,
                            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS, m_dpi,
                            pageAlpha);
        } else {
          d2d.DrawTextBlock(dibDc, m_metaFont, mutedColor, m_comments[i], commentRect,
                            DT_LEFT | DT_TOP | DT_WORDBREAK, m_dpi, pageAlpha);
        }
      }
    }
  }

  // --- Layer 6: Horizontal Trailing Pagination (`‹ 1/3 ›`) & Breathing Pending Indicator ---
  if (isHorizontal) {
    const bool showHorizontalPageBadge = m_pages.DisplayCount() > 1;
    int trailingLeft = m_cardRect.right - hOuterPadX;
    if (showHorizontalPageBadge) {
      const std::wstring pageText = CandidatePageIndicatorText(m_pages);
      const SIZE pageTextSize = MeasureSingleLineCached(dibDc, m_metaFont, pageText);
      const int pageW = std::max(Scale(kHorizontalPageBadgeMinWidth),
                                 static_cast<int>(pageTextSize.cx) + Scale(34) + Scale(8));
      const int stripTop = m_itemRects.empty() ? m_cardRect.top : m_itemRects.front().top;
      const int stripBottom = m_itemRects.empty() ? m_cardRect.bottom : m_itemRects.back().bottom;
      const RECT pageArea = {std::max<int>(m_cardRect.left + hOuterPadX, trailingLeft - pageW), stripTop,
                             trailingLeft, stripBottom};
      PaintPageControlsD2D(dibDc, pageArea, strokePx, badgeRadiusPx, 1.0f);
      trailingLeft = pageArea.left - Scale(6);
    } else {
      m_pagePrevRect = {};
      m_pageNextRect = {};
    }

    const bool showPendingIndicator =
        m_pendingVisual && m_pendingVisualSince != 0 && animationNow >= m_pendingVisualSince &&
        animationNow - m_pendingVisualSince >= kCandidatePendingIndicatorDelayMs;
    if (showPendingIndicator) {
      float pulseAlpha = 0.85f;
      if (MotionEnabled()) {
        const double elapsedMs = static_cast<double>(animationNow - m_pendingVisualSince);
        const double phase = std::sin(elapsedMs * 6.283185307 / 900.0);
        pulseAlpha = static_cast<float>(0.42 + 0.58 * (0.5 + 0.5 * phase));
      }
      const float dotRadius = std::max(2.2f, static_cast<float>(Scale(3)) * 0.65f);
      const float cx = static_cast<float>(trailingLeft) - dotRadius - 1.0f;
      const float cy = static_cast<float>(m_cardRect.top + Scale(5)) + dotRadius;
      d2d.FillEllipsePx(cx, cy, dotRadius, dotRadius, accentColor, pulseAlpha);
    }
  }

  // --- Layer 7: Compact Single-Row Right-Click Toolbar ---
  PaintPinMenuD2D(strokePx, itemRadiusPx);

  // --- Layer 8: 1px Specular Inner Rim & Anti-Aliased Outer Card Border ---
  if (!highContrast) {
    const int rimInset = std::max(1, static_cast<int>(std::lround(strokePx)));
    const RECT rimRect = {m_cardRect.left + rimInset, m_cardRect.top + rimInset,
                          m_cardRect.right - rimInset, m_cardRect.bottom - rimInset};
    const float rimRadius = std::max(0.0f, cardRadiusPx - static_cast<float>(rimInset));
    const float rimAlpha = isDark ? (colors.isMist || colors.windowBgTo != CLR_INVALID ? 0.15f : 0.10f)
                                  : (colors.isMist || colors.windowBgTo != CLR_INVALID ? 0.52f : 0.30f);
    d2d.DrawRoundedRectPx(rimRect, rimRadius, RGB(255, 255, 255), strokePx, rimAlpha);
  }
  d2d.DrawRoundedRectPx(m_cardRect, cardRadiusPx, colors.border, strokePx,
                        highContrast ? 1.0f : colors.borderOpacity);

  return d2d.EndFrame();
}

void CCandidateWindow::PaintGdiFallback(HDC dibDc, int w, int h) {
  if (!m_paintBits || w <= 0 || h <= 0) return;
  std::fill_n(static_cast<std::uint32_t*>(m_paintBits),
              static_cast<size_t>(w) * static_cast<size_t>(h), 0u);
  const CandidateColors& colors = *m_colors;
  const RECT card = m_cardRect.right > m_cardRect.left ? m_cardRect : RECT{0, 0, w, h};
  FillRect(dibDc, &card, GetGdiCache().GetBrush(colors.windowBg));
  const auto indicator = SelectionIndicator();
  for (size_t i = 0; i < m_itemRects.size() && i < m_displayItems.size(); ++i) {
    const bool selected = static_cast<UINT>(i) == m_selectedInPage;
    const RECT& row = m_itemRects[i];
    RECT textRect = row;
    if (indicator == L"left_bar") {
      const RECT bar = SelectionBarRect(row, indicator);
      if (!IsRectEmpty(&bar)) textRect.left = std::min(row.right, bar.right + Scale(3));
    }
    if (selected) {
      FillRect(dibDc, &row, GetGdiCache().GetBrush(colors.selectedBg));
      HBRUSH accent = GetGdiCache().GetBrush(colors.selectedOutline);
      if (indicator == L"outline") {
        FrameRect(dibDc, &row, accent);
      } else {
        const RECT bar = SelectionBarRect(row, indicator);
        if (!IsRectEmpty(&bar)) FillRect(dibDc, &bar, accent);
      }
    }
    DrawTextGdiFallback(dibDc, selected && m_bodyStrongFont ? m_bodyStrongFont : m_bodyFont,
                        selected ? colors.selectedText : colors.text, m_displayItems[i],
                        textRect, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
  }
  GdiFlush();
  // Ensure opaque alpha on card pixels for UpdateLayeredWindow.
  auto* pixels = static_cast<std::uint32_t*>(m_paintBits);
  const int left = std::clamp(static_cast<int>(card.left), 0, w);
  const int right = std::clamp(static_cast<int>(card.right), 0, w);
  const int top = std::clamp(static_cast<int>(card.top), 0, h);
  const int bottom = std::clamp(static_cast<int>(card.bottom), 0, h);
  for (int y = top; y < bottom; ++y) {
    for (int x = left; x < right; ++x) {
      pixels[static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)] |=
          0xFF000000u;
    }
  }
}

bool CCandidateWindow::RenderToPaintBuffer(int w, int h) {
  const ULONGLONG paintStart = m_perfLogging ? GetTickCount64() : 0;
  if (m_perfLogging) {
    ++m_paintCount;
    ++m_fullPaintCount;
  }
  if (!EnsurePaintBuffer(w, h)) return false;

  if (!PaintD2DFrame(m_paintMemDc, w, h)) {
    PaintGdiFallback(m_paintMemDc, w, h);
  }
  GdiFlush();
  m_layoutDirty = false;
  m_fullPaintDirty = false;
  m_layeredContentValid = true;

  if (m_perfLogging) {
    const unsigned long long fullPct =
        m_paintCount == 0 ? 0 : (m_fullPaintCount * 100 / m_paintCount);
    wchar_t line[224] = {};
    swprintf_s(line,
               L"stage=CandidateWindow/Paint elapsed_ms=%llu full=1 paint_count=%llu "
               L"full_count=%llu full_pct=%llu",
               static_cast<unsigned long long>(GetTickCount64() - paintStart), m_paintCount,
               m_fullPaintCount, fullPct);
    SrfTsfPerfLog(L"perf", line);
  }
  return true;
}

void CCandidateWindow::PresentLayeredWindow(bool opacityOnly) {
  if (!m_hwnd) return;
  RECT winRect = {};
  if (!GetWindowRect(m_hwnd, &winRect)) {
    if (!m_hasTargetWindowRect) return;
    winRect = m_targetWindowRect;
  }
  int w = m_measuredWindowSize.cx > 0 ? m_measuredWindowSize.cx : (winRect.right - winRect.left);
  int h = m_measuredWindowSize.cy > 0 ? m_measuredWindowSize.cy : (winRect.bottom - winRect.top);
  if (w <= 0 || h <= 0) return;

  const bool needRender = !opacityOnly || !m_layeredContentValid || m_paintBufferW != w ||
                          m_paintBufferH != h || m_layoutDirty || m_fullPaintDirty;
  if (needRender) {
    if (!RenderToPaintBuffer(w, h)) return;
  }

  POINT dst = {winRect.left, winRect.top};
  SIZE size = {m_paintBufferW, m_paintBufferH};
  POINT src = {0, 0};
  BLENDFUNCTION blend = {};
  blend.BlendOp = AC_SRC_OVER;
  blend.SourceConstantAlpha = CurrentWindowAlpha();
  blend.AlphaFormat = AC_SRC_ALPHA;
  HDC screenDc = GetDC(nullptr);
  UpdateLayeredWindow(m_hwnd, screenDc, &dst, &size, m_paintMemDc, &src, 0, &blend, ULW_ALPHA);
  if (screenDc) ReleaseDC(nullptr, screenDc);
}

void CCandidateWindow::PaintToDc(HDC hdc) {
  if (!m_hwnd || !hdc) return;
  RECT client = {};
  GetClientRect(m_hwnd, &client);
  const int w = client.right - client.left;
  const int h = client.bottom - client.top;
  if (w <= 0 || h <= 0) return;
  if (!RenderToPaintBuffer(w, h)) return;
  BitBlt(hdc, 0, 0, w, h, m_paintMemDc, 0, 0, SRCCOPY);
}

int CCandidateWindow::HitTest(POINT pt) const {
  for (size_t i = 0; i < m_itemRects.size(); ++i) {
    if (PtInRect(&m_itemRects[i], pt)) return static_cast<int>(i);
  }
  return -1;
}

bool CCandidateWindow::PageNavEnabled(int direction) const {
  return direction != 0 && m_pages.Step(direction > 0) != CandidatePageStep::End;
}

int CCandidateWindow::HitTestPageNav(POINT pt) const {
  if (m_pages.DisplayCount() <= 1) return 0;
  if (PtInRect(&m_pagePrevRect, pt) && PageNavEnabled(-1)) return -1;
  if (PtInRect(&m_pageNextRect, pt) && PageNavEnabled(1)) return 1;
  return 0;
}

int CCandidateWindow::HitTestPinMenuRaw(POINT pt) const {
  if (!m_pinMenuVisible) return kPinMenuCommandNone;
  if (PtInRect(&m_pinMenuPinRect, pt)) return kPinMenuCommandPin;
  if (PtInRect(&m_pinMenuUnpinRect, pt)) return kPinMenuCommandUnpin;
  if (PtInRect(&m_pinMenuRemoveRect, pt)) return kPinMenuCommandRemove;
  if (PtInRect(&m_pinMenuBlockRect, pt)) return kPinMenuCommandBlock;
  if (PtInRect(&m_pinMenuTermRect, pt)) return kSrfCandidateWindowMenuTerm;
  if (PtInRect(&m_pinMenuSourceRect, pt)) return kPinMenuCommandSource;
  return kPinMenuCommandNone;
}

int CCandidateWindow::HitTestPinMenu(POINT pt) const {
  const int command = HitTestPinMenuRaw(pt);
  return PinMenuCommandEnabled(command) ? command : kPinMenuCommandNone;
}

bool CCandidateWindow::PinMenuCommandEnabled(int command) const {
  switch (command) {
    case kPinMenuCommandPin:
      return !m_pinMenuItemPinned;
    case kPinMenuCommandUnpin:
      return m_pinMenuItemPinned;
    case kPinMenuCommandRemove:
    case kPinMenuCommandBlock:
    case kSrfCandidateWindowMenuTerm:
    case kPinMenuCommandSource:
      return true;
    default:
      return false;
  }
}

void CCandidateWindow::LayoutPinMenuRect(const RECT& cardRect, int contentBottom) const {
  const LayoutSpec spec = ResolveLayoutSpec(m_style);
  const int outerPadX = Scale(spec.outerPadX);
  const int gap = Scale(6);
  const int pad = Scale(4);
  const int buttonGap = Scale(4);
  const int barHeight =
      std::max(Scale(26), Scale(static_cast<int>(m_style.candidateFontSize) + 10));
  const int top = contentBottom + gap;
  const int menuBottom = top + barHeight + pad * 2;
  m_pinMenuRect = {cardRect.left + outerPadX, top, cardRect.right - outerPadX, menuBottom};

  const int usableLeft = m_pinMenuRect.left + pad;
  const int usableRight = m_pinMenuRect.right - pad;
  const int rowTop = m_pinMenuRect.top + pad;
  const int rowBottom = rowTop + barHeight;
  const int slotW = std::max(1, (usableRight - usableLeft - buttonGap * 4) / 5);

  const RECT slot0 = {usableLeft, rowTop, usableLeft + slotW, rowBottom};
  const RECT slot1 = {slot0.right + buttonGap, rowTop, slot0.right + buttonGap + slotW, rowBottom};
  const RECT slot2 = {slot1.right + buttonGap, rowTop, slot1.right + buttonGap + slotW, rowBottom};
  const RECT slot3 = {slot2.right + buttonGap, rowTop, slot2.right + buttonGap + slotW, rowBottom};

  if (m_pinMenuItemPinned) {
    m_pinMenuPinRect = {};
    m_pinMenuUnpinRect = slot0;
  } else {
    m_pinMenuPinRect = slot0;
    m_pinMenuUnpinRect = {};
  }
  m_pinMenuRemoveRect = slot1;
  m_pinMenuBlockRect = slot2;
  m_pinMenuSourceRect = slot3;
  m_pinMenuTermRect = {slot3.right + buttonGap, rowTop, usableRight, rowBottom};
}

void CCandidateWindow::ShowPinMenu(UINT indexInPage) {
  if (!m_hwnd || !m_interactive) return;
  m_pinMenuVisible = true;
  m_pinMenuIndex = indexInPage;
  m_pinMenuItemPinned = indexInPage < m_pinnedItems.size() ? m_pinnedItems[indexInPage] : false;
  m_pinMenuHotCommand = kPinMenuCommandNone;
  m_pinMenuPressedCommand = kPinMenuCommandNone;
  m_pageNavHot = 0;
  m_pageNavPressed = 0;
  m_layoutDirty = true;
  m_fullPaintDirty = true;
  if (m_hasAnchorRect) {
    const RECT work = PlacementAreaForAnchor(&m_anchorRect, m_fullscreenOverlayPlacement);
    const int screenInset = Scale(10);
    const int maxWidth =
        std::max(Scale(260), static_cast<int>((work.right - work.left) - screenInset * 2));
    m_measuredCardSize =
        MeasureCardAndLayout(maxWidth, &m_itemRects, &m_shadowInsets, &m_cardRect);
    m_measuredWindowSize = {m_measuredCardSize.cx + m_shadowInsets.left + m_shadowInsets.right,
                            m_measuredCardSize.cy + m_shadowInsets.top + m_shadowInsets.bottom};
    const RECT rect = CalculateWindowRect(m_anchorRect, m_measuredCardSize, m_shadowInsets);
    ApplyWindowRect(rect);
  }
  PresentLayeredWindow(false);
  std::wstring line = L"indexInPage=";
  line += std::to_wstring(indexInPage);
  line += L", menuRect=(";
  line += std::to_wstring(m_pinMenuRect.left);
  line += L",";
  line += std::to_wstring(m_pinMenuRect.top);
  line += L",";
  line += std::to_wstring(m_pinMenuRect.right);
  line += L",";
  line += std::to_wstring(m_pinMenuRect.bottom);
  line += L")";
  SrfTsfDiagnosticLog(L"candidate-pin-menu.show", line.c_str());
}

void CCandidateWindow::HidePinMenu() {
  if (!m_pinMenuVisible && m_pinMenuPressedCommand == kPinMenuCommandNone &&
      m_pinMenuHotCommand == kPinMenuCommandNone) {
    return;
  }
  SrfTsfDiagnosticLog(L"candidate-pin-menu.hide", L"hide");
  m_pinMenuVisible = false;
  m_pinMenuIndex = 0;
  m_pinMenuItemPinned = false;
  m_pinMenuHotCommand = kPinMenuCommandNone;
  m_pinMenuPressedCommand = kPinMenuCommandNone;
  m_pinMenuRect = {};
  m_pinMenuPinRect = {};
  m_pinMenuUnpinRect = {};
  m_pinMenuRemoveRect = {};
  m_pinMenuBlockRect = {};
  m_pinMenuSourceRect = {};
  m_layoutDirty = true;
  m_fullPaintDirty = true;
  if (m_hwnd && m_hasAnchorRect) {
    const RECT work = PlacementAreaForAnchor(&m_anchorRect, m_fullscreenOverlayPlacement);
    const int screenInset = Scale(10);
    const int maxWidth =
        std::max(Scale(260), static_cast<int>((work.right - work.left) - screenInset * 2));
    m_measuredCardSize =
        MeasureCardAndLayout(maxWidth, &m_itemRects, &m_shadowInsets, &m_cardRect);
    m_measuredWindowSize = {m_measuredCardSize.cx + m_shadowInsets.left + m_shadowInsets.right,
                            m_measuredCardSize.cy + m_shadowInsets.top + m_shadowInsets.bottom};
    const RECT rect = CalculateWindowRect(m_anchorRect, m_measuredCardSize, m_shadowInsets);
    ApplyWindowRect(rect);
  }
  if (m_hwnd && IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
}

void CCandidateWindow::ScheduleDeferredPaint(ULONGLONG now) {
  if (!m_hwnd) return;
  const ULONGLONG elapsed =
      m_lastShowTick == 0 ? kCandidateMinImmediatePaintIntervalMs : now - m_lastShowTick;
  const UINT delay = static_cast<UINT>(
      elapsed >= kCandidateMinImmediatePaintIntervalMs
          ? 1
          : std::max<ULONGLONG>(1, kCandidateMinImmediatePaintIntervalMs - elapsed));
  if (SetTimer(m_hwnd, kCandidatePaintTimerId, delay, nullptr)) {
    m_paintTimerPending = true;
  } else {
    FlushDeferredPaint();
  }
}

void CCandidateWindow::FlushDeferredPaint() {
  FlushPendingPaint();
}

bool CCandidateWindow::ShouldAnimatePendingIndicator(ULONGLONG now) const {
  return m_style.candidateHorizontal && m_pendingVisual && m_pendingVisualSince != 0 &&
         now >= m_pendingVisualSince &&
         now - m_pendingVisualSince >= kCandidatePendingIndicatorDelayMs && MotionEnabled() &&
         m_hwnd && IsWindowVisible(m_hwnd);
}

void CCandidateWindow::UpdatePendingIndicatorTimer(bool pendingVisual) {
  if (!pendingVisual) {
    if (m_hwnd && m_pendingIndicatorTimerPending) {
      KillTimer(m_hwnd, kCandidatePendingIndicatorTimerId);
    }
    m_pendingIndicatorTimerPending = false;
    m_pendingVisualSince = 0;
    return;
  }

  if (!m_pendingVisual) {
    m_pendingVisualSince = GetTickCount64();
  }
  if (!m_hwnd || m_pendingIndicatorTimerPending) return;
  const ULONGLONG now = GetTickCount64();
  if (m_pendingVisualSince != 0 && now >= m_pendingVisualSince &&
      now - m_pendingVisualSince >= kCandidatePendingIndicatorDelayMs) {
    if (MotionEnabled()) ScheduleAnimationFrame();
    return;
  }
  if (SetTimer(m_hwnd, kCandidatePendingIndicatorTimerId, kCandidatePendingIndicatorDelayMs,
               nullptr)) {
    m_pendingIndicatorTimerPending = true;
  }
}

void CCandidateWindow::ScheduleEnvironmentRefresh() {
  if (!m_hwnd || !IsWindowVisible(m_hwnd)) return;
  if (m_environmentRefreshTimerPending) {
    KillTimer(m_hwnd, kCandidateEnvironmentRefreshTimerId);
    m_environmentRefreshTimerPending = false;
  }
  m_environmentRefreshForced = true;
  if (SetTimer(m_hwnd, kCandidateEnvironmentRefreshTimerId, kCandidateEnvironmentRefreshDelayMs,
               nullptr)) {
    m_environmentRefreshTimerPending = true;
    return;
  }
  m_environmentRefreshForced = false;
  if (m_events) m_events->OnCandidateEnvironmentChanged();
}

void CCandidateWindow::ScheduleOverlayEnvironmentPoll() {
  if (!m_gameOverlay || !m_hwnd || !IsWindowVisible(m_hwnd) || m_environmentRefreshTimerPending) {
    return;
  }
  if (!m_overlayEnvironmentValid) CaptureOverlayEnvironment();
  m_environmentRefreshForced = false;
  if (SetTimer(m_hwnd, kCandidateEnvironmentRefreshTimerId, kCandidateEnvironmentPollMs, nullptr)) {
    m_environmentRefreshTimerPending = true;
  }
}

void CCandidateWindow::CancelEnvironmentRefresh() {
  if (m_hwnd && m_environmentRefreshTimerPending) {
    KillTimer(m_hwnd, kCandidateEnvironmentRefreshTimerId);
  }
  m_environmentRefreshTimerPending = false;
  m_environmentRefreshForced = false;
}

void CCandidateWindow::FlushEnvironmentRefresh() {
  if (!m_environmentRefreshTimerPending) return;
  const bool forced = m_environmentRefreshForced;
  CancelEnvironmentRefresh();
  const bool changed = forced || OverlayEnvironmentChanged();
  if (changed && m_events && m_hwnd && IsWindowVisible(m_hwnd)) {
    m_events->OnCandidateEnvironmentChanged();
  }
  CaptureOverlayEnvironment();
  ScheduleOverlayEnvironmentPoll();
}

bool CCandidateWindow::OverlayEnvironmentChanged() {
  if (!m_gameOverlay) return false;
  if (!m_overlayTargetHwnd || !IsWindow(m_overlayTargetHwnd)) return true;

  RECT targetRect = {};
  if (!GetWindowRect(m_overlayTargetHwnd, &targetRect)) return true;
  const HMONITOR monitor = MonitorFromWindow(m_overlayTargetHwnd, MONITOR_DEFAULTTONEAREST);
  const UINT dpi = DpiForScreenRect(&targetRect);
  return !m_overlayEnvironmentValid || monitor != m_overlayObservedMonitor ||
         !EqualRect(&targetRect, &m_overlayObservedTargetRect) || dpi != m_overlayObservedDpi;
}

void CCandidateWindow::CaptureOverlayEnvironment() {
  m_overlayEnvironmentValid = false;
  m_overlayObservedMonitor = nullptr;
  m_overlayObservedTargetRect = {};
  m_overlayObservedDpi = 0;
  if (!m_gameOverlay || !m_overlayTargetHwnd || !IsWindow(m_overlayTargetHwnd)) return;

  RECT targetRect = {};
  if (!GetWindowRect(m_overlayTargetHwnd, &targetRect)) return;
  m_overlayObservedMonitor = MonitorFromWindow(m_overlayTargetHwnd, MONITOR_DEFAULTTONEAREST);
  m_overlayObservedTargetRect = targetRect;
  m_overlayObservedDpi = DpiForScreenRect(&targetRect);
  m_overlayEnvironmentValid = m_overlayObservedMonitor != nullptr;
}

void CCandidateWindow::CancelPendingHorizontalShrink() {
  if (m_hwnd && m_horizontalShrinkTimerPending) {
    KillTimer(m_hwnd, kCandidateHorizontalShrinkTimerId);
  }
  m_horizontalShrinkTimerPending = false;
  m_pendingHorizontalShrinkSize = {};
  m_pendingHorizontalShrinkAnchor = {};
  m_pendingHorizontalShrinkItemRects.clear();
}

void CCandidateWindow::SchedulePendingHorizontalShrink(const RECT& anchorRect, SIZE cardSize,
                                                       const std::vector<RECT>& itemRects) {
  if (!m_hwnd || cardSize.cx <= 0 || cardSize.cy <= 0) return;
  m_pendingHorizontalShrinkSize = cardSize;
  m_pendingHorizontalShrinkAnchor = anchorRect;
  m_pendingHorizontalShrinkItemRects = itemRects;
  if (SetTimer(m_hwnd, kCandidateHorizontalShrinkTimerId, kCandidateHorizontalShrinkDelayMs,
               nullptr)) {
    m_horizontalShrinkTimerPending = true;
  } else {
    FlushPendingHorizontalShrink();
  }
}

void CCandidateWindow::FlushPendingHorizontalShrink() {
  if (!m_hwnd) return;
  if (m_horizontalShrinkTimerPending) {
    KillTimer(m_hwnd, kCandidateHorizontalShrinkTimerId);
    m_horizontalShrinkTimerPending = false;
  }
  const SIZE targetSize = m_pendingHorizontalShrinkSize;
  const RECT targetAnchor = m_pendingHorizontalShrinkAnchor;
  std::vector<RECT> targetItemRects = std::move(m_pendingHorizontalShrinkItemRects);
  m_pendingHorizontalShrinkSize = {};
  m_pendingHorizontalShrinkAnchor = {};
  m_pendingHorizontalShrinkItemRects.clear();

  if (!IsWindowVisible(m_hwnd) || !m_style.candidateHorizontal || !m_hasAnchorRect ||
      targetSize.cx <= 0 || targetSize.cy <= 0 || targetSize.cx >= m_measuredCardSize.cx ||
      !EqualRect(&m_anchorRect, &targetAnchor)) {
    return;
  }

  m_measuredCardSize = targetSize;
  m_cardRect = {m_shadowInsets.left, m_shadowInsets.top,
                m_shadowInsets.left + m_measuredCardSize.cx,
                m_shadowInsets.top + m_measuredCardSize.cy};
  m_measuredWindowSize = {m_measuredCardSize.cx + m_shadowInsets.left + m_shadowInsets.right,
                          m_measuredCardSize.cy + m_shadowInsets.top + m_shadowInsets.bottom};
  if (!targetItemRects.empty()) {
    m_itemRects = std::move(targetItemRects);
  }
  m_needsMeasure = false;
  m_layoutDirty = true;
  m_fullPaintDirty = true;
  const RECT rect = CalculateWindowRect(m_anchorRect, m_measuredCardSize, m_shadowInsets);
  ApplyWindowRect(rect);
  PresentLayeredWindow(false);
  m_lastShowTick = GetTickCount64();
}

void CCandidateWindow::UpdateHotIndex(int hotIndex) {
  if (m_hotIndex == hotIndex) return;
  const int previous = m_hotIndex;
  m_hotIndex = hotIndex;
  StartHoverAnimation(previous, m_hotIndex);
  m_fullPaintDirty = true;
  if (m_hwnd && IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
}

void CCandidateWindow::UpdatePressedIndex(int pressedIndex) {
  if (m_pressedIndex == pressedIndex) return;
  const int previous = m_pressedIndex;
  m_pressedIndex = pressedIndex;
  StartPressAnimation(previous, m_pressedIndex);
  m_fullPaintDirty = true;
  if (m_hwnd && IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
}

void CCandidateWindow::UpdatePageNavHot(int direction) {
  if (m_pageNavHot == direction) return;
  m_pageNavHot = direction;
  m_fullPaintDirty = true;
  if (m_hwnd && IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
}

void CCandidateWindow::UpdatePinMenuHotCommand(int command) {
  if (m_pinMenuHotCommand == command) return;
  m_pinMenuHotCommand = command;
  m_fullPaintDirty = true;
  if (m_hwnd && m_pinMenuVisible && IsWindowVisible(m_hwnd)) PresentLayeredWindow(false);
}

void CCandidateWindow::BeginTrackMouseLeave() {
  if (!m_hwnd || m_trackingMouse) return;
  TRACKMOUSEEVENT tme = {};
  tme.cbSize = sizeof(tme);
  tme.dwFlags = TME_LEAVE;
  tme.hwndTrack = m_hwnd;
  if (TrackMouseEvent(&tme)) m_trackingMouse = true;
}
