// Font fallback, Direct2D/DirectWrite batched rendering, dual-layer shadows, and text layout caches.

template <typename T>
void DeleteGdiObject(T* handle) {
  if (handle) DeleteObject(handle);
}

bool TextMayNeedEmojiFallback(const std::wstring& text) {
  for (size_t i = 0; i < text.size(); ++i) {
    const wchar_t ch = text[i];
    if (ch >= 0x2600 && ch <= 0x27BF) return true;
    if (ch >= 0xE000 && ch <= 0xF8FF) return true;
    if (ch >= 0xFE00 && ch <= 0xFE0F) return true;
    if (ch >= 0xD800 && ch <= 0xDBFF && i + 1 < text.size()) {
      const wchar_t lo = text[i + 1];
      if (lo >= 0xDC00 && lo <= 0xDFFF) {
        const uint32_t codepoint = 0x10000u + ((static_cast<uint32_t>(ch) - 0xD800u) << 10) +
                                   (static_cast<uint32_t>(lo) - 0xDC00u);
        if ((codepoint >= 0x1F000u && codepoint <= 0x1FAFFu) ||
            (codepoint >= 0x1FC00u && codepoint <= 0x1FFFFu)) {
          return true;
        }
      }
    }
  }
  return false;
}

struct EmojiFontCache {
  HFONT font = nullptr;
  int height = 0;
  int weight = 0;

  ~EmojiFontCache() { DeleteGdiObject(font); }

  HFONT Get(HFONT baseFont) {
    if (!baseFont) return nullptr;
    LOGFONTW lf = {};
    if (!GetObjectW(baseFont, sizeof(lf), &lf)) return nullptr;
    const int nextHeight = lf.lfHeight;
    const int nextWeight = lf.lfWeight;
    if (font && height == nextHeight && weight == nextWeight) return font;
    DeleteGdiObject(font);
    wcscpy_s(lf.lfFaceName, L"Segoe UI Emoji");
    lf.lfWeight = nextWeight;
    lf.lfQuality = CLEARTYPE_QUALITY;
    font = CreateFontIndirectW(&lf);
    height = nextHeight;
    weight = nextWeight;
    return font;
  }
};

HFONT ResolveTextFont(HFONT font, const std::wstring& text) {
  if (!TextMayNeedEmojiFallback(text)) return font;
  thread_local EmojiFontCache emojiCache;
  HFONT emojiFont = emojiCache.Get(font);
  return emojiFont ? emojiFont : font;
}

struct DirectWriteFontSpec {
  std::wstring family = kDefaultCandidateFontFace;
  DWRITE_FONT_WEIGHT weight = DWRITE_FONT_WEIGHT_NORMAL;
  DWRITE_FONT_STYLE style = DWRITE_FONT_STYLE_NORMAL;
  DWRITE_FONT_STRETCH stretch = DWRITE_FONT_STRETCH_NORMAL;
  float sizeDip = 14.0f;
  UINT dpi = 96;
};

struct DirectShadowParams {
  int windowW = 0;
  int windowH = 0;
  RECT cardRect = {};
  float radiusPx = 0.0f;
  int spreadPx = 0;
  int offsetYPx = 0;
  float shadowOpacity = 0.0f;
  bool darkTheme = false;

  bool Matches(const DirectShadowParams& other) const {
    return windowW == other.windowW && windowH == other.windowH &&
           EqualRect(&cardRect, &other.cardRect) &&
           std::abs(radiusPx - other.radiusPx) < 0.05f && spreadPx == other.spreadPx &&
           offsetYPx == other.offsetYPx &&
           std::abs(shadowOpacity - other.shadowOpacity) < 0.001f &&
           darkTheme == other.darkTheme;
  }
};

double SignedDistanceToRoundedRectD2D(double x, double y, double left, double top, double right,
                                      double bottom, double radius) {
  const double cx = (left + right) * 0.5;
  const double cy = (top + bottom) * 0.5;
  const double hx = std::max(0.0, (right - left) * 0.5);
  const double hy = std::max(0.0, (bottom - top) * 0.5);
  const double r = std::clamp(radius, 0.0, std::min(hx, hy));
  const double qx = std::abs(x - cx) - (hx - r);
  const double qy = std::abs(y - cy) - (hy - r);
  if (qx <= 0.0 || qy <= 0.0) return std::max(qx, qy) - r;
  return std::sqrt(qx * qx + qy * qy) - r;
}

UINT DpiFromHdc(HDC hdc) {
  if (!hdc) return 96;
  const int dpi = GetDeviceCaps(hdc, LOGPIXELSX);
  return dpi > 0 ? static_cast<UINT>(dpi) : 96u;
}

UINT ResolveTextRenderDpi(HDC hdc, UINT requestedDpi) {
  const UINT hdcDpi = DpiFromHdc(hdc);
  const UINT resolved = requestedDpi == 0 ? hdcDpi : requestedDpi;
  if (requestedDpi != 0 && hdcDpi != 0 &&
      std::abs(static_cast<int>(hdcDpi) - static_cast<int>(requestedDpi)) >= 2) {
    thread_local ULONGLONG lastLogTick = 0;
    const ULONGLONG now = GetTickCount64();
    if (lastLogTick == 0 || now < lastLogTick || now - lastLogTick >= 1000) {
      lastLogTick = now;
      wchar_t line[96] = {};
      swprintf_s(line, L"hdc_dpi=%u, requested_dpi=%u", hdcDpi, requestedDpi);
      SrfTsfPerfLog(L"candidate-window.dpi-mismatch", line);
    }
  }
  return resolved == 0 ? 96u : resolved;
}

float PixelsToDips(float px, UINT dpi) {
  return px * 96.0f / static_cast<float>(dpi == 0 ? 96u : dpi);
}

float DipsToPixels(float dip, UINT dpi) {
  return dip * static_cast<float>(dpi == 0 ? 96u : dpi) / 96.0f;
}

D2D1_RECT_F PixelRectToDipRect(const RECT& rect, UINT dpi) {
  return {PixelsToDips(static_cast<float>(rect.left), dpi),
          PixelsToDips(static_cast<float>(rect.top), dpi),
          PixelsToDips(static_cast<float>(rect.right), dpi),
          PixelsToDips(static_cast<float>(rect.bottom), dpi)};
}

bool EqualInsensitive(const std::wstring& a, const std::wstring& b) {
  if (a.size() != b.size()) return false;
  for (size_t i = 0; i < a.size(); ++i) {
    if (towlower(a[i]) != towlower(b[i])) return false;
  }
  return true;
}

DirectWriteFontSpec DirectWriteFontSpecFromHfont(HFONT font, UINT dpi) {
  DirectWriteFontSpec spec = {};
  spec.dpi = dpi == 0 ? 96u : dpi;
  if (!font) return spec;
  LOGFONTW lf = {};
  if (!GetObjectW(font, sizeof(lf), &lf)) return spec;
  if (lf.lfFaceName[0] != L'\0') spec.family = lf.lfFaceName;
  const int resolvedWeight = lf.lfWeight > 0 ? lf.lfWeight : FW_NORMAL;
  spec.weight = static_cast<DWRITE_FONT_WEIGHT>(std::clamp(resolvedWeight, 100, 999));
  spec.style = lf.lfItalic ? DWRITE_FONT_STYLE_ITALIC : DWRITE_FONT_STYLE_NORMAL;
  spec.sizeDip = PixelsToDips(
      static_cast<float>(std::max(1, std::abs(static_cast<int>(lf.lfHeight)))), spec.dpi);
  return spec;
}

D2D1_COLOR_F ToD2DColor(COLORREF color, float alpha = 1.0f) {
  return {GetRValue(color) / 255.0f, GetGValue(color) / 255.0f, GetBValue(color) / 255.0f,
          std::clamp(alpha, 0.0f, 1.0f)};
}

DWRITE_TEXT_ALIGNMENT ResolveDirectWriteTextAlignment(UINT format) {
  if (format & DT_RIGHT) return DWRITE_TEXT_ALIGNMENT_TRAILING;
  if (format & DT_CENTER) return DWRITE_TEXT_ALIGNMENT_CENTER;
  return DWRITE_TEXT_ALIGNMENT_LEADING;
}

DWRITE_PARAGRAPH_ALIGNMENT ResolveDirectWriteParagraphAlignment(UINT format) {
  if (format & DT_BOTTOM) return DWRITE_PARAGRAPH_ALIGNMENT_FAR;
  if (format & DT_VCENTER) return DWRITE_PARAGRAPH_ALIGNMENT_CENTER;
  return DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
}

DWRITE_WORD_WRAPPING ResolveDirectWriteWrapping(UINT format) {
  if (format & DT_SINGLELINE) return DWRITE_WORD_WRAPPING_NO_WRAP;
  return (format & DT_WORDBREAK) ? DWRITE_WORD_WRAPPING_WRAP : DWRITE_WORD_WRAPPING_NO_WRAP;
}

D2D1_DRAW_TEXT_OPTIONS DirectWriteDrawOptions() {
  D2D1_DRAW_TEXT_OPTIONS options = D2D1_DRAW_TEXT_OPTIONS_CLIP;
#ifdef D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT
  options = static_cast<D2D1_DRAW_TEXT_OPTIONS>(options | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
#endif
  return options;
}

template <class T, size_t Capacity>
class DirectWriteLru {
 public:
  bool Get(const std::wstring& key, Microsoft::WRL::ComPtr<T>* out) {
    auto found = entries_.find(key);
    if (found == entries_.end()) return false;
    order_.splice(order_.begin(), order_, found->second);
    *out = found->second->second;
    return true;
  }

  void Put(std::wstring key, const Microsoft::WRL::ComPtr<T>& value) {
    order_.emplace_front(std::move(key), value);
    try {
      entries_.emplace(order_.front().first, order_.begin());
    } catch (...) {
      order_.pop_front();
      throw;
    }
    if (entries_.size() > Capacity) {
      entries_.erase(order_.back().first);
      order_.pop_back();
    }
  }

  void Clear() {
    entries_.clear();
    order_.clear();
  }

 private:
  using List = std::list<std::pair<std::wstring, Microsoft::WRL::ComPtr<T>>>;
  List order_;
  std::unordered_map<std::wstring, typename List::iterator> entries_;
};

class DirectTextRenderer {
 public:
  std::wstring ReadFontFamilyName(const std::filesystem::path& fontPath) {
    if (fontPath.empty() || !EnsureDWriteFactory()) return {};
    Microsoft::WRL::ComPtr<IDWriteFactory3> factory;
    Microsoft::WRL::ComPtr<IDWriteFontFaceReference> reference;
    Microsoft::WRL::ComPtr<IDWriteFontFace3> face;
    if (FAILED(m_dwriteFactory.As(&factory)) ||
        FAILED(factory->CreateFontFaceReference(fontPath.c_str(), nullptr, 0,
                                                DWRITE_FONT_SIMULATIONS_NONE, &reference)) ||
        FAILED(reference->CreateFontFace(&face))) {
      return {};
    }

    Microsoft::WRL::ComPtr<IDWriteLocalizedStrings> names;
    BOOL exists = FALSE;
    if (FAILED(face->GetInformationalStrings(DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES, &names,
                                             &exists)) ||
        !exists) {
      if (FAILED(face->GetFamilyNames(names.ReleaseAndGetAddressOf()))) return {};
    }
    if (!names || names->GetCount() == 0) return {};
    wchar_t locale[LOCALE_NAME_MAX_LENGTH] = {};
    UINT32 index = 0;
    BOOL found = FALSE;
    if (GetUserDefaultLocaleName(locale, LOCALE_NAME_MAX_LENGTH) != 0) {
      names->FindLocaleName(locale, &index, &found);
    }
    if (!found) names->FindLocaleName(L"en-us", &index, &found);
    wchar_t family[LF_FACESIZE] = {};
    if (FAILED(names->GetString(found ? index : 0, family, LF_FACESIZE))) return {};
    return family;
  }

  void ConfigureCustomFont(const std::filesystem::path& path, const std::wstring& family) {
    if (path == m_customFontPath && family == m_customFontFamily) return;
    m_customFontPath = path;
    m_customFontFamily = family;
    m_customCollection.Reset();
    m_customFamilyAvailable = false;
    ++m_customGeneration;
    ClearTextCaches();

    if (path.empty() || family.empty() || !EnsureFactories()) return;

    Microsoft::WRL::ComPtr<IDWriteFactory3> factory3;
    if (FAILED(m_dwriteFactory.As(&factory3)) || !factory3) return;

    Microsoft::WRL::ComPtr<IDWriteFontFile> fontFile;
    HRESULT hr = m_dwriteFactory->CreateFontFileReference(path.c_str(), nullptr, &fontFile);
    if (FAILED(hr) || !fontFile) return;

    Microsoft::WRL::ComPtr<IDWriteFontSetBuilder> builder;
    hr = factory3->CreateFontSetBuilder(&builder);
    if (FAILED(hr) || !builder) return;

    Microsoft::WRL::ComPtr<IDWriteFontSetBuilder1> builder1;
    if (SUCCEEDED(builder.As(&builder1)) && builder1) {
      hr = builder1->AddFontFile(fontFile.Get());
      if (FAILED(hr)) return;
    } else {
      Microsoft::WRL::ComPtr<IDWriteFontFaceReference> faceReference;
      hr = factory3->CreateFontFaceReference(fontFile.Get(), 0, DWRITE_FONT_SIMULATIONS_NONE,
                                             &faceReference);
      if (FAILED(hr) || !faceReference) return;
      hr = builder->AddFontFaceReference(faceReference.Get());
      if (FAILED(hr)) return;
    }

    Microsoft::WRL::ComPtr<IDWriteFontSet> fontSet;
    hr = builder->CreateFontSet(&fontSet);
    if (FAILED(hr) || !fontSet) return;

    Microsoft::WRL::ComPtr<IDWriteFontCollection1> collection;
    hr = factory3->CreateFontCollectionFromFontSet(fontSet.Get(), &collection);
    if (FAILED(hr) || !collection) return;

    m_customCollection = collection;
    m_customFamilyAvailable =
        IsFamilyAvailableInCollection(m_customCollection.Get(), m_customFontFamily);
    if (!m_customFamilyAvailable) {
      m_customCollection.Reset();
    }
  }

  bool PrimeRenderTarget(HDC hdc, const RECT& rect, UINT dpi) {
    return EnsureRenderTarget(hdc, rect, dpi);
  }

  bool BeginFrame(HDC hdc, int widthPx, int heightPx, UINT dpi) {
    if (!hdc || widthPx <= 0 || heightPx <= 0) return false;
    const UINT resolvedDpi = ResolveTextRenderDpi(hdc, dpi);
    const RECT bounds = {0, 0, widthPx, heightPx};
    if (!EnsureRenderTarget(hdc, bounds, resolvedDpi)) return false;
    m_frameActive = true;
    m_frameDpi = resolvedDpi;
    m_clipLayerDepth = 0;
    m_renderTarget->BeginDraw();
    m_renderTarget->SetTransform(D2D1::Matrix3x2F::Identity());
    m_renderTarget->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
    return true;
  }

  bool EndFrame() {
    if (!m_frameActive || !m_renderTarget) {
      m_frameActive = false;
      m_clipLayerDepth = 0;
      return false;
    }
    while (m_clipLayerDepth > 0) {
      m_renderTarget->PopLayer();
      --m_clipLayerDepth;
    }
    m_frameActive = false;
    const HRESULT hr = m_renderTarget->EndDraw();
    if (hr == D2DERR_RECREATE_TARGET) {
      ResetRenderTarget();
      return false;
    }
    return SUCCEEDED(hr);
  }

  bool IsFrameActive() const { return m_frameActive && m_renderTarget != nullptr; }

  void DrawDualLayerShadow(const DirectShadowParams& params) {
    if (!IsFrameActive() || params.windowW <= 0 || params.windowH <= 0 || params.spreadPx <= 0 ||
        params.shadowOpacity <= 0.001f) {
      return;
    }
    if (!EnsureShadowBitmap(params)) return;
    const D2D1_RECT_F dest = {0.0f, 0.0f,
                              PixelsToDips(static_cast<float>(params.windowW), m_frameDpi),
                              PixelsToDips(static_cast<float>(params.windowH), m_frameDpi)};
    m_renderTarget->DrawBitmap(m_shadowBitmap.Get(), dest, 1.0f,
                               D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
  }

  void FillRectPx(const RECT& rect, COLORREF fill, float alpha = 1.0f) {
    if (!IsFrameActive() || rect.right <= rect.left || rect.bottom <= rect.top || alpha <= 0.001f)
      return;
    if (!EnsureBrush(fill, alpha)) return;
    m_renderTarget->FillRectangle(PixelRectToDipRect(rect, m_frameDpi), m_brush.Get());
  }

  void FillGradientRectPx(const RECT& rect, COLORREF topColor, COLORREF bottomColor,
                          float alpha = 1.0f) {
    if (!IsFrameActive() || rect.right <= rect.left || rect.bottom <= rect.top || alpha <= 0.001f)
      return;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    Microsoft::WRL::ComPtr<ID2D1LinearGradientBrush> brush;
    if (!CreateVerticalGradientBrush(dipRect, topColor, bottomColor, alpha, &brush)) {
      FillRectPx(rect, topColor, alpha);
      return;
    }
    m_renderTarget->FillRectangle(dipRect, brush.Get());
  }

  void FillRoundedRectPx(const RECT& rect, float radiusPx, COLORREF fill, float alpha = 1.0f) {
    if (!IsFrameActive() || rect.right <= rect.left || rect.bottom <= rect.top || alpha <= 0.001f)
      return;
    if (!EnsureBrush(fill, alpha)) return;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    const float maxR = std::min((dipRect.right - dipRect.left) * 0.5f,
                                (dipRect.bottom - dipRect.top) * 0.5f);
    const float r = std::clamp(PixelsToDips(std::max(0.0f, radiusPx), m_frameDpi), 0.0f, maxR);
    m_renderTarget->FillRoundedRectangle(D2D1::RoundedRect(dipRect, r, r), m_brush.Get());
  }

  void FillGradientRoundedRectPx(const RECT& rect, float radiusPx, COLORREF topColor,
                                 COLORREF bottomColor, float alpha = 1.0f) {
    if (!IsFrameActive() || rect.right <= rect.left || rect.bottom <= rect.top || alpha <= 0.001f)
      return;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    Microsoft::WRL::ComPtr<ID2D1LinearGradientBrush> brush;
    if (!CreateVerticalGradientBrush(dipRect, topColor, bottomColor, alpha, &brush)) {
      FillRoundedRectPx(rect, radiusPx, topColor, alpha);
      return;
    }
    const float maxR = std::min((dipRect.right - dipRect.left) * 0.5f,
                                (dipRect.bottom - dipRect.top) * 0.5f);
    const float r = std::clamp(PixelsToDips(std::max(0.0f, radiusPx), m_frameDpi), 0.0f, maxR);
    m_renderTarget->FillRoundedRectangle(D2D1::RoundedRect(dipRect, r, r), brush.Get());
  }

  void DrawRoundedRectPx(const RECT& rect, float radiusPx, COLORREF border, float strokeWidthPx,
                         float alpha = 1.0f) {
    if (!IsFrameActive() || rect.right <= rect.left || rect.bottom <= rect.top ||
        strokeWidthPx <= 0.0f || alpha <= 0.001f) {
      return;
    }
    if (!EnsureBrush(border, alpha)) return;
    const float snappedStrokePx = std::max(1.0f, std::round(strokeWidthPx));
    const float strokeDip = PixelsToDips(snappedStrokePx, m_frameDpi);
    const float halfStroke = strokeDip * 0.5f;
    D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    dipRect.left += halfStroke;
    dipRect.top += halfStroke;
    dipRect.right -= halfStroke;
    dipRect.bottom -= halfStroke;
    if (dipRect.right <= dipRect.left || dipRect.bottom <= dipRect.top) return;
    const float maxR = std::min((dipRect.right - dipRect.left) * 0.5f,
                                (dipRect.bottom - dipRect.top) * 0.5f);
    const float snappedRadiusPx = std::round(std::max(0.0f, radiusPx));
    const float r =
        std::clamp(PixelsToDips(snappedRadiusPx, m_frameDpi) - halfStroke, 0.0f, maxR);
    m_renderTarget->DrawRoundedRectangle(D2D1::RoundedRect(dipRect, r, r), m_brush.Get(),
                                         strokeDip);
  }

  bool PushRoundedRectClipPx(const RECT& rect, float radiusPx) {
    if (!IsFrameActive() || !m_d2dFactory || rect.right <= rect.left || rect.bottom <= rect.top) {
      return false;
    }
    if (!m_clipLayer && FAILED(m_renderTarget->CreateLayer(nullptr, &m_clipLayer))) {
      return false;
    }
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    const float maxR = std::min((dipRect.right - dipRect.left) * 0.5f,
                                (dipRect.bottom - dipRect.top) * 0.5f);
    const float r = std::clamp(PixelsToDips(std::max(0.0f, radiusPx), m_frameDpi), 0.0f, maxR);
    Microsoft::WRL::ComPtr<ID2D1RoundedRectangleGeometry> geometry;
    if (FAILED(m_d2dFactory->CreateRoundedRectangleGeometry(D2D1::RoundedRect(dipRect, r, r),
                                                            &geometry)) ||
        !geometry) {
      return false;
    }
    m_renderTarget->PushLayer(
        D2D1::LayerParameters(dipRect, geometry.Get(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE),
        m_clipLayer.Get());
    ++m_clipLayerDepth;
    return true;
  }

  void PopRoundedRectClip() {
    if (!IsFrameActive() || m_clipLayerDepth <= 0) return;
    m_renderTarget->PopLayer();
    --m_clipLayerDepth;
  }

  void DrawLinePx(float x1Px, float y1Px, float x2Px, float y2Px, COLORREF color,
                  float strokeWidthPx, float alpha = 1.0f) {
    if (!IsFrameActive() || strokeWidthPx <= 0.0f || alpha <= 0.001f) return;
    if (!EnsureBrush(color, alpha)) return;
    const float snappedStrokePx = std::max(1.0f, std::round(strokeWidthPx));
    const bool oddStroke = (static_cast<int>(snappedStrokePx) % 2) != 0;
    auto snapAxis = [oddStroke](float coordPx) -> float {
      return oddStroke ? (std::floor(coordPx) + 0.5f) : std::round(coordPx);
    };
    if (std::fabs(y1Px - y2Px) < 0.01f) {
      const float snappedY = snapAxis(y1Px);
      y1Px = snappedY;
      y2Px = snappedY;
    } else if (std::fabs(x1Px - x2Px) < 0.01f) {
      const float snappedX = snapAxis(x1Px);
      x1Px = snappedX;
      x2Px = snappedX;
    }
    const float strokeDip = PixelsToDips(snappedStrokePx, m_frameDpi);
    m_renderTarget->DrawLine(
        D2D1::Point2F(PixelsToDips(x1Px, m_frameDpi), PixelsToDips(y1Px, m_frameDpi)),
        D2D1::Point2F(PixelsToDips(x2Px, m_frameDpi), PixelsToDips(y2Px, m_frameDpi)),
        m_brush.Get(), strokeDip);
  }

  void FillEllipsePx(float cxPx, float cyPx, float rxPx, float ryPx, COLORREF color,
                     float alpha = 1.0f) {
    if (!IsFrameActive() || rxPx <= 0.0f || ryPx <= 0.0f || alpha <= 0.001f) return;
    if (!EnsureBrush(color, alpha)) return;
    m_renderTarget->FillEllipse(
        D2D1::Ellipse(D2D1::Point2F(PixelsToDips(cxPx, m_frameDpi), PixelsToDips(cyPx, m_frameDpi)),
                      PixelsToDips(rxPx, m_frameDpi), PixelsToDips(ryPx, m_frameDpi)),
        m_brush.Get());
  }

  void DrawChevronIconPx(const RECT& rect, bool right, COLORREF color, float strokeWidthPx,
                         float alpha = 1.0f) {
    if (!IsFrameActive() || !m_d2dFactory || rect.right <= rect.left || rect.bottom <= rect.top ||
        alpha <= 0.001f) {
      return;
    }
    if (!EnsureBrush(color, alpha) || !EnsureRoundStrokeStyle()) return;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    const float cx = (dipRect.left + dipRect.right) * 0.5f;
    const float cy = (dipRect.top + dipRect.bottom) * 0.5f;
    const float h = std::min(dipRect.right - dipRect.left, dipRect.bottom - dipRect.top) * 0.24f;
    const float w = h * 0.65f;
    Microsoft::WRL::ComPtr<ID2D1PathGeometry> path;
    Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(m_d2dFactory->CreatePathGeometry(&path)) || FAILED(path->Open(&sink))) return;
    if (right) {
      sink->BeginFigure(D2D1::Point2F(cx - w * 0.45f, cy - h), D2D1_FIGURE_BEGIN_HOLLOW);
      sink->AddLine(D2D1::Point2F(cx + w * 0.55f, cy));
      sink->AddLine(D2D1::Point2F(cx - w * 0.45f, cy + h));
    } else {
      sink->BeginFigure(D2D1::Point2F(cx + w * 0.45f, cy - h), D2D1_FIGURE_BEGIN_HOLLOW);
      sink->AddLine(D2D1::Point2F(cx - w * 0.55f, cy));
      sink->AddLine(D2D1::Point2F(cx + w * 0.45f, cy + h));
    }
    sink->EndFigure(D2D1_FIGURE_END_OPEN);
    if (FAILED(sink->Close())) return;
    m_renderTarget->DrawGeometry(path.Get(), m_brush.Get(), PixelsToDips(strokeWidthPx, m_frameDpi),
                                 m_roundStrokeStyle.Get());
  }

  void DrawPinIconPx(const RECT& rect, COLORREF color, float strokeWidthPx, float alpha = 1.0f) {
    if (!IsFrameActive() || !m_d2dFactory || rect.right <= rect.left || rect.bottom <= rect.top ||
        alpha <= 0.001f) {
      return;
    }
    if (!EnsureBrush(color, alpha) || !EnsureRoundStrokeStyle()) return;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, m_frameDpi);
    const float size = std::min(dipRect.right - dipRect.left, dipRect.bottom - dipRect.top);
    const float cx = (dipRect.left + dipRect.right) * 0.5f;
    const float cy = (dipRect.top + dipRect.bottom) * 0.5f;
    const float s = size * 0.42f;
    // Angled modern pushpin: filled tilted head + flared shoulder + crisp needle tip.
    auto pt = [cx, cy, s](float nx, float ny) -> D2D1_POINT_2F {
      return D2D1::Point2F(cx + nx * s, cy + ny * s);
    };
    Microsoft::WRL::ComPtr<ID2D1PathGeometry> headPath;
    Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
    if (SUCCEEDED(m_d2dFactory->CreatePathGeometry(&headPath)) &&
        SUCCEEDED(headPath->Open(&sink))) {
      sink->BeginFigure(pt(0.18f, -0.88f), D2D1_FIGURE_BEGIN_FILLED);
      sink->AddLine(pt(0.88f, -0.18f));
      sink->AddLine(pt(0.68f, 0.02f));
      sink->AddLine(pt(0.32f, -0.10f));
      sink->AddLine(pt(0.02f, 0.24f));
      sink->AddLine(pt(0.22f, 0.46f));
      sink->AddLine(pt(0.06f, 0.62f));
      sink->AddLine(pt(-0.62f, -0.06f));
      sink->AddLine(pt(-0.46f, -0.22f));
      sink->AddLine(pt(-0.24f, -0.02f));
      sink->AddLine(pt(0.10f, -0.32f));
      sink->AddLine(pt(-0.02f, -0.68f));
      sink->EndFigure(D2D1_FIGURE_END_CLOSED);
      if (SUCCEEDED(sink->Close())) {
        m_renderTarget->FillGeometry(headPath.Get(), m_brush.Get());
      }
    }
    // Crisp needle pointing bottom-left
    m_renderTarget->DrawLine(pt(-0.28f, 0.28f), pt(-0.82f, 0.82f), m_brush.Get(),
                             PixelsToDips(std::max(1.1f, strokeWidthPx), m_frameDpi),
                             m_roundStrokeStyle.Get());
  }

  bool GetFontBaselineMetrics(HDC hdc, HFONT font, UINT dpiOverride, float* outAscentPx,
                              float* outLineHeightPx) {
    if (!hdc || !font) return false;
    const UINT dpi = ResolveTextRenderDpi(hdc, dpiOverride);
    const DirectWriteFontSpec spec = DirectWriteFontSpecFromHfont(font, dpi);
    Microsoft::WRL::ComPtr<IDWriteFontCollection> collection;
    bool customCollection = false;
    if (!ResolveFontCollection(spec.family, &collection, &customCollection)) return false;
    DWRITE_FONT_METRICS metrics = {};
    if (!GetFontMetrics(spec, collection.Get(), &metrics) || metrics.designUnitsPerEm == 0) {
      return false;
    }
    const float em = static_cast<float>(metrics.designUnitsPerEm);
    const float ascentDip = spec.sizeDip * static_cast<float>(metrics.ascent) / em;
    const float lineDip =
        spec.sizeDip * static_cast<float>(metrics.ascent + metrics.descent + metrics.lineGap) / em;
    if (outAscentPx) *outAscentPx = DipsToPixels(ascentDip, dpi);
    if (outLineHeightPx) *outLineHeightPx = DipsToPixels(lineDip, dpi);
    return true;
  }

  bool MeasureSingleLine(HDC hdc, HFONT font, const std::wstring& text, SIZE* out,
                         UINT dpiOverride = 0, bool tabularNums = false) {
    if (!out || !hdc || !font || text.empty()) return false;
    const UINT dpi = ResolveTextRenderDpi(hdc, dpiOverride);
    Microsoft::WRL::ComPtr<IDWriteTextFormat> format;
    std::wstring formatKey;
    if (!CreateFormat(font, DT_LEFT | DT_SINGLELINE, dpi, &format, &formatKey)) return false;

    Microsoft::WRL::ComPtr<IDWriteTextLayout> layout;
    constexpr float kMeasureMaxPx = 65535.0f;
    const float maxDip = PixelsToDips(kMeasureMaxPx, dpi);
    if (!CreateTextLayout(text, format.Get(), formatKey, maxDip, maxDip, DT_LEFT | DT_SINGLELINE,
                          tabularNums, &layout)) {
      return false;
    }

    DWRITE_TEXT_METRICS metrics = {};
    HRESULT hr = layout->GetMetrics(&metrics);
    if (FAILED(hr)) return false;
    out->cx = std::max(
        0,
        static_cast<int>(std::ceil(DipsToPixels(metrics.widthIncludingTrailingWhitespace, dpi))));
    out->cy = std::max(0, static_cast<int>(std::ceil(DipsToPixels(metrics.height, dpi))));
    return true;
  }

  bool MeasureWrappedHeight(HDC hdc, HFONT font, const std::wstring& text, int width,
                            int* outHeight, UINT dpiOverride = 0) {
    if (!outHeight || !hdc || !font || text.empty()) return false;
    const UINT dpi = ResolveTextRenderDpi(hdc, dpiOverride);
    Microsoft::WRL::ComPtr<IDWriteTextFormat> format;
    std::wstring formatKey;
    if (!CreateFormat(font, DT_LEFT | DT_WORDBREAK, dpi, &format, &formatKey)) return false;

    Microsoft::WRL::ComPtr<IDWriteTextLayout> layout;
    constexpr float kMeasureMaxPx = 65535.0f;
    const float layoutWidth = PixelsToDips(static_cast<float>(std::max(1, width)), dpi);
    const float maxDip = PixelsToDips(kMeasureMaxPx, dpi);
    if (!CreateTextLayout(text, format.Get(), formatKey, layoutWidth, maxDip,
                          DT_LEFT | DT_WORDBREAK, false, &layout)) {
      return false;
    }

    DWRITE_TEXT_METRICS metrics = {};
    HRESULT hr = layout->GetMetrics(&metrics);
    if (FAILED(hr)) return false;
    *outHeight = std::max(0, static_cast<int>(std::ceil(DipsToPixels(metrics.height, dpi))));
    return true;
  }

  bool DrawTextBlock(HDC hdc, HFONT font, COLORREF color, const std::wstring& text, RECT rect,
                     UINT formatFlags, UINT dpiOverride = 0, float alpha = 1.0f,
                     bool tabularNums = false) {
    if (!font || text.empty() || alpha <= 0.001f) return true;
    const int width = rect.right - rect.left;
    const int height = rect.bottom - rect.top;
    if (width <= 0 || height <= 0) return true;

    const bool insideFrame = IsFrameActive();
    if (!insideFrame && !hdc) return false;
    const UINT dpi = insideFrame ? m_frameDpi : ResolveTextRenderDpi(hdc, dpiOverride);
    if (!insideFrame && !EnsureRenderTarget(hdc, rect, dpi)) return false;

    Microsoft::WRL::ComPtr<IDWriteTextFormat> format;
    std::wstring formatKey;
    if (!CreateFormat(font, formatFlags, dpi, &format, &formatKey)) return false;

    Microsoft::WRL::ComPtr<IDWriteTextLayout> layout;
    const D2D1_RECT_F dipRect = PixelRectToDipRect(rect, dpi);
    const float layoutWidth = std::max(1.0f, dipRect.right - dipRect.left);
    const float layoutHeight = std::max(1.0f, dipRect.bottom - dipRect.top);
    if (!CreateTextLayout(text, format.Get(), formatKey, layoutWidth, layoutHeight, formatFlags,
                          tabularNums, &layout)) {
      return false;
    }

    if (!EnsureBrush(color, alpha)) return false;
    const D2D1_POINT_2F origin = {dipRect.left, dipRect.top};
    if (insideFrame) {
      m_renderTarget->DrawTextLayout(origin, layout.Get(), m_brush.Get(), DirectWriteDrawOptions());
      return true;
    }
    m_renderTarget->BeginDraw();
    m_renderTarget->DrawTextLayout(origin, layout.Get(), m_brush.Get(), DirectWriteDrawOptions());
    const HRESULT hr = m_renderTarget->EndDraw();
    if (hr == D2DERR_RECREATE_TARGET) {
      ResetRenderTarget();
      return false;
    }
    return SUCCEEDED(hr);
  }

 private:
  bool EnsureDWriteFactory() {
    return m_dwriteFactory || SUCCEEDED(DWriteCreateFactory(
                                  DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(m_dwriteFactory.GetAddressOf())));
  }

  bool EnsureFactories() {
    if (!EnsureDWriteFactory()) return false;
    if (!m_d2dFactory) {
      D2D1_FACTORY_OPTIONS options = {};
      HRESULT hr =
          D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, __uuidof(ID2D1Factory), &options,
                            reinterpret_cast<void**>(m_d2dFactory.GetAddressOf()));
      if (FAILED(hr)) return false;
    }
    return true;
  }

  bool EnsureRoundStrokeStyle() {
    if (m_roundStrokeStyle) return true;
    if (!EnsureFactories()) return false;
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND,
                                    D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
    return SUCCEEDED(m_d2dFactory->CreateStrokeStyle(props, nullptr, 0, &m_roundStrokeStyle)) &&
           m_roundStrokeStyle != nullptr;
  }

  bool EnsureTabularTypography() {
    if (m_tabularTypography) return true;
    if (!EnsureDWriteFactory()) return false;
    if (FAILED(m_dwriteFactory->CreateTypography(&m_tabularTypography)) || !m_tabularTypography) {
      return false;
    }
    const DWRITE_FONT_FEATURE feature = {DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, 1};
    return SUCCEEDED(m_tabularTypography->AddFontFeature(feature));
  }

  bool EnsureShadowBitmap(const DirectShadowParams& params) {
    if (!m_renderTarget) return false;
    if (m_shadowBitmap && m_shadowParams.Matches(params)) return true;
    m_shadowBitmap.Reset();

    const int w = params.windowW;
    const int h = params.windowH;
    std::vector<std::uint32_t> pixels(static_cast<size_t>(w) * static_cast<size_t>(h), 0);

    const double cardL = static_cast<double>(params.cardRect.left);
    const double cardT = static_cast<double>(params.cardRect.top);
    const double cardR = static_cast<double>(params.cardRect.right);
    const double cardB = static_cast<double>(params.cardRect.bottom);
    const double radiusD = static_cast<double>(std::max(0.0f, params.radiusPx));

    // Layer 1: tight ambient contact halo centered around the card.
    const double rAmb = std::max(2.5, static_cast<double>(params.spreadPx) * 0.45);
    // Layer 2: softer key shadow shifted downward to convey overhead desktop light.
    const double keyL = cardL + 0.5;
    const double keyR = std::max(keyL + 1.0, cardR - 0.5);
    const double keyT = cardT + static_cast<double>(params.offsetYPx);
    const double keyB = cardB + static_cast<double>(params.offsetYPx);
    const double rKey = std::max(4.0, static_cast<double>(params.spreadPx) + 2.0);

    const double baseAlpha =
        std::clamp(static_cast<double>(params.shadowOpacity) * (params.darkTheme ? 2.5 : 2.0), 0.05,
                   0.46);
    const double maxAmb = baseAlpha * 0.44;
    const double maxKey = baseAlpha * 0.88;

    auto smoothFalloff = [](double dist, double maxDist) -> double {
      if (dist >= maxDist) return 0.0;
      const double u = std::clamp(dist / maxDist, 0.0, 1.0);
      const double gaussian = std::exp(-3.4 * u * u);
      const double taper = (1.0 - u) * (1.0 - u) * (1.0 + 2.0 * u);
      return gaussian * taper;
    };

    for (int y = 0; y < h; ++y) {
      const double py = static_cast<double>(y) + 0.5;
      for (int x = 0; x < w; ++x) {
        const double px = static_cast<double>(x) + 0.5;
        const double dAmb =
            SignedDistanceToRoundedRectD2D(px, py, cardL, cardT, cardR, cardB, radiusD);
        const double dKey =
            SignedDistanceToRoundedRectD2D(px, py, keyL, keyT, keyR, keyB, radiusD);
        if (dAmb >= rAmb && dKey >= rKey) continue;
        // Keeping shadow continuous across the card boundary prevents subpixel seams
        // beneath anti-aliased rounded corners; the opaque card body covers the interior.
        const double aAmb = maxAmb * smoothFalloff(std::max(0.0, dAmb), rAmb);
        const double aKey = maxKey * smoothFalloff(std::max(0.0, dKey), rKey);
        const double combined = 1.0 - (1.0 - aAmb) * (1.0 - aKey);
        const int alpha = std::clamp(static_cast<int>(std::lround(combined * 255.0)), 0, 148);
        pixels[static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)] =
            static_cast<std::uint32_t>(alpha) << 24;
      }
    }

    const float bitmapDpi = static_cast<float>(m_frameDpi == 0 ? 96u : m_frameDpi);
    const D2D1_BITMAP_PROPERTIES props =
        D2D1::BitmapProperties(D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM,
                                                 D2D1_ALPHA_MODE_PREMULTIPLIED),
                               bitmapDpi, bitmapDpi);
    const HRESULT hr = m_renderTarget->CreateBitmap(
        D2D1::SizeU(static_cast<UINT32>(w), static_cast<UINT32>(h)), pixels.data(),
        static_cast<UINT32>(w * 4), props, &m_shadowBitmap);
    if (FAILED(hr) || !m_shadowBitmap) return false;
    m_shadowParams = params;
    return true;
  }

  bool CreateVerticalGradientBrush(const D2D1_RECT_F& dipRect, COLORREF topColor,
                                   COLORREF bottomColor, float alpha,
                                   Microsoft::WRL::ComPtr<ID2D1LinearGradientBrush>* out) {
    if (!m_renderTarget || !out) return false;
    const D2D1_GRADIENT_STOP stops[2] = {
        D2D1::GradientStop(0.0f, ToD2DColor(topColor, alpha)),
        D2D1::GradientStop(1.0f, ToD2DColor(bottomColor, alpha)),
    };
    Microsoft::WRL::ComPtr<ID2D1GradientStopCollection> collection;
    if (FAILED(m_renderTarget->CreateGradientStopCollection(stops, 2, &collection)) ||
        !collection) {
      return false;
    }
    const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props = D2D1::LinearGradientBrushProperties(
        D2D1::Point2F(dipRect.left, dipRect.top), D2D1::Point2F(dipRect.left, dipRect.bottom));
    return SUCCEEDED(m_renderTarget->CreateLinearGradientBrush(props, collection.Get(),
                                                               out->ReleaseAndGetAddressOf())) &&
           *out != nullptr;
  }

  bool CreateFormat(HFONT font, UINT formatFlags, UINT dpi,
                    Microsoft::WRL::ComPtr<IDWriteTextFormat>* out, std::wstring* outKey) {
    if (!out || !EnsureFactories()) return false;
    const DirectWriteFontSpec spec = DirectWriteFontSpecFromHfont(font, dpi);
    Microsoft::WRL::ComPtr<IDWriteFontCollection> collection;
    bool customCollection = false;
    if (!ResolveFontCollection(spec.family, &collection, &customCollection)) return false;

    const std::wstring key = MakeFormatKey(spec, formatFlags, customCollection);
    if (m_formatCache.Get(key, out)) {
      if (outKey) *outKey = key;
      return true;
    }

    HRESULT hr = m_dwriteFactory->CreateTextFormat(spec.family.c_str(), collection.Get(),
                                                   spec.weight, spec.style, spec.stretch,
                                                   spec.sizeDip, L"zh-CN", out->GetAddressOf());
    if (FAILED(hr) || !*out) return false;
    (*out)->SetTextAlignment(ResolveDirectWriteTextAlignment(formatFlags));
    (*out)->SetParagraphAlignment(ResolveDirectWriteParagraphAlignment(formatFlags));
    (*out)->SetWordWrapping(ResolveDirectWriteWrapping(formatFlags));
    ApplyLineSpacing(out->Get(), spec, collection.Get());

    m_formatCache.Put(key, *out);
    if (outKey) *outKey = key;
    return true;
  }

  bool ResolveFontCollection(const std::wstring& family,
                             Microsoft::WRL::ComPtr<IDWriteFontCollection>* out, bool* outCustom) {
    if (!out || !outCustom || family.empty()) return false;
    out->Reset();
    *outCustom = false;

    if (m_customCollection && m_customFamilyAvailable &&
        EqualInsensitive(family, m_customFontFamily)) {
      *out = m_customCollection;
      *outCustom = true;
      return true;
    }

    return IsSystemFamilyAvailable(family);
  }

  bool IsSystemFamilyAvailable(const std::wstring& family) {
    if (family.empty()) return false;
    auto it = m_systemFamilyAvailability.find(family);
    if (it != m_systemFamilyAvailability.end()) return it->second;

    Microsoft::WRL::ComPtr<IDWriteFontCollection> collection;
    HRESULT hr = m_dwriteFactory->GetSystemFontCollection(&collection, FALSE);
    if (FAILED(hr) || !collection) {
      return false;
    }

    const bool available = IsFamilyAvailableInCollection(collection.Get(), family, true);
    m_systemFamilyAvailability[family] = available;
    return available;
  }

  bool IsFamilyAvailableInCollection(IDWriteFontCollection* collection, const std::wstring& family,
                                     bool assumeAvailableOnFailure = false) const {
    if (!collection || family.empty()) return false;
    UINT32 index = 0;
    BOOL exists = FALSE;
    const HRESULT hr = collection->FindFamilyName(family.c_str(), &index, &exists);
    if (FAILED(hr)) return assumeAvailableOnFailure;
    return exists != FALSE;
  }

  void ApplyLineSpacing(IDWriteTextFormat* format, const DirectWriteFontSpec& spec,
                        IDWriteFontCollection* collection) {
    if (!format) return;
    DWRITE_FONT_METRICS metrics = {};
    if (!GetFontMetrics(spec, collection, &metrics) || metrics.designUnitsPerEm == 0) return;

    const float em = static_cast<float>(metrics.designUnitsPerEm);
    const float lineHeight =
        spec.sizeDip * static_cast<float>(metrics.ascent + metrics.descent + metrics.lineGap) / em;
    const float baseline = spec.sizeDip * static_cast<float>(metrics.ascent) / em;
    if (lineHeight > 0.0f && baseline > 0.0f) {
      format->SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lineHeight, baseline);
    }
  }

  bool GetFontMetrics(const DirectWriteFontSpec& spec, IDWriteFontCollection* collection,
                      DWRITE_FONT_METRICS* metrics) {
    if (!metrics || !EnsureFactories()) return false;
    Microsoft::WRL::ComPtr<IDWriteFontCollection> systemCollection;
    IDWriteFontCollection* resolvedCollection = collection;
    if (!resolvedCollection) {
      if (FAILED(m_dwriteFactory->GetSystemFontCollection(&systemCollection, FALSE)) ||
          !systemCollection) {
        return false;
      }
      resolvedCollection = systemCollection.Get();
    }

    UINT32 familyIndex = 0;
    BOOL exists = FALSE;
    HRESULT hr = resolvedCollection->FindFamilyName(spec.family.c_str(), &familyIndex, &exists);
    if (FAILED(hr) || !exists) return false;

    Microsoft::WRL::ComPtr<IDWriteFontFamily> family;
    hr = resolvedCollection->GetFontFamily(familyIndex, &family);
    if (FAILED(hr) || !family) return false;

    Microsoft::WRL::ComPtr<IDWriteFont> font;
    hr = family->GetFirstMatchingFont(spec.weight, spec.stretch, spec.style, &font);
    if (FAILED(hr) || !font) return false;

    Microsoft::WRL::ComPtr<IDWriteFontFace> face;
    hr = font->CreateFontFace(&face);
    if (FAILED(hr) || !face) return false;

    face->GetMetrics(metrics);
    return true;
  }

  bool CreateTextLayout(const std::wstring& text, IDWriteTextFormat* format,
                        const std::wstring& formatKey, float widthDip, float heightDip,
                        UINT formatFlags, bool tabularNums,
                        Microsoft::WRL::ComPtr<IDWriteTextLayout>* out) {
    if (!out || !format || !m_dwriteFactory) return false;
    const std::wstring layoutKey =
        MakeLayoutKey(formatKey, text, widthDip, heightDip, formatFlags, tabularNums);
    if (m_layoutCache.Get(layoutKey, out)) return true;

    HRESULT hr =
        m_dwriteFactory->CreateTextLayout(text.c_str(), static_cast<UINT32>(text.size()), format,
                                          widthDip, heightDip, out->GetAddressOf());
    if (FAILED(hr) || !*out) return false;
    ApplyFontFallback(out->Get());
    ApplyTrimming(format, out->Get(), formatFlags);
    if (tabularNums && !text.empty() && EnsureTabularTypography()) {
      const DWRITE_TEXT_RANGE range = {0, static_cast<UINT32>(text.size())};
      (*out)->SetTypography(m_tabularTypography.Get(), range);
    }

    m_layoutCache.Put(layoutKey, *out);
    return true;
  }

  bool EnsureSystemFontFallback() {
    if (m_fontFallback) return true;
    if (!EnsureFactories()) return false;
    Microsoft::WRL::ComPtr<IDWriteFactory2> factory2;
    if (FAILED(m_dwriteFactory.As(&factory2)) || !factory2) return false;
    return SUCCEEDED(factory2->GetSystemFontFallback(&m_fontFallback)) && m_fontFallback;
  }

  void ApplyFontFallback(IDWriteTextLayout* layout) {
    if (!layout || !EnsureSystemFontFallback()) return;
    Microsoft::WRL::ComPtr<IDWriteTextLayout2> layout2;
    if (SUCCEEDED(layout->QueryInterface(IID_PPV_ARGS(&layout2))) && layout2) {
      layout2->SetFontFallback(m_fontFallback.Get());
    }
  }

  void ApplyTrimming(IDWriteTextFormat* format, IDWriteTextLayout* layout, UINT formatFlags) {
    if (!format || !layout || !(formatFlags & DT_END_ELLIPSIS) || !m_dwriteFactory) return;
    DWRITE_TRIMMING trimming = {};
    trimming.granularity = DWRITE_TRIMMING_GRANULARITY_CHARACTER;
    Microsoft::WRL::ComPtr<IDWriteInlineObject> sign;
    if (SUCCEEDED(m_dwriteFactory->CreateEllipsisTrimmingSign(format, &sign)) && sign) {
      layout->SetTrimming(&trimming, sign.Get());
    }
  }

  bool EnsureRenderTarget(HDC hdc, const RECT& preferredRect, UINT dpi) {
    return EnsureRenderTargetWithDepth(hdc, preferredRect, dpi, 0);
  }

  bool EnsureRenderTargetWithDepth(HDC hdc, const RECT& preferredRect, UINT dpi,
                                   int recreateDepth) {
    if (!EnsureFactories()) return false;
    const UINT resolvedDpi = dpi == 0 ? 96u : dpi;
    if (!m_renderTarget) {
      D2D1_RENDER_TARGET_PROPERTIES props = {};
      props.type = D2D1_RENDER_TARGET_TYPE_DEFAULT;
      props.pixelFormat.format = DXGI_FORMAT_B8G8R8A8_UNORM;
      props.pixelFormat.alphaMode = D2D1_ALPHA_MODE_PREMULTIPLIED;
      props.dpiX = static_cast<float>(resolvedDpi);
      props.dpiY = static_cast<float>(resolvedDpi);
      props.usage = D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE;
      props.minLevel = D2D1_FEATURE_LEVEL_DEFAULT;
      HRESULT hr = m_d2dFactory->CreateDCRenderTarget(&props, &m_renderTarget);
      if (FAILED(hr)) return false;
      m_renderTarget->SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      m_renderTarget->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
      m_renderDpi = resolvedDpi;
    } else if (m_renderDpi != resolvedDpi) {
      m_renderDpi = resolvedDpi;
      m_renderTarget->SetDpi(static_cast<float>(m_renderDpi), static_cast<float>(m_renderDpi));
      m_shadowBitmap.Reset();
    }
    const RECT bounds = ResolveDCRenderBounds(hdc, preferredRect);
    HRESULT hr = m_renderTarget->BindDC(hdc, &bounds);
    if (hr == D2DERR_RECREATE_TARGET) {
      if (recreateDepth >= 2) return false;
      ResetRenderTarget();
      return EnsureRenderTargetWithDepth(hdc, preferredRect, dpi, recreateDepth + 1);
    }
    return SUCCEEDED(hr);
  }

  bool EnsureBrush(COLORREF color, float alpha = 1.0f) {
    if (!m_renderTarget) return false;
    const D2D1_COLOR_F d2dColor = ToD2DColor(color, alpha);
    if (m_brush) {
      m_brush->SetColor(d2dColor);
      return true;
    }
    HRESULT hr = m_renderTarget->CreateSolidColorBrush(d2dColor, &m_brush);
    return SUCCEEDED(hr);
  }

  RECT ResolveDCRenderBounds(HDC hdc, const RECT& fallback) const {
    HGDIOBJ bitmap = GetCurrentObject(hdc, OBJ_BITMAP);
    BITMAP bm = {};
    if (bitmap && GetObjectType(bitmap) == OBJ_BITMAP && GetObjectW(bitmap, sizeof(bm), &bm) &&
        bm.bmWidth > 1 && bm.bmHeight > 1 && bm.bmWidth >= fallback.right &&
        bm.bmHeight >= fallback.bottom) {
      return {0, 0, bm.bmWidth, bm.bmHeight};
    }

    RECT clip = {};
    const int clipType = GetClipBox(hdc, &clip);
    if (clipType != ERROR && clipType != NULLREGION && clip.right > clip.left &&
        clip.bottom > clip.top) {
      return clip;
    }

    return {std::min(0L, fallback.left), std::min(0L, fallback.top), std::max(1L, fallback.right),
            std::max(1L, fallback.bottom)};
  }

  void ResetRenderTarget() {
    m_shadowBitmap.Reset();
    m_clipLayer.Reset();
    m_brush.Reset();
    m_renderTarget.Reset();
    m_renderDpi = 0;
    m_frameActive = false;
    m_clipLayerDepth = 0;
  }

  void ClearTextCaches() {
    m_formatCache.Clear();
    m_layoutCache.Clear();
  }

  static int QuantizeDip(float value) { return static_cast<int>(std::lround(value * 64.0f)); }

  std::wstring MakeFormatKey(const DirectWriteFontSpec& spec, UINT formatFlags,
                             bool customCollection) const {
    std::wstring key = spec.family;
    std::transform(key.begin(), key.end(), key.begin(),
                   [](wchar_t ch) { return static_cast<wchar_t>(towlower(ch)); });
    key += L"|w=" + std::to_wstring(static_cast<int>(spec.weight));
    key += L"|s=" + std::to_wstring(static_cast<int>(spec.style));
    key += L"|t=" + std::to_wstring(static_cast<int>(spec.stretch));
    key += L"|z=" + std::to_wstring(QuantizeDip(spec.sizeDip));
    key += L"|a=" + std::to_wstring(static_cast<int>(ResolveDirectWriteTextAlignment(formatFlags)));
    key += L"|p=" +
           std::to_wstring(static_cast<int>(ResolveDirectWriteParagraphAlignment(formatFlags)));
    key += L"|r=" + std::to_wstring(static_cast<int>(ResolveDirectWriteWrapping(formatFlags)));
    key += customCollection ? L"|c=1" : L"|c=0";
    key += L"|g=" + std::to_wstring(m_customGeneration);
    return key;
  }

  std::wstring MakeLayoutKey(const std::wstring& formatKey, const std::wstring& text,
                             float widthDip, float heightDip, UINT formatFlags,
                             bool tabularNums) const {
    std::wstring key = formatKey;
    key += L"|lw=" + std::to_wstring(QuantizeDip(widthDip));
    key += L"|lh=" + std::to_wstring(QuantizeDip(heightDip));
    key += (formatFlags & DT_END_ELLIPSIS) ? L"|e=1" : L"|e=0";
    key += tabularNums ? L"|tn=1|" : L"|tn=0|";
    key += text;
    return key;
  }

  Microsoft::WRL::ComPtr<IDWriteFactory> m_dwriteFactory;
  Microsoft::WRL::ComPtr<ID2D1Factory> m_d2dFactory;
  Microsoft::WRL::ComPtr<ID2D1DCRenderTarget> m_renderTarget;
  Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> m_brush;
  Microsoft::WRL::ComPtr<ID2D1Layer> m_clipLayer;
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> m_roundStrokeStyle;
  Microsoft::WRL::ComPtr<ID2D1Bitmap> m_shadowBitmap;
  DirectShadowParams m_shadowParams = {};
  Microsoft::WRL::ComPtr<IDWriteTypography> m_tabularTypography;
  Microsoft::WRL::ComPtr<IDWriteFontFallback> m_fontFallback;
  Microsoft::WRL::ComPtr<IDWriteFontCollection1> m_customCollection;
  std::filesystem::path m_customFontPath;
  std::wstring m_customFontFamily;
  bool m_customFamilyAvailable = false;
  bool m_frameActive = false;
  int m_clipLayerDepth = 0;
  UINT m_frameDpi = 96;
  UINT m_renderDpi = 0;
  UINT m_customGeneration = 0;
  std::unordered_map<std::wstring, bool> m_systemFamilyAvailability;
  DirectWriteLru<IDWriteTextFormat, 32> m_formatCache;
  DirectWriteLru<IDWriteTextLayout, 256> m_layoutCache;
};

DirectTextRenderer*& DirectTextRendererStorage() {
  thread_local DirectTextRenderer* renderer = nullptr;
  return renderer;
}

DirectTextRenderer& GetDirectTextRenderer() {
  DirectTextRenderer*& renderer = DirectTextRendererStorage();
  if (!renderer) renderer = new DirectTextRenderer();
  return *renderer;
}

void ShutdownDirectTextRenderer() {
  DirectTextRenderer*& renderer = DirectTextRendererStorage();
  delete renderer;
  renderer = nullptr;
}
