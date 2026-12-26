#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <array>
#include <filesystem>
#include <memory>
#include <string>
#include <vector>

#include "ime_model.h"
#include "candidate_accessibility.h"
#include "candidate_input_pane.h"
#include "clipboard_quick_policy.h"

struct CandidateColors;

struct CandidatePageLayoutMetrics {
  std::vector<UINT> pageStarts;
  std::vector<int> itemWidths;
};

enum SrfCandidateWindowMenuCommand : int {
  kSrfCandidateWindowMenuNone = 0,
  kSrfCandidateWindowMenuPin = 1,
  kSrfCandidateWindowMenuUnpin = 2,
  kSrfCandidateWindowMenuRemoveUserPhrase = 3,
  kSrfCandidateWindowMenuBlockPhrase = 4,
  kSrfCandidateWindowMenuSource = 5,
  kSrfCandidateWindowMenuTerm = 6,
};

/// 剪贴板候选注释的拆分结果（详情 / 类型芯片），在候选变更时一次性拆分缓存，
/// 避免每帧在绘制循环里重复拆分与测量。
struct ClipboardCommentParts {
  std::wstring detail;
  std::wstring type;
};

/// 文本测量结果缓存。HFONT 与 DPI 不变时，相同文本的测量结果可复用。
struct MeasuredTextCache {
  std::wstring text;
  HFONT font = nullptr;
  UINT dpi = 0;
  SIZE size = {};

  bool Matches(HFONT f, UINT d, const std::wstring& t) const {
    return f == font && d == dpi && t == text;
  }
  void Reset() {
    text.clear();
    font = nullptr;
    dpi = 0;
    size = {};
  }
};

/// 单层透明候选窗四周为柔和双层投影预留的像素边距。
struct CandidateShadowInsets {
  int left = 0;
  int top = 0;
  int right = 0;
  int bottom = 0;
  int spread = 0;
  int offsetY = 0;

  bool operator==(const CandidateShadowInsets& other) const {
    return left == other.left && top == other.top && right == other.right &&
           bottom == other.bottom && spread == other.spread && offsetY == other.offsetY;
  }
  bool operator!=(const CandidateShadowInsets& other) const { return !(*this == other); }
};

UINT DpiForScreenRect(const RECT* rect);

CandidatePageLayoutMetrics BuildCandidatePageLayoutMetrics(const SrfUIStyle& style,
                                                           const RECT* anchorRect,
                                                           const std::vector<std::wstring>& items,
                                                           UINT dpi = 0);

/// 完整比较两个 SrfUIStyle 的所有字段。供 SetStyle() 和调用方判断样式是否变化。
bool CandidateWindowStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b);

/// 比较候选窗布局/分页相关字段；纯绘制字段变化不应触发布局重测和窗口重定位。
bool CandidateWindowLayoutStyleEquals(const SrfUIStyle& a, const SrfUIStyle& b);

void ShutdownCandidateWindowRendering();

struct ICandidateWindowEvents {
  virtual ~ICandidateWindowEvents() = default;
  virtual void OnCandidateInteractionStarted() {}
  virtual void OnCandidateSelected(UINT) {}
  virtual void OnCandidateClicked(UINT indexInPage) = 0;
  virtual void OnCandidateRightClicked(UINT indexInPage, POINT screenPoint) = 0;
  virtual void OnCandidatePinRequested(UINT indexInPage, bool pinned) = 0;
  virtual void OnCandidateMenuCommand(UINT indexInPage, int command) = 0;
  virtual void OnCandidateWheel(int wheelDelta) = 0;
  virtual void OnCandidatePageRequested(int pageDelta) { (void)pageDelta; }
  virtual void OnCandidateEnvironmentChanged() = 0;
};

class CCandidateWindow {
 public:
  CCandidateWindow();
  ~CCandidateWindow();
  CCandidateWindow(const CCandidateWindow&) = delete;
  CCandidateWindow& operator=(const CCandidateWindow&) = delete;

  void SetEvents(ICandidateWindowEvents* events);
  void SetOwnerWindow(HWND owner);
  void SetStyle(const SrfUIStyle& style);
  void SetPerfLogging(bool enabled) { m_perfLogging = enabled; }
  void SetGameOverlay(bool enabled, bool fullscreen, HWND targetHwnd);
  void PrepareResources();
  void Show(const std::wstring& title, const std::vector<std::wstring>& pageItems,
            const std::vector<std::wstring>& pageComments,
            const std::vector<std::wstring>& pageLabels, const std::vector<bool>& pagePinnedItems,
            const std::vector<bool>& pageClipboardItems, CandidatePageNavigation pages,
            UINT selectedInPage, const RECT& anchorRect,
            const std::vector<std::wstring>& modeTags = {}, bool interactive = true,
            bool pendingVisual = false);
  void Hide();
  void Destroy();
  bool IsVisible() const;
  bool HasPendingPaint() const;
  void FlushPendingPaint();
  void SetPresentationState(bool interactive, bool pendingVisual);

 private:
  HWND m_hwnd = nullptr;
  HWND m_ownerHwnd = nullptr;
  SrfCandidateAccessibility m_accessibility;
  SrfCandidateInputPane m_inputPane;
  void UpdateAccessibility();
  ICandidateWindowEvents* m_events = nullptr;
  std::wstring m_title;
  std::vector<std::wstring> m_items;
  std::vector<std::wstring> m_comments;
  std::vector<std::wstring> m_labels;
  std::vector<bool> m_pinnedItems;
  std::vector<bool> m_clipboardItems;
  std::vector<std::wstring> m_modeTags;
  std::vector<std::wstring> m_displayItems;
  std::vector<ClipboardCommentParts> m_clipboardCommentParts;
  std::vector<RECT> m_itemRects;
  CandidateShadowInsets m_shadowInsets = {};
  RECT m_cardRect = {};
  mutable RECT m_pagePrevRect = {};
  mutable RECT m_pageNextRect = {};
  CandidatePageNavigation m_pages;
  UINT m_selectedInPage = 0;
  int m_hotIndex = -1;
  int m_pressedIndex = -1;
  int m_pageNavHot = 0;
  int m_pageNavPressed = 0;
  bool m_pinMenuVisible = false;
  UINT m_pinMenuIndex = 0;
  bool m_pinMenuItemPinned = false;
  int m_pinMenuHotCommand = 0;
  int m_pinMenuPressedCommand = 0;
  int m_rightPressedIndex = -1;
  mutable RECT m_pinMenuRect = {};
  mutable RECT m_pinMenuPinRect = {};
  mutable RECT m_pinMenuUnpinRect = {};
  mutable RECT m_pinMenuRemoveRect = {};
  mutable RECT m_pinMenuBlockRect = {};
  mutable RECT m_pinMenuSourceRect = {};
  mutable RECT m_pinMenuTermRect = {};
  RECT m_anchorRect = {};
  bool m_hasAnchorRect = false;
  UINT m_dpi = 96;
  SrfUIStyle m_style = {};
  std::unique_ptr<CandidateColors> m_colors;
  SrfThemeMode m_systemTheme = SrfThemeMode::Light;
  bool m_systemAnimations = true;
  bool m_systemHighContrast = false;
  ULONGLONG m_paintGeneration = 1;
  std::filesystem::path m_customFontPath;
  std::wstring m_customFontFace;
  HFONT m_titleFont = nullptr;
  HFONT m_bodyFont = nullptr;
  HFONT m_bodyStrongFont = nullptr;
  HFONT m_metaFont = nullptr;
  HFONT m_labelFont = nullptr;
  HFONT m_chipFont = nullptr;
  HDC m_paintMemDc = nullptr;
  HBITMAP m_paintBitmap = nullptr;
  HBITMAP m_paintOldBitmap = nullptr;
  void* m_paintBits = nullptr;
  int m_paintBufferW = 0;
  int m_paintBufferH = 0;
  bool m_layeredContentValid = false;
  bool m_trackingMouse = false;
  bool m_ignoreStationaryMouse = false;
  POINT m_cursorAtShow = {};
  bool m_interactive = true;
  bool m_pendingVisual = false;
  ULONGLONG m_pendingVisualSince = 0;
  bool m_pendingIndicatorTimerPending = false;
  bool m_gameOverlay = false;
  bool m_fullscreenOverlayPlacement = false;
  HWND m_overlayTargetHwnd = nullptr;
  bool m_layoutDirty = true;
  bool m_fullPaintDirty = true;
  bool m_fontsDirty = true;
  bool m_needsMeasure = true;
  bool m_resourcesPrepared = false;
  bool m_renderResourcesPrimed = false;
  bool m_pendingStyleUpdate = false;
  bool m_pendingLayoutStyleUpdate = false;
  bool m_lastLayoutHorizontal = false;
  SrfCandidateLayoutVariant m_lastLayoutVariant = SrfCandidateLayoutVariant::Classic;
  SIZE m_measuredCardSize = {};
  SIZE m_measuredWindowSize = {};
  ULONGLONG m_lastShowTick = 0;
  RECT m_targetWindowRect = {};
  bool m_hasTargetWindowRect = false;
  bool m_paintTimerPending = false;
  bool m_animationTimerPending = false;
  bool m_horizontalShrinkTimerPending = false;
  bool m_environmentRefreshTimerPending = false;
  bool m_environmentRefreshForced = false;
  bool m_overlayEnvironmentValid = false;
  HMONITOR m_overlayObservedMonitor = nullptr;
  RECT m_overlayObservedTargetRect = {};
  UINT m_overlayObservedDpi = 0;
  SIZE m_pendingHorizontalShrinkSize = {};
  RECT m_pendingHorizontalShrinkAnchor = {};
  std::vector<RECT> m_pendingHorizontalShrinkItemRects;
  MeasuredTextCache m_titleSizeCache;
  MeasuredTextCache m_pageTextSizeCache;
  std::vector<MeasuredTextCache> m_labelSizeCache;
  UINT m_lastDisplayAbbreviateLength = 0;
  unsigned long long m_paintCount = 0;
  unsigned long long m_fullPaintCount = 0;
  bool m_perfLogging = false;

  bool m_showAnimationActive = false;
  ULONGLONG m_showAnimationStart = 0;
  int m_showAnimationDurationMs = 0;
  bool m_selectionAnimationActive = false;
  int m_selectionAnimationFrom = -1;
  int m_selectionAnimationTo = -1;
  ULONGLONG m_selectionAnimationStart = 0;
  int m_selectionAnimationDurationMs = 0;
  bool m_hoverAnimationActive = false;
  int m_hoverAnimationFrom = -1;
  int m_hoverAnimationTo = -1;
  ULONGLONG m_hoverAnimationStart = 0;
  int m_hoverAnimationDurationMs = 0;
  bool m_pressAnimationActive = false;
  int m_pressAnimationFrom = -1;
  int m_pressAnimationTo = -1;
  ULONGLONG m_pressAnimationStart = 0;
  int m_pressAnimationDurationMs = 0;
  bool m_pageAnimationActive = false;
  ULONGLONG m_pageAnimationStart = 0;
  int m_pageAnimationDurationMs = 0;

  // 上次生成字体时的 key，用于避免重复创建相同字体。
  UINT m_lastFontDpi = 0;
  std::wstring m_lastFontFace;
  UINT m_lastFontSize = 0;
  int m_lastFontWeight = 0;
  int m_lastSelectedWeight = 0;
  int m_lastLabelWeight = 0;
  int m_lastChipWeight = 0;
  std::wstring m_lastFontFile;

  bool EnsureWindow();
  void RefreshSystemAppearance();
  bool HasCandidateHeader() const;
  bool UseMinimalControls() const;
  CandidateShadowInsets ComputeShadowInsets() const;
  int ShadowMargin() const;
  BYTE CurrentWindowAlpha() const;
  void ApplyMouseTransparency();
  void RefreshFonts();
  bool PrimeRenderResources();
  void DestroyFonts();
  void RebuildDisplayItems();
  int Scale(int value) const;
  SIZE MeasureCardAndLayout(int maxWidth, std::vector<RECT>* outRects,
                            CandidateShadowInsets* outInsets = nullptr,
                            RECT* outCardRect = nullptr);
  RECT CalculateWindowRect(const RECT& anchorRect, SIZE cardSize,
                           const CandidateShadowInsets& insets);
  void ApplyWindowRect(const RECT& rect);
  void ApplyAnimatedWindowRect(float showProgress);
  void PresentLayeredWindow(bool opacityOnly = false);
  void PaintToDc(HDC hdc);
  bool RenderToPaintBuffer(int w, int h);
  bool PaintD2DFrame(HDC dibDc, int w, int h);
  void PaintGdiFallback(HDC dibDc, int w, int h);
  void PaintPageControlsD2D(HDC measureDc, const RECT& areaRect, float strokePx,
                            float badgeRadiusPx, float alpha);
  void PaintVerticalHeaderD2D(HDC measureDc, const RECT& cardRect, float cardRadiusPx,
                              float strokePx, float badgeRadiusPx);
  std::wstring_view SelectionIndicator() const;
  RECT SelectionBarRect(const RECT& rect, std::wstring_view indicator) const;
  void PaintSelectionIndicatorD2D(const RECT& rect, std::wstring_view indicator,
                                  float itemRadiusPx, float strokePx, COLORREF accentColor,
                                  float alpha);
  void PaintPinMenuD2D(float strokePx, float itemRadiusPx);
  void ReleasePaintBuffer();
  bool EnsurePaintBuffer(int w, int h);
  void ScheduleDeferredPaint(ULONGLONG now);
  void FlushDeferredPaint();
  void UpdatePendingIndicatorTimer(bool pendingVisual);
  bool ShouldAnimatePendingIndicator(ULONGLONG now) const;
  void ScheduleEnvironmentRefresh();
  void ScheduleOverlayEnvironmentPoll();
  void CancelEnvironmentRefresh();
  void FlushEnvironmentRefresh();
  bool OverlayEnvironmentChanged();
  void CaptureOverlayEnvironment();
  void CancelPendingHorizontalShrink();
  void SchedulePendingHorizontalShrink(const RECT& anchorRect, SIZE cardSize,
                                       const std::vector<RECT>& itemRects);
  void FlushPendingHorizontalShrink();
  SIZE MeasureSingleLineCached(HDC hdc, HFONT font, const std::wstring& text);
  SIZE MeasureLabelCached(HDC hdc, const std::wstring& text, size_t index);
  void ClearMeasuredTextCaches();
  int HitTest(POINT pt) const;
  int HitTestPageNav(POINT pt) const;
  bool PageNavEnabled(int direction) const;
  int HitTestPinMenuRaw(POINT pt) const;
  int HitTestPinMenu(POINT pt) const;
  bool PinMenuCommandEnabled(int command) const;
  void ShowPinMenu(UINT indexInPage);
  void HidePinMenu();
  void LayoutPinMenuRect(const RECT& cardRect, int contentBottom) const;
  void UpdateHotIndex(int hotIndex);
  void UpdatePressedIndex(int pressedIndex);
  void UpdatePageNavHot(int direction);
  void UpdatePinMenuHotCommand(int command);
  void BeginTrackMouseLeave();
  bool MotionEnabled() const;
  int ResolveAnimationDuration(int skinDuration, int fallbackMs) const;
  void StartShowAnimation();
  void StartSelectionAnimation(int previousIndex, int nextIndex);
  void StartHoverAnimation(int previousIndex, int nextIndex);
  void StartPressAnimation(int previousIndex, int nextIndex);
  void StartPageAnimation();
  void CancelAnimations(bool restoreWindowState);
  void ScheduleAnimationFrame();
  void AdvanceAnimations();

  static ATOM EnsureWindowClass();
  static LRESULT CALLBACK WndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam);
};
