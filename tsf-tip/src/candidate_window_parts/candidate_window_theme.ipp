// Candidate-window theme colors and contrast helpers.

struct CandidateColors {
  COLORREF windowBg = RGB(255, 255, 255);
  COLORREF windowBgTo = CLR_INVALID;  // Gradient end color
  COLORREF headerBg = RGB(245, 244, 252);
  COLORREF headerBgTo = CLR_INVALID;  // Gradient end color
  COLORREF border = RGB(216, 217, 229);
  COLORREF divider = CLR_INVALID;  // Divider line color
  COLORREF itemBg = RGB(255, 255, 255);
  COLORREF itemBorder = RGB(255, 255, 255);
  COLORREF hoverBg = RGB(241, 238, 255);
  COLORREF hoverText = CLR_INVALID;
  COLORREF hoverBorder = RGB(241, 238, 255);
  COLORREF selectedBg = RGB(96, 70, 200);
  COLORREF selectedBorder = RGB(96, 70, 200);
  COLORREF pressedBg = RGB(81, 54, 174);
  COLORREF pressedBorder = RGB(81, 54, 174);
  COLORREF text = RGB(32, 33, 42);
  COLORREF mutedText = RGB(104, 107, 120);
  COLORREF selectedText = RGB(255, 255, 255);
  COLORREF selectedMutedText = RGB(244, 241, 255);
  COLORREF selectedOutline = RGB(96, 70, 200);
  COLORREF badgeBg = RGB(255, 255, 255);
  COLORREF badgeBorder = RGB(255, 255, 255);
  COLORREF badgeText = RGB(104, 107, 120);
  COLORREF chipBg = RGB(234, 229, 255);
  COLORREF chipBorder = RGB(234, 229, 255);
  COLORREF chipText = RGB(85, 56, 188);
  COLORREF chipActiveBg = RGB(96, 70, 200);
  COLORREF chipActiveBorder = RGB(96, 70, 200);
  COLORREF chipActiveText = RGB(255, 255, 255);
  float borderOpacity = 0.86f;
  float dividerOpacity = 0.48f;
  float shadowOpacity = 0.08f;
  int shadowSize = 8;
  bool shadowEnabled = true;
  bool isMist = false;  // Soft mist gradient; no backdrop blur.
};

COLORREF AlphaBlendColor(COLORREF fg, COLORREF bg, float alpha) {
  const int a = static_cast<int>(std::clamp(alpha, 0.0f, 1.0f) * 255);
  const int r = (GetRValue(fg) * a + GetRValue(bg) * (255 - a)) / 255;
  const int g = (GetGValue(fg) * a + GetGValue(bg) * (255 - a)) / 255;
  const int b = (GetBValue(fg) * a + GetBValue(bg) * (255 - a)) / 255;
  return RGB(r, g, b);
}

double ToLinearLumaChannel(int channel) {
  const double s = static_cast<double>(channel) / 255.0;
  return s <= 0.04045 ? (s / 12.92) : pow((s + 0.055) / 1.055, 2.4);
}

double RelativeLuminance(COLORREF color) {
  const double r = ToLinearLumaChannel(GetRValue(color));
  const double g = ToLinearLumaChannel(GetGValue(color));
  const double b = ToLinearLumaChannel(GetBValue(color));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

double ContrastRatio(COLORREF a, COLORREF b) {
  const double l1 = RelativeLuminance(a);
  const double l2 = RelativeLuminance(b);
  const double hi = std::max(l1, l2);
  const double lo = std::min(l1, l2);
  return (hi + 0.05) / (lo + 0.05);
}

double MinContrastAgainst(COLORREF text, const COLORREF* backgrounds, size_t count) {
  if (!backgrounds || count == 0) return 0.0;
  double minRatio = ContrastRatio(text, backgrounds[0]);
  for (size_t i = 1; i < count; ++i) {
    minRatio = std::min(minRatio, ContrastRatio(text, backgrounds[i]));
  }
  return minRatio;
}

COLORREF EnsureReadableTextColor(COLORREF preferred, const COLORREF* backgrounds, size_t count,
                                 double minContrast) {
  if (!backgrounds || count == 0) return preferred;
  const double preferredMin = MinContrastAgainst(preferred, backgrounds, count);
  if (preferredMin >= minContrast) return preferred;

  const COLORREF white = RGB(255, 255, 255);
  const COLORREF black = RGB(0, 0, 0);
  const double whiteMin = MinContrastAgainst(white, backgrounds, count);
  const double blackMin = MinContrastAgainst(black, backgrounds, count);
  const COLORREF target = whiteMin >= blackMin ? white : black;
  const double targetMin = std::max(whiteMin, blackMin);
  if (targetMin < minContrast) return target;

  // Gently nudge along the original hue toward black/white until contrast meets minContrast,
  // preserving soft theme palettes and visual hierarchy instead of snapping to harsh pure black/white.
  float lo = 0.0f;
  float hi = 1.0f;
  COLORREF best = target;
  for (int iter = 0; iter < 12; ++iter) {
    const float mid = (lo + hi) * 0.5f;
    const COLORREF candidate = AlphaBlendColor(target, preferred, mid);
    if (MinContrastAgainst(candidate, backgrounds, count) >= minContrast) {
      best = candidate;
      hi = mid;
    } else {
      lo = mid;
    }
  }
  return best;
}

bool IsDarkSurface(COLORREF color) {
  return RelativeLuminance(color) < 0.25;
}

// Unselected rows have no card fill. Check the actual window/gradient or the
// current interaction fill, never unrelated backgrounds or border colors.
COLORREF CandidateRowTextColor(COLORREF preferred, const CandidateColors& colors, bool filledRow,
                               COLORREF rowFill, double minContrast) {
  const COLORREF backgrounds[] = {
      filledRow ? rowFill : colors.windowBg,
      filledRow ? rowFill
                : (colors.windowBgTo == CLR_INVALID ? colors.windowBg : colors.windowBgTo)};
  return EnsureReadableTextColor(preferred, backgrounds, _countof(backgrounds), minContrast);
}

CandidateColors ResolveColors(const SrfUIStyle& style,
                              SrfThemeMode systemTheme = SrfThemeMode::Light) {
  const auto theme = style.themeMode == SrfThemeMode::Auto ||
                             systemTheme == SrfThemeMode::HighContrast
                         ? systemTheme
                         : style.themeMode;
  CandidateColors colors = {};
  // Set divider defaults based on theme
  if (theme == SrfThemeMode::Dark) {
    colors.windowBg = RGB(34, 34, 41);
    colors.headerBg = RGB(43, 42, 52);
    colors.border = RGB(72, 72, 82);
    colors.divider = RGB(55, 55, 64);
    colors.itemBg = RGB(34, 34, 41);
    colors.itemBorder = RGB(34, 34, 41);
    colors.hoverBg = RGB(52, 48, 71);
    colors.hoverBorder = RGB(52, 48, 71);
    colors.selectedBg = RGB(110, 82, 214);
    colors.selectedBorder = RGB(110, 82, 214);
    colors.pressedBg = RGB(81, 54, 174);
    colors.pressedBorder = RGB(81, 54, 174);
    colors.text = RGB(242, 242, 245);
    colors.mutedText = RGB(168, 169, 182);
    colors.selectedText = RGB(255, 255, 255);
    colors.selectedMutedText = RGB(244, 241, 255);
    colors.badgeBg = RGB(34, 34, 41);
    colors.badgeBorder = RGB(34, 34, 41);
    colors.badgeText = RGB(168, 169, 182);
    colors.chipBg = RGB(65, 55, 102);
    colors.chipBorder = RGB(65, 55, 102);
    colors.chipText = RGB(182, 168, 255);
    colors.chipActiveBg = RGB(110, 82, 214);
    colors.chipActiveBorder = RGB(110, 82, 214);
    colors.chipActiveText = RGB(255, 255, 255);
    colors.selectedOutline = RGB(110, 82, 214);
  } else if (theme == SrfThemeMode::HighContrast) {
    const COLORREF highlight = GetSysColor(COLOR_HIGHLIGHT);
    const COLORREF highlightText = GetSysColor(COLOR_HIGHLIGHTTEXT);
    const COLORREF hotlight = GetSysColor(COLOR_HOTLIGHT);
    colors.windowBg = RGB(0, 0, 0);
    colors.headerBg = RGB(0, 0, 0);
    colors.border = RGB(255, 255, 255);
    colors.divider = RGB(128, 128, 128);
    colors.itemBg = RGB(0, 0, 0);
    colors.itemBorder = RGB(255, 255, 255);
    colors.hoverBg = RGB(28, 28, 28);
    colors.hoverBorder = hotlight == RGB(0, 0, 0) ? RGB(255, 255, 255) : hotlight;
    colors.selectedBg = highlight;
    colors.selectedBorder = RGB(255, 255, 255);
    colors.pressedBg = AlphaBlendColor(highlight, RGB(0, 0, 0), 0.82f);
    colors.pressedBorder = RGB(255, 255, 255);
    colors.text = RGB(255, 255, 255);
    colors.mutedText = RGB(214, 214, 214);
    colors.selectedText = highlightText;
    colors.selectedMutedText = highlightText;
    colors.badgeBg = RGB(0, 0, 0);
    colors.badgeBorder = RGB(255, 255, 255);
    colors.badgeText = RGB(255, 255, 255);
    colors.chipBg = RGB(0, 0, 0);
    colors.chipBorder = RGB(255, 255, 255);
    colors.chipText = RGB(255, 255, 255);
    colors.chipActiveBg = highlight;
    colors.chipActiveBorder = RGB(255, 255, 255);
    colors.chipActiveText = highlightText;
    colors.selectedOutline = RGB(255, 255, 255);
  } else {
    // Light: divider defaults
    colors.divider = RGB(230, 231, 237);
    colors.dividerOpacity = 0.20f;
    colors.selectedOutline = RGB(96, 70, 200);
  }

  // Apply material effects
  if (theme == SrfThemeMode::HighContrast) return colors;
  const SrfCandidateMaterial material = style.candidateMaterial;
  if (material == SrfCandidateMaterial::Gradient) {
    if (theme == SrfThemeMode::Dark) {
      colors.windowBgTo = RGB(37, 39, 45);
      colors.headerBgTo = RGB(50, 54, 62);
    } else if (theme != SrfThemeMode::HighContrast) {
      colors.windowBgTo = RGB(245, 244, 252);
      colors.headerBgTo = RGB(234, 229, 255);
    }
  } else if (material == SrfCandidateMaterial::Mist) {
    colors.isMist = true;
    colors.shadowOpacity = 0.06f;
    colors.shadowSize = 5;
    if (theme == SrfThemeMode::Dark) {
      colors.windowBg = RGB(35, 37, 42);
      colors.windowBgTo = RGB(28, 30, 34);
      colors.headerBg = RGB(42, 45, 52);
      colors.headerBgTo = RGB(38, 40, 47);
    } else if (theme != SrfThemeMode::HighContrast) {
      colors.windowBg = RGB(255, 255, 255);
      colors.windowBgTo = RGB(245, 244, 252);
      colors.headerBg = RGB(245, 244, 252);
      colors.headerBgTo = RGB(234, 229, 255);
    }
  }

  // Apply skin overrides
  if (style.skinLoaded) {
    if (style.skinWindowBg != CLR_INVALID) colors.windowBg = style.skinWindowBg;
    if (style.skinWindowBgTo != CLR_INVALID) colors.windowBgTo = style.skinWindowBgTo;
    if (style.skinHeaderBg != CLR_INVALID) colors.headerBg = style.skinHeaderBg;
    if (style.skinHeaderBgTo != CLR_INVALID) colors.headerBgTo = style.skinHeaderBgTo;
    if (style.skinBorder != CLR_INVALID) colors.border = style.skinBorder;
    if (style.skinDivider != CLR_INVALID) colors.divider = style.skinDivider;
    if (style.skinText != CLR_INVALID) colors.text = style.skinText;
    if (style.skinMutedText != CLR_INVALID) colors.mutedText = style.skinMutedText;
    if (style.skinBadgeBg != CLR_INVALID) colors.badgeBg = style.skinBadgeBg;
    if (style.skinBadgeBorder != CLR_INVALID) colors.badgeBorder = style.skinBadgeBorder;
    if (style.skinBadgeText != CLR_INVALID) colors.badgeText = style.skinBadgeText;
    if (style.skinHoverBg != CLR_INVALID) colors.hoverBg = style.skinHoverBg;
    colors.hoverText = style.skinHoverText;
    if (style.skinHoverBorder != CLR_INVALID) colors.hoverBorder = style.skinHoverBorder;
    if (style.skinItemBg != CLR_INVALID) colors.itemBg = style.skinItemBg;
    if (style.skinItemBorder != CLR_INVALID) colors.itemBorder = style.skinItemBorder;
    if (style.skinSelectedBg != CLR_INVALID) colors.selectedBg = style.skinSelectedBg;
    if (style.skinSelectedBorder != CLR_INVALID) colors.selectedBorder = style.skinSelectedBorder;
    if (style.skinPressedBg != CLR_INVALID) colors.pressedBg = style.skinPressedBg;
    if (style.skinPressedBorder != CLR_INVALID) colors.pressedBorder = style.skinPressedBorder;
    if (style.skinSelectedText != CLR_INVALID) colors.selectedText = style.skinSelectedText;
    if (style.skinSelectedMutedText != CLR_INVALID)
      colors.selectedMutedText = style.skinSelectedMutedText;
    if (style.skinChipBg != CLR_INVALID) colors.chipBg = style.skinChipBg;
    if (style.skinChipBorder != CLR_INVALID) colors.chipBorder = style.skinChipBorder;
    if (style.skinChipText != CLR_INVALID) colors.chipText = style.skinChipText;
    if (style.skinChipActiveBg != CLR_INVALID) colors.chipActiveBg = style.skinChipActiveBg;
    if (style.skinChipActiveBorder != CLR_INVALID)
      colors.chipActiveBorder = style.skinChipActiveBorder;
    if (style.skinChipActiveText != CLR_INVALID) colors.chipActiveText = style.skinChipActiveText;
    if (style.skinSelectedOutline != CLR_INVALID)
      colors.selectedOutline = style.skinSelectedOutline;
    colors.borderOpacity = style.skinBorderOpacity;
    colors.dividerOpacity = style.skinDividerOpacity;
    colors.shadowOpacity = style.skinShadowOpacity;
    colors.shadowSize = style.skinShadowSize;
    colors.shadowEnabled = style.skinShadowEnabled;
  }

  // If divider not set, derive from border
  if (colors.divider == CLR_INVALID) {
    colors.divider = AlphaBlendColor(colors.border, colors.windowBg, 0.5f);
  }

  // 皮肤可能配置出低对比配色。这里仅在可读性不足时自动矫正文本颜色。
  // Keep unrelated interaction surfaces out of each color's contrast check.
  // Per-row painting checks the current fill again, including animation frames.
  const COLORREF normalBackgrounds[] = {
      colors.windowBg, colors.windowBgTo == CLR_INVALID ? colors.windowBg : colors.windowBgTo};
  colors.text =
      EnsureReadableTextColor(colors.text, normalBackgrounds, _countof(normalBackgrounds), 4.5);
  colors.mutedText = EnsureReadableTextColor(colors.mutedText, normalBackgrounds,
                                             _countof(normalBackgrounds), 4.5);
  colors.badgeText = EnsureReadableTextColor(colors.badgeText, &colors.badgeBg, 1, 4.5);

  const COLORREF selectedBackgrounds[] = {colors.selectedBg};
  colors.selectedText = EnsureReadableTextColor(colors.selectedText, selectedBackgrounds,
                                                _countof(selectedBackgrounds), 4.5);
  colors.selectedMutedText = EnsureReadableTextColor(colors.selectedMutedText, selectedBackgrounds,
                                                     _countof(selectedBackgrounds), 4.5);
  colors.chipText = EnsureReadableTextColor(colors.chipText, &colors.chipBg, 1, 4.5);
  colors.chipActiveText =
      EnsureReadableTextColor(colors.chipActiveText, &colors.chipActiveBg, 1, 4.5);

  return colors;
}
