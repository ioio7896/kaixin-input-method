#include "srf_tip_detail.h"
#include "game_field_registry.h"

using namespace srf_tip_detail;

namespace {

class CEditSessionCompatibilityAsciiCleanup final : public ITfEditSession {
  LONG m_cRef = 1;
  CSrfTip* m_tip = nullptr;
  SrfFocusSnapshot m_focus = {};

 public:
  explicit CEditSessionCompatibilityAsciiCleanup(CSrfTip* tip) : m_tip(tip) {
    if (m_tip) {
      m_tip->AddRef();
      m_focus = m_tip->CaptureFocusSnapshot(nullptr);
    }
  }

  ~CEditSessionCompatibilityAsciiCleanup() {
    if (m_tip) m_tip->Release();
  }

  STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (riid == IID_IUnknown || riid == IID_ITfEditSession) {
      *ppv = static_cast<ITfEditSession*>(this);
      AddRef();
      return S_OK;
    }
    return E_NOINTERFACE;
  }

  STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_cRef); }

  STDMETHODIMP_(ULONG) Release() override {
    const ULONG count = InterlockedDecrement(&m_cRef);
    if (count == 0) delete this;
    return count;
  }

  STDMETHODIMP DoEditSession(TfEditCookie ec) override {
    if (!m_tip) return E_FAIL;
    if (!m_tip->FocusSnapshotMatches(m_focus)) return S_OK;
    m_tip->HandleCompatibilityAsciiCleanupEditSession(ec);
    return S_OK;
  }
};

class CEditSessionCommitCandidate final : public ITfEditSession {
  LONG m_cRef = 1;
  CSrfTip* m_tip = nullptr;
  SrfFocusSnapshot m_focus = {};
  ITfContext* m_context = nullptr;
  size_t m_index = 0;
  std::wstring m_reading;
  std::wstring m_committed;
  CandidateMetaParts m_meta;
  std::vector<std::wstring> m_skippedCandidates;
  bool m_explicitSelection = false;

 public:
  CEditSessionCommitCandidate(CSrfTip* tip, ITfContext* context, size_t index, std::wstring reading,
                              std::wstring committed, CandidateMetaParts meta,
                              std::vector<std::wstring> skippedCandidates, bool explicitSelection)
      : m_tip(tip),
        m_context(context),
        m_index(index),
        m_reading(std::move(reading)),
        m_committed(std::move(committed)),
        m_meta(std::move(meta)),
        m_skippedCandidates(std::move(skippedCandidates)),
        m_explicitSelection(explicitSelection) {
    if (m_tip) {
      m_tip->AddRef();
      m_focus = m_tip->CaptureFocusSnapshot(nullptr);
    }
    if (m_context) m_context->AddRef();
  }

  ~CEditSessionCommitCandidate() {
    if (m_context) m_context->Release();
    if (m_tip) m_tip->Release();
  }

  STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (riid == IID_IUnknown || riid == IID_ITfEditSession) {
      *ppv = static_cast<ITfEditSession*>(this);
      AddRef();
      return S_OK;
    }
    return E_NOINTERFACE;
  }

  STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_cRef); }

  STDMETHODIMP_(ULONG) Release() override {
    const ULONG count = InterlockedDecrement(&m_cRef);
    if (count == 0) delete this;
    return count;
  }

  STDMETHODIMP DoEditSession(TfEditCookie ec) override {
    if (!m_tip) return E_FAIL;
    if (!m_tip->FocusSnapshotMatches(m_focus) || !m_tip->EnsureEngineInputReady()) return S_OK;
    const HRESULT hr =
        m_tip->CommitCandidateSnapshot(ec, m_context, m_index, m_reading, m_committed, m_meta,
                                       m_skippedCandidates, m_explicitSelection);
    if (SUCCEEDED(hr)) m_tip->ResetRuntimeAsciiFallbackFailures();
    return hr;
  }
};

class CEditSessionCommitReadingText final : public ITfEditSession {
  LONG m_cRef = 1;
  CSrfTip* m_tip = nullptr;
  SrfFocusSnapshot m_focus = {};
  bool m_toggleImeAfterCommit = false;
  SrfEditSessionOnce m_execution;

 public:
  explicit CEditSessionCommitReadingText(CSrfTip* tip, bool toggleImeAfterCommit = false)
      : m_tip(tip), m_toggleImeAfterCommit(toggleImeAfterCommit) {
    if (m_tip) {
      m_tip->AddRef();
      m_focus = m_tip->CaptureFocusSnapshot(nullptr);
    }
  }

  ~CEditSessionCommitReadingText() {
    if (m_tip) m_tip->Release();
  }

  STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (riid == IID_IUnknown || riid == IID_ITfEditSession) {
      *ppv = static_cast<ITfEditSession*>(this);
      AddRef();
      return S_OK;
    }
    return E_NOINTERFACE;
  }

  STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_cRef); }

  STDMETHODIMP_(ULONG) Release() override {
    const ULONG count = InterlockedDecrement(&m_cRef);
    if (count == 0) delete this;
    return count;
  }

  bool Executed() const { return m_execution.Executed(); }

  STDMETHODIMP DoEditSession(TfEditCookie ec) override {
    if (!m_execution.Begin()) return S_OK;
    if (!m_tip) return E_FAIL;
    if (!m_tip->FocusSnapshotMatches(m_focus) || !m_tip->EnsureEngineInputReady()) return S_OK;
    return m_tip->CommitReadingTextAndToggle(ec, nullptr, m_toggleImeAfterCommit);
  }
};

}  // namespace

void CSrfTip::EnsureDisplayAttributeAtom() {
  if (m_displayAttrAtom != TF_INVALID_GUIDATOM) return;

  ITfCategoryMgr* categoryMgr = nullptr;
  HRESULT hr = CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                                IID_ITfCategoryMgr, reinterpret_cast<void**>(&categoryMgr));
  if (FAILED(hr) || !categoryMgr) return;

  (void)categoryMgr->RegisterGUID(GUID_DISPLAY_ATTRIBUTE_SRF_INPUT, &m_displayAttrAtom);
  categoryMgr->Release();
}

void CSrfTip::LoadCompartmentState() {
  const SrfInitialInputModeState initial =
      ResolveInitialInputModeState(m_config.input.defaultAscii, m_config.input.defaultFullShape);
  m_imeOpen = initial.imeOpen;
  m_fullShape = initial.fullShape;
  m_cnPunct = GetCompartmentDWORD(GUID_COMPARTMENT_SRF_PUNCT,
                                  m_config.input.defaultChinesePunct ? 1 : 0) != 0;
  m_fuzzyPinyin =
      GetCompartmentDWORD(GUID_COMPARTMENT_SRF_FUZZY,
                          m_config.input.defaultFuzzyPinyin ? 1 : (m_fuzzyPinyin ? 1 : 0)) != 0;
  m_doublePinyin =
      GetCompartmentDWORD(GUID_COMPARTMENT_SRF_DOUBLE,
                          m_config.input.defaultDoublePinyin ? 1 : (m_doublePinyin ? 1 : 0)) != 0;
  m_traditionalOutput = m_config.input.traditionalOutput;
  ApplyDefaultPunctuationForImeMode();
  ApplyRustModeFlags();
}

void CSrfTip::SyncCompartmentState() {
  SetCompartmentDWORD(GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, m_imeOpen ? 1 : 0);

  DWORD conversion = GetCompartmentDWORD(GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, 0);
  conversion = static_cast<DWORD>(
      ClearSystemFullShapeConversion(static_cast<std::uint32_t>(conversion),
                                     static_cast<std::uint32_t>(TF_CONVERSIONMODE_FULLSHAPE)));
  SetCompartmentDWORD(GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, conversion);

  SetCompartmentDWORD(GUID_COMPARTMENT_SRF_PUNCT, m_cnPunct ? 1 : 0);
  SetCompartmentDWORD(GUID_COMPARTMENT_SRF_FUZZY, m_fuzzyPinyin ? 1 : 0);
  SetCompartmentDWORD(GUID_COMPARTMENT_SRF_DOUBLE, m_doublePinyin ? 1 : 0);
  ApplyRustModeFlags();
}

void CSrfTip::ApplyRustModeFlags() {
  SrfTip_SetEngineModeFlags(RustModeFlags());
}

void CSrfTip::ApplyDefaultPunctuationForImeMode() {
  m_cnPunct = m_imeOpen && m_config.input.defaultChinesePunct;
}

DWORD CSrfTip::RustModeFlags() const {
  DWORD flags = 0;
  if (m_fuzzyPinyin) flags |= kRustModeFuzzy;
  if (m_doublePinyin) flags |= kRustModeDouble;
  if (m_config.engine.jianpin) flags |= kRustModeJianpin;
  if (m_config.engine.mixedPinyin) flags |= kRustModeMixedPinyin;
  if (m_config.engine.mixedPinyinAggressive) flags |= kRustModeMixedPinyinAggressive;
  if (m_config.engine.learningSensitivity == L"aggressive") {
    flags |= kRustModeLearningAggressive;
  } else if (m_config.engine.learningSensitivity == L"conservative") {
    flags |= kRustModeLearningConservative;
  }
  if (m_config.engine.vAssist) flags |= kRustModeVAssist;
  if (m_config.engine.uMode) flags |= kRustModeUMode;
  if (m_config.input.dateAutoFormat) flags |= kRustModeDateAutoFormat;
  if (m_config.input.englishWordInput) flags |= kRustModeEnglishWordInput;
  if (m_config.input.symbolToolbox) flags |= kRustModeSymbolToolbox;
  if (m_config.input.emojiInput) flags |= kRustModeEmojiInput;
  if (CurrentProcessAppContainerState(nullptr)) {
    flags &= ~kRustModeClipboardBackground;
    flags |= kRustModeClipboardDisabled;
  } else {
    if (m_config.clipboard.backgroundEnabled) flags |= kRustModeClipboardBackground;
    if (ShouldSuppressClipboardForPrivacy()) flags |= kRustModeClipboardDisabled;
  }
  if (m_traditionalOutput) flags |= kRustModeTraditionalOutput;
  if (m_compositionState.userPhraseComposeActive && m_compositionState.userPhraseComposeValid) {
    flags |= kRustModeUserPhraseComposeActive;
  }
  return flags;
}

DWORD CSrfTip::GetCompartmentDWORD(REFGUID guid, DWORD fallback) const {
  if (!m_pCompartmentMgr) return fallback;

  ITfCompartment* compartment = nullptr;
  HRESULT hr = m_pCompartmentMgr->GetCompartment(guid, &compartment);
  if (FAILED(hr) || !compartment) return fallback;

  VARIANT value;
  VariantInit(&value);
  DWORD out = fallback;
  if (SUCCEEDED(compartment->GetValue(&value)) && value.vt == VT_I4) out = value.lVal;
  VariantClear(&value);
  compartment->Release();
  return out;
}

void CSrfTip::SetCompartmentDWORD(REFGUID guid, DWORD value) {
  if (!m_pCompartmentMgr || m_tid == 0) return;

  ITfCompartment* compartment = nullptr;
  HRESULT hr = m_pCompartmentMgr->GetCompartment(guid, &compartment);
  if (FAILED(hr) || !compartment) return;

  VARIANT var;
  VariantInit(&var);
  var.vt = VT_I4;
  var.lVal = value;
  (void)compartment->SetValue(m_tid, &var);
  compartment->Release();
}

bool CSrfTip::IsActiveTextServiceProfile() const {
  if (!m_pThreadMgr) return false;
  // 与本仓库 register.cpp 相同的获取方式；TSF 文档明确 out 参数不可为 nullptr。
  ITfInputProcessorProfiles* profiles = nullptr;
  const HRESULT hrCreate =
      CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER,
                       IID_ITfInputProcessorProfiles, reinterpret_cast<void**>(&profiles));
  if (FAILED(hrCreate) || !profiles) return false;
  LANGID langid = 0;
  CLSID profileClsid = {};
  const HRESULT hr = profiles->GetActiveLanguageProfile(CLSID_SrfTsfTip, &langid, &profileClsid);
  profiles->Release();
  return hr == S_OK && IsEqualCLSID(profileClsid, GUID_PROFILE_SRF);
}

bool CSrfTip::IsConfiguredHotkey(UINT vk, const SrfHotkeyOptions& hotkey) const {
  if (!hotkey.enabled || hotkey.vk == 0 || hotkey.vk != vk) return false;
  const bool ctrlDown = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
  const bool shiftDown = (GetKeyState(VK_SHIFT) & 0x8000) != 0;
  const bool altDown = (GetKeyState(VK_MENU) & 0x8000) != 0;
  const bool needCtrl = (hotkey.modifiers & TF_MOD_CONTROL) != 0;
  const bool needShift = (hotkey.modifiers & TF_MOD_SHIFT) != 0;
  const bool needAlt = (hotkey.modifiers & TF_MOD_ALT) != 0;
  return ctrlDown == needCtrl && shiftDown == needShift && altDown == needAlt;
}

SrfHotkeyScope CSrfTip::EffectiveHotkeyScope() const {
  if (const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName())) {
    if (options->hasHotkeyScope) return options->hotkeyScope;
  }
  return m_config.input.hotkeyScope;
}

bool CSrfTip::IsGameHotkeyPassthroughActive() const {
  if (m_pureGameMode) return true;
  bool appGameProfile = false;
  if (const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName())) {
    appGameProfile =
        (options->hasGameProfile && options->gameCompactProfile) || options->hasGameInputMode;
  }
  return appGameProfile || m_gameCompatActive || m_configuredGameCompatActive ||
         m_builtinGameCompatActive || m_manualGameCompatActive;
}

bool CSrfTip::IsGameChatImeHotkeysAllowed() const {
  if (m_config.compatibility.gameBlockImeHotkeys && IsGameHotkeyPassthroughActive()) return false;
  return SrfGameAllowChatImeHotkeys(IsGameHotkeyPassthroughActive(), m_pureGameMode,
                                    EffectiveGameInputMode(), m_gameChat.chatActive);
}

SrfGameShiftMode CSrfTip::EffectiveGameShiftMode(UINT side) const {
  if (side != VK_LSHIFT && side != VK_RSHIFT) return SrfGameShiftMode::Off;
  const bool right = side == VK_RSHIFT;
  if (const auto* app = FindAppOptions(m_config, CompatibilityAppName())) {
    const auto mode = right ? app->gameRightShift : app->gameLeftShift;
    if (mode != SrfGameShiftMode::Inherit) return mode;
  }
  return right ? m_config.compatibility.gameRightShift : m_config.compatibility.gameLeftShift;
}

SrfGameInputMode CSrfTip::EffectiveGameInputMode() const {
  if (m_pureGameMode) return SrfEffectiveGameInputMode(true, m_config.compatibility.gameInputMode);
  if (const auto* options = FindAppOptions(m_config, CompatibilityAppName())) {
    if (options->hasGameInputMode) return options->gameInputMode;
    if (options->hasAsciiMode && options->asciiMode) return SrfGameInputMode::Passthrough;
  }
  return m_config.compatibility.gameInputMode;
}

bool CSrfTip::ShouldHandleGameChatHotkey() const {
  return IsGameHotkeyPassthroughActive() &&
         (EffectiveGameInputMode() == SrfGameInputMode::Manual ||
          EffectiveGameInputMode() == SrfGameInputMode::AutoText) &&
         !m_config.privacy.enabled && !m_sensitiveInputActive;
}

SrfGameEnterBehavior CSrfTip::EffectiveGameEnterBehavior() const {
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  const auto configured = options && options->hasGameEnterBehavior
                              ? options->gameEnterBehavior
                              : m_config.compatibility.gameEnterBehavior;
  return SrfGameFieldEnter(m_gameChat.activeFieldProfile, configured);
}

bool CSrfTip::EffectiveGameEnterSelectCandidate() const {
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  return options && options->hasGameEnterSelectCandidate
             ? options->gameEnterSelectCandidate
             : m_config.compatibility.gameEnterSelectCandidate;
}

bool CSrfTip::EffectiveGameAutoUia() const {
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  return options && options->hasGameAutoUia ? options->gameAutoUia
                                            : m_config.compatibility.gameAutoUia;
}

bool CSrfTip::EffectiveGameStatusIndicator() const {
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  return options && options->hasGameStatusIndicator ? options->gameStatusIndicator
                                                    : m_config.compatibility.gameStatusIndicator;
}

void CSrfTip::ShowGameInputStatus(const wchar_t* text, bool actionRequired) {
  if ((!actionRequired && !EffectiveGameStatusIndicator()) || m_uiLessMode ||
      GetAncestor(GetForegroundWindow(), GA_ROOT) != m_compatibilityHwnd ||
      m_sensitiveInputActive || m_config.privacy.enabled)
    return;
  // A small non-activating transient uses the existing notification renderer.
  // Candidate UI supersedes it as soon as typing starts.
  RECT anchor = {};
  if (ResolveCandidateGameOverlayAnchor(m_compatibilityHwnd, m_fullscreenCompatActive,
                                        FindAppOptions(m_config, CompatibilityAppName()),
                                        &anchor) ||
      (actionRequired && TryGetScreenSafeRect(m_compatibilityHwnd, &anchor))) {
    m_notificationWindow.Show(text, &anchor, m_config.compatibility.gameStatusDurationMs,
                              SrfNotificationTone::Chinese,
                              m_config.compatibility.gameStatusScalePercent);
  }
}

void CSrfTip::SetGameChatActive(bool active) {
  if (m_gameChat.chatActive == active) {
    if (!active && m_gameChat.chatPhase == SrfGameChatPhase::Awaiting) {
      m_gameChat.chatPhase = SrfGameChatPhase::Passive;
      m_gameChat.chatSource = SrfGameTextSource::None;
      m_gameChat.awaitingUntil = 0;
      m_gameChat.awaitingHintAt = 0;
      m_gameChat.openAttemptAt = 0;
      if (m_deferredTimerHwnd) KillTimer(m_deferredTimerHwnd, kGameChatProbeTimerId);
      m_gameChat.chatOwner = nullptr;
      m_gameChat.chatOwnerProcessId = 0;
      m_notificationWindow.Hide();
    }
    return;
  }
  // A Shift press started in gameplay must not become a tap in the chat field.
  m_shiftTapTracker.Reset();
  m_shiftTapActive = false;
  m_shiftTapUsedWithOtherKey = false;
  const SrfGameTextSource previousSource = m_gameChat.chatSource;
  const ULONGLONG now = GetTickCount64();
  if (active) {
    if (m_compositionState.pComposition) {
      RequestCancelCompositionOnFocusLoss();
      return;
    }
    m_gameChat.chatSavedImeOpen = m_imeOpen;
    m_gameChat.chatOwner = m_compatibilityHwnd;
    m_gameChat.chatOwnerProcessId = m_compatibilityProcessId;
    m_gameChat.chatEditableIdentity = m_gameChat.editableVerified ? m_gameChat.editableIdentity : 0;
    m_gameChat.chatActive = true;
    m_gameChat.chatPhase = SrfGameChatPhase::Editing;
    m_gameChat.chatOpenedAt = now;
    m_gameChat.awaitingUntil = 0;
    m_gameChat.awaitingHintAt = 0;
    if (m_deferredTimerHwnd) KillTimer(m_deferredTimerHwnd, kGameChatProbeTimerId);
    if (m_gameChat.chatSource == SrfGameTextSource::None)
      m_gameChat.chatSource = SrfGameTextSource::Manual;
    m_imeOpen = true;
    ShowGameInputStatus(SrfGameFieldModeLabel(m_gameChat.activeFieldProfile));
  } else {
    m_gameChat.pendingPaste.clear();
    m_gameChat.dismissedIdentity = m_gameChat.editableIdentity;
    if (m_pKeySink) m_pKeySink->m_pendingKeyEdits.Cancel();
    ++m_gameChat.tsfProbeSerial;
    m_gameChat.tsfProbePending = false;
    ++m_focusGeneration;
    m_gameChat.chatActive = false;
    m_gameChat.chatPhase = SrfGameChatPhase::Passive;
    m_gameChat.chatSource = SrfGameTextSource::None;
    m_gameChat.awaitingUntil = 0;
    m_gameChat.chatEditableIdentity = 0;
    m_imeOpen = m_gameChat.chatSavedImeOpen;
    m_gameChat.chatOwner = nullptr;
    m_gameChat.chatOwnerProcessId = 0;
    m_notificationWindow.Hide();
    EndInputSession(L"game-chat-exit");
  }
  ApplyDefaultPunctuationForImeMode();
  SyncCompartmentState();
  SyncStatusModel();
  UpdatePreservedKeysForHotkeyScope();
  const SrfGameTextSource loggedSource = active ? m_gameChat.chatSource : previousSource;
  const wchar_t* source = loggedSource == SrfGameTextSource::Native          ? L"native"
                          : loggedSource == SrfGameTextSource::Tsf           ? L"tsf_scope"
                          : loggedSource == SrfGameTextSource::Automation    ? L"uia"
                          : loggedSource == SrfGameTextSource::Learned       ? L"learned"
                          : loggedSource == SrfGameTextSource::Geometry      ? L"geometry"
                          : loggedSource == SrfGameTextSource::AlwaysChinese ? L"always_chinese"
                                                                             : L"manual";
  std::wstring line = active ? L"phase=editing source=" : L"phase=passthrough source=";
  line += source;
  line += L" verified=";
  line += m_gameChat.editableVerified ? L"1" : L"0";
  line += L" app=";
  line += CompatibilityAppName();
  SrfTsfDiagnosticLog(L"game-chat.state", line.c_str());
  if (active) {
    const bool automatic = loggedSource != SrfGameTextSource::Manual &&
                           loggedSource != SrfGameTextSource::AlwaysChinese;
    LogGameChatEvent(automatic ? L"open_confirmed" : L"open_manual", source,
                     m_gameChat.openAttemptAt ? now - m_gameChat.openAttemptAt : 0);
    m_gameChat.openAttemptAt = 0;
  } else {
    LogGameChatEvent(L"close", source, m_gameChat.chatOpenedAt ? now - m_gameChat.chatOpenedAt : 0);
    m_gameChat.chatOpenedAt = 0;
  }
}

void CSrfTip::LogGameChatEvent(const wchar_t* event, const wchar_t* source,
                               ULONGLONG elapsed) const {
  if (m_config.privacy.enabled || m_sensitiveInputActive ||
      !SrfTsfLogEnabled(SrfTsfLogLevel::Basic))
    return;
  auto token = [](std::wstring value) {
    for (auto& ch : value) {
      if (std::iswspace(ch) || ch == L'=' || ch == L',') ch = L'_';
    }
    return value;
  };
  const std::wstring line =
      std::wstring(L"event=") + event + L" source=" + source + L" app=" +
      token(CompatibilityAppName()) + L" class=" + token(WindowClassName(m_compatibilityHwnd)) +
      L" display=" + (m_fullscreenCompatActive ? L"fullscreen_like" : L"windowed") + L" channel=" +
      EffectiveCommitTransportName() + L" tsf_insert=" +
      (m_gameChat.tsfEvidence.insertQueryAccepted
           ? L"query_ok"
           : (m_gameChat.tsfEvidence.insertAtSelectionAvailable ? L"available" : L"unconfirmed")) +
      L" elapsed_ms=" + std::to_wstring(elapsed);
  SrfTsfDiagnosticLog(L"game-chat.session", line.c_str());
}

class CEditSessionGameTextProbe final : public ITfEditSession {
  LONG refs_ = 1;
  CSrfTip* tip_;
  ITfContext* context_;
  SrfFocusSnapshot focus_;
  SrfGameFocusEvidence request_;
  std::uint64_t serial_;

 public:
  CEditSessionGameTextProbe(CSrfTip* tip, ITfContext* context, std::uint64_t serial)
      : tip_(tip), context_(context), focus_(tip->CaptureFocusSnapshot(context)), serial_(serial) {
    tip_->AddRef();
    context_->AddRef();
    request_.target = tip_->m_compatibilityHwnd;
    request_.processId = tip_->m_compatibilityProcessId;
    request_.nativeFocus = tip_->m_gameChat.lastNativeFocus;
    request_.context = reinterpret_cast<std::uintptr_t>(context);
    request_.generation = tip_->m_focusGeneration;
  }
  ~CEditSessionGameTextProbe() {
    context_->Release();
    tip_->Release();
  }
  STDMETHODIMP QueryInterface(REFIID id, void** out) override {
    if (!out) return E_POINTER;
    *out = nullptr;
    if (id != IID_IUnknown && id != IID_ITfEditSession) return E_NOINTERFACE;
    *out = static_cast<ITfEditSession*>(this);
    AddRef();
    return S_OK;
  }
  STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
  STDMETHODIMP_(ULONG) Release() override {
    const ULONG refs = InterlockedDecrement(&refs_);
    if (!refs) delete this;
    return refs;
  }
  STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
    if (serial_ != tip_->m_gameChat.tsfProbeSerial || !tip_->FocusSnapshotMatches(focus_) ||
        GetAncestor(GetForegroundWindow(), GA_ROOT) != request_.target)
      return S_OK;
    tip_->m_gameChat.tsfProbePending = false;
    auto evidence = request_;
    const ULONGLONG started = GetTickCount64();
    TF_STATUS status = {};
    TF_SELECTION selection = {};
    ULONG count = 0;
    if (SUCCEEDED(context_->GetStatus(&status)) && !(status.dwDynamicFlags & TF_SD_READONLY) &&
        SUCCEEDED(context_->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &count)) &&
        count && selection.range) {
      evidence.insertProbePerformed = true;
      ITfInsertAtSelection* insert = nullptr;
      if (SUCCEEDED(context_->QueryInterface(IID_ITfInsertAtSelection,
                                             reinterpret_cast<void**>(&insert))) &&
          insert) {
        ITfRange* insertionRange = nullptr;
        evidence.insertAtSelectionAvailable = true;
        evidence.insertQueryAccepted = SUCCEEDED(
            insert->InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, L"", 0, &insertionRange));
        if (insertionRange) insertionRange->Release();
        insert->Release();
      }
      ITfProperty* property = nullptr;
      VARIANT value;
      VariantInit(&value);
      if (SUCCEEDED(context_->GetProperty(GUID_PROP_INPUTSCOPE, &property)) && property &&
          SUCCEEDED(property->GetValue(cookie, selection.range, &value)) &&
          value.vt == VT_UNKNOWN && value.punkVal) {
        ITfInputScope* scope = nullptr;
        if (SUCCEEDED(value.punkVal->QueryInterface(IID_ITfInputScope,
                                                    reinterpret_cast<void**>(&scope))) &&
            scope) {
          InputScope* scopes = nullptr;
          UINT length = 0;
          bool text = false, sensitive = false;
          if (SUCCEEDED(scope->GetInputScopes(&scopes, &length)) && scopes) {
            for (UINT i = 0; length <= 64 && i < length; ++i) {
              sensitive |= scopes[i] == IS_PASSWORD;
              // Default/writable alone is deliberately not evidence of a chat field.
              text |= scopes[i] == IS_CHAT || scopes[i] == IS_SEARCH ||
                      scopes[i] == IS_EMAIL_SMTPEMAILADDRESS || scopes[i] == IS_URL;
            }
            CoTaskMemFree(scopes);
          }
          if (text && !sensitive &&
              TryGetTextExtRect(cookie, context_, selection.range, &evidence.bounds)) {
            evidence.editable = true;
            evidence.element = evidence.context ? evidence.context : 1;
          }
          scope->Release();
        }
      }
      VariantClear(&value);
      if (property) property->Release();
    }
    if (selection.range) selection.range->Release();
    evidence.checked = started;
    if (serial_ == tip_->m_gameChat.tsfProbeSerial && tip_->FocusSnapshotMatches(focus_) &&
        GetAncestor(GetForegroundWindow(), GA_ROOT) == request_.target &&
        tip_->m_gameChat.lastNativeFocus == request_.nativeFocus)
      tip_->m_gameChat.tsfEvidence = evidence;
    return S_OK;
  }
};

void CSrfTip::ScheduleGameTextProbe() {
  const ULONGLONG now = GetTickCount64();
  const ULONGLONG interval = m_gameChat.chatPhase == SrfGameChatPhase::Awaiting ? 50 : 150;
  if (!m_pFocusContext || !m_tid || now - m_gameChat.tsfProbeTick < interval) return;
  if (m_gameChat.tsfProbePending && now - m_gameChat.tsfProbeTick < 500) return;
  m_gameChat.tsfProbeTick = now;
  auto* probe = new (std::nothrow)
      CEditSessionGameTextProbe(this, m_pFocusContext, ++m_gameChat.tsfProbeSerial);
  if (!probe) return;
  m_gameChat.tsfProbePending = true;
  HRESULT session = E_FAIL;
  const HRESULT hr =
      m_pFocusContext->RequestEditSession(m_tid, probe, TF_ES_ASYNC | TF_ES_READ, &session);
  probe->Release();
  if (FAILED(hr) || FAILED(session)) m_gameChat.tsfProbePending = false;
}

static std::vector<std::wstring> GameFocusWindowClasses(HWND focus, HWND root) {
  std::vector<std::wstring> classes;
  for (HWND hwnd = focus; hwnd && classes.size() < 16; hwnd = GetAncestor(hwnd, GA_PARENT)) {
    auto name = LowerAscii(WindowClassName(hwnd));
    if (name.empty()) break;
    classes.push_back(std::move(name));
    if (hwnd == root) return classes;
  }
  return {};
}

static std::wstring GameChatFieldRegistryPath(std::wstring app) {
  const auto slash = app.find_last_of(L"\\/");
  if (slash != std::wstring::npos) app.erase(0, slash + 1);
  if (app.empty() || app.size() > 128 || app.find_first_of(L"*?:") != std::wstring::npos) return {};
  return L"Software\\kaixin\\GameChatFields\\" + app;
}

static bool GameNativeFieldBounds(HWND focus, HWND root, RECT* bounds) {
  if (!focus || focus == root) return false;
  RECT frame = {};
  DWORD focusPid = 0, rootPid = 0;
  GetWindowThreadProcessId(focus, &focusPid);
  GetWindowThreadProcessId(root, &rootPid);
  return GetAncestor(focus, GA_ROOT) == root && focusPid && focusPid == rootPid &&
         IsWindowVisible(focus) && IsWindowEnabled(focus) && GetWindowRect(focus, bounds) &&
         GetWindowRect(root, &frame) && bounds->left >= frame.left && bounds->top >= frame.top &&
         bounds->right <= frame.right && bounds->bottom <= frame.bottom &&
         bounds->right - bounds->left >= 60 && bounds->bottom > bounds->top &&
         (bounds->bottom - bounds->top) * 2ll < frame.bottom - frame.top;
}

static std::uint64_t GameNativeFieldSignature(HWND focus, HWND root) {
  std::uint64_t hash = 14695981039346656037ull;
  for (int depth = 0; focus && depth < 16; ++depth, focus = GetAncestor(focus, GA_PARENT)) {
    const auto name = LowerAscii(WindowClassName(focus));
    if (name.empty() || name.find(L"password") != std::wstring::npos) return 0;
    const DWORD style = static_cast<DWORD>(GetWindowLongPtrW(focus, GWL_STYLE));
    if ((name == L"edit" || name.find(L"richedit") == 0) && (style & (ES_READONLY | ES_PASSWORD)))
      return 0;
    for (wchar_t ch : name)
      hash = (hash ^ ch) * 1099511628211ull;
    hash = (hash ^ (style & ~(WS_VISIBLE | WS_DISABLED | WS_MAXIMIZE | WS_MINIMIZE))) *
           1099511628211ull;
    if (focus == root) return hash;
    hash = (hash ^ static_cast<unsigned>(GetDlgCtrlID(focus))) * 1099511628211ull;
  }
  return 0;
}

bool CSrfTip::LearnGameChatField() {
  const auto path = GameChatFieldRegistryPath(CompatibilityAppName());
  // One registry value holds the complete request, including its expiry.
  const auto request = SrfGameFieldRegistryNumber(path, L"LearnRequest");
  const auto profile = request ? request & 255 : 1;  // legacy requests learned chat fields
  if (!SrfValidGameFieldProfile(profile)) return false;
  const auto until = request ? request >> 8 : SrfGameFieldRegistryNumber(path, L"LearnUntil");
  if (!until) return false;
  FILETIME timestamp = {};
  GetSystemTimeAsFileTime(&timestamp);
  ULARGE_INTEGER clock = {};
  clock.LowPart = timestamp.dwLowDateTime;
  clock.HighPart = timestamp.dwHighDateTime;
  const auto now = clock.QuadPart / 10000000ull - 11644473600ull;
  if (until < now || until - now > 120) return false;
  TF_STATUS status = {};
  const HWND focus = GetFocus();
  RECT bounds = {};
  if (!m_pFocusContext || FAILED(m_pFocusContext->GetStatus(&status)) ||
      (status.dwDynamicFlags & TF_SD_READONLY) ||
      !GameNativeFieldBounds(focus, m_compatibilityHwnd, &bounds)) {
    ShowGameInputStatus(L"未找到可记录的输入框焦点");
    return true;
  }
  const auto signature = GameNativeFieldSignature(focus, m_compatibilityHwnd);
  if (!SrfWriteGameFieldProfile(path, signature, profile)) {
    ShowGameInputStatus(L"未能保存输入框特征");
    return true;
  }
  RegDeleteKeyValueW(HKEY_CURRENT_USER, path.c_str(), request ? L"LearnRequest" : L"LearnUntil");
  m_gameChat.cachedFieldSignature = signature;
  m_gameChat.hasFieldRecords = true;
  m_gameChat.cachedFieldProfile = profile;
  m_gameChat.activeFieldProfile = profile;
  ShowGameInputStatus(L"已保存此输入框的用途和回车设置");
  return true;
}

void CSrfTip::RefreshGameChatFocus() {
  const bool game = IsGameHotkeyPassthroughActive();
  const bool allowed = game && EffectiveGameInputMode() != SrfGameInputMode::Passthrough &&
                       !m_config.privacy.enabled && !m_sensitiveInputActive &&
                       m_compatibilityHwnd &&
                       GetAncestor(GetForegroundWindow(), GA_ROOT) == m_compatibilityHwnd;
  if ((m_gameChat.chatActive || m_gameChat.chatPhase == SrfGameChatPhase::Awaiting) &&
      (m_gameChat.chatOwner != m_compatibilityHwnd ||
       m_gameChat.chatOwnerProcessId != m_compatibilityProcessId || !allowed))
    SetGameChatActive(false);
  if (m_gameChat.chatActive && EffectiveGameInputMode() == SrfGameInputMode::Manual &&
      m_gameChat.chatSource != SrfGameTextSource::Manual)
    SetGameChatActive(false);
  m_gameChat.editableVerified = false;
  m_gameChat.activeFieldProfile = 0;
  m_gameChat.editableIdentity = 0;
  m_gameChat.nativeEdit = nullptr;
  const RECT previousBounds = m_gameChat.editableBounds;
  m_gameChat.editableBounds = {};
  if (!allowed) {
    if (m_gameChat.candidateFieldWidthDip) {
      m_gameChat.candidateFieldWidthDip = 0;
      InvalidateCandidatePageLayoutCache();
    }
    m_gameChat.dismissedIdentity = 0;
    m_gameChat.awaitingUntil = 0;
    return;
  }
  GUITHREADINFO info = {sizeof(info)};
  const DWORD threadId =
      m_compatibilityHwnd ? GetWindowThreadProcessId(m_compatibilityHwnd, nullptr) : 0;
  const bool nativeFocusValid = threadId && GetGUIThreadInfo(threadId, &info) && info.hwndFocus &&
                                GetAncestor(info.hwndFocus, GA_ROOT) == m_compatibilityHwnd;
  if (info.hwndFocus != m_gameChat.lastNativeFocus) {
    m_gameChat.cachedFieldSignature = 0;
    m_gameChat.lastNativeFocus = info.hwndFocus;
    m_gameChat.tsfEvidence = {};
    ++m_gameChat.tsfProbeSerial;
    m_gameChat.tsfProbePending = false;
    m_gameChat.tsfProbeTick = 0;
    m_gameChat.dismissedIdentity = 0;
    m_gameChat.geometryFocus = nullptr;
  }
  if (m_gameChat.learningTarget != m_compatibilityHwnd ||
      m_gameChat.learningProcessId != m_compatibilityProcessId) {
    m_gameChat.learningTarget = m_compatibilityHwnd;
    m_gameChat.learningProcessId = m_compatibilityProcessId;
    m_gameChat.fieldRegistryPath = GameChatFieldRegistryPath(CompatibilityAppName());
    HKEY fieldKey = nullptr;
    m_gameChat.hasFieldRecords =
        !m_gameChat.fieldRegistryPath.empty() &&
        RegOpenKeyExW(HKEY_CURRENT_USER, m_gameChat.fieldRegistryPath.c_str(), 0, KEY_QUERY_VALUE,
                      &fieldKey) == ERROR_SUCCESS;
    if (fieldKey) RegCloseKey(fieldKey);
    m_gameChat.cachedFieldSignature = 0;
  }
  TF_STATUS status = {};
  bool contextFocused = false;
  ITfDocumentMgr* document = nullptr;
  if (m_pThreadMgr && SUCCEEDED(m_pThreadMgr->GetFocus(&document)) && document) {
    ITfContext* top = nullptr;
    if (SUCCEEDED(document->GetTop(&top)) && top) {
      contextFocused = top == m_pFocusContext;
      top->Release();
    }
    document->Release();
  }
  HWND contextWindow = m_pFocusContext ? ResolveContextWindow(m_pFocusContext) : nullptr;
  const bool contextOwner = contextWindow
                                ? GetAncestor(contextWindow, GA_ROOT) == m_compatibilityHwnd
                                : m_compatibilityProcessId == GetCurrentProcessId();
  const bool writable = contextFocused && contextOwner && m_pFocusContext &&
                        SUCCEEDED(m_pFocusContext->GetStatus(&status)) &&
                        !(status.dwDynamicFlags & TF_SD_READONLY);
  SrfGameTextSource source = SrfGameTextSource::None;
  LearnedGameField automationField;
  bool knownAutomationField = false;
  const bool detecting = EffectiveGameInputMode() == SrfGameInputMode::AutoText ||
                         m_gameChat.chatActive ||
                         m_gameChat.chatPhase == SrfGameChatPhase::Awaiting;
  if (detecting && nativeFocusValid && writable && IsWindowVisible(info.hwndFocus) &&
      IsWindowEnabled(info.hwndFocus)) {
    ScheduleGameTextProbe();
    const bool openedWithNewCaret = (m_gameChat.chatPhase == SrfGameChatPhase::Awaiting ||
                                     m_gameChat.chatSource == SrfGameTextSource::Geometry) &&
                                    info.hwndFocus != m_gameChat.openingFocus &&
                                    info.hwndCaret == info.hwndFocus;
    RECT fieldBounds = {};
    const auto signature =
        (m_gameChat.hasFieldRecords || openedWithNewCaret) &&
                GameNativeFieldBounds(info.hwndFocus, m_compatibilityHwnd, &fieldBounds)
            ? GameNativeFieldSignature(info.hwndFocus, m_compatibilityHwnd)
            : 0;
    if (signature && signature != m_gameChat.cachedFieldSignature) {
      m_gameChat.cachedFieldSignature = signature;
      m_gameChat.cachedFieldProfile =
          SrfReadGameFieldProfile(m_gameChat.fieldRegistryPath, signature);
    }
    if (signature) m_gameChat.activeFieldProfile = m_gameChat.cachedFieldProfile;
    const auto cls = LowerAscii(WindowClassName(info.hwndFocus));
    const LONG_PTR style = GetWindowLongPtrW(info.hwndFocus, GWL_STYLE);
    const bool nativeEdit = cls == L"edit" || cls.find(L"richedit") == 0;
    if (nativeEdit && !(style & (ES_READONLY | ES_PASSWORD))) {
      m_gameChat.editableIdentity = reinterpret_cast<std::uintptr_t>(info.hwndFocus);
      m_gameChat.editableVerified = true;
      GetWindowRect(info.hwndFocus, &m_gameChat.editableBounds);
      source = SrfGameTextSource::Native;
      m_gameChat.nativeEdit = info.hwndFocus;
    } else if (!nativeEdit) {
      const ULONGLONG now = GetTickCount64();
      if (m_gameChat.tsfEvidence.context == reinterpret_cast<std::uintptr_t>(m_pFocusContext) &&
          m_gameChat.tsfEvidence.generation == m_focusGeneration &&
          m_gameChat.tsfEvidence.nativeFocus == info.hwndFocus &&
          m_gameChat.tsfEvidence.target == m_compatibilityHwnd &&
          m_gameChat.tsfEvidence.processId == m_compatibilityProcessId &&
          m_gameChat.tsfEvidence.editable &&
          SrfGameFocusEvidenceFresh(m_gameChat.tsfEvidence.checked, now) &&
          (!m_gameChat.chatActive || m_gameChat.chatSource != SrfGameTextSource::Automation)) {
        m_gameChat.editableVerified = true;
        m_gameChat.editableIdentity = m_gameChat.tsfEvidence.element;
        m_gameChat.editableBounds = m_gameChat.tsfEvidence.bounds;
        source = SrfGameTextSource::Tsf;
      }
      if (!m_gameChat.editableVerified && signature &&
          (m_gameChat.activeFieldProfile || openedWithNewCaret)) {
        const bool learned = m_gameChat.activeFieldProfile != 0;
        const auto checked = GetTickCount64();
        if (signature && openedWithNewCaret &&
            (m_gameChat.geometryFocus != info.hwndFocus ||
             !EqualRect(&m_gameChat.geometryBounds, &fieldBounds))) {
          m_gameChat.geometryFocus = info.hwndFocus;
          m_gameChat.geometryBounds = fieldBounds;
          m_gameChat.geometrySince = checked;
        }
        if (learned ||
            (signature && openedWithNewCaret && checked - m_gameChat.geometrySince >= 100)) {
          m_gameChat.editableVerified = true;
          m_gameChat.editableIdentity = reinterpret_cast<std::uintptr_t>(info.hwndFocus);
          m_gameChat.editableBounds = fieldBounds;
          source = learned ? SrfGameTextSource::Learned : SrfGameTextSource::Geometry;
        }
      }
      if (!m_gameChat.editableVerified && EffectiveGameAutoUia()) {
        SrfGameFocusEvidence request = {}, evidence = {};
        request.target = m_compatibilityHwnd;
        request.processId = m_compatibilityProcessId;
        request.nativeFocus = info.hwndFocus;
        request.context = reinterpret_cast<std::uintptr_t>(m_pFocusContext);
        request.generation = m_focusGeneration;
        const bool polled = SrfPollGameFocusEvidence(request, &evidence);
        if (polled && evidence.editable && evidence.needsStability) {
          automationField = {LowerAscii(CompatibilityAppName()),
                             GameFocusWindowClasses(info.hwndFocus, request.target),
                             request.processId, evidence.element};
          knownAutomationField =
              !automationField.windowClasses.empty() &&
              std::any_of(m_gameChat.learnedFields.begin(), m_gameChat.learnedFields.end(),
                          [&automationField](const LearnedGameField& field) {
                            return field.app == automationField.app &&
                                   field.processId == automationField.processId &&
                                   field.windowClasses == automationField.windowClasses &&
                                   field.element == automationField.element;
                          });
        }
        if (polled && evidence.editable &&
            SrfGameTextEvidenceReady(evidence.checked, evidence.stableSince,
                                     evidence.needsStability, knownAutomationField)) {
          m_gameChat.editableVerified = true;
          m_gameChat.editableIdentity = evidence.element;
          m_gameChat.editableBounds = evidence.bounds;
          POINT points[2] = {{evidence.bounds.left, evidence.bounds.top},
                             {evidence.bounds.right, evidence.bounds.bottom}};
          if (PhysicalToLogicalPointForPerMonitorDPI(m_compatibilityHwnd, &points[0]) &&
              PhysicalToLogicalPointForPerMonitorDPI(m_compatibilityHwnd, &points[1])) {
            m_gameChat.editableBounds = {points[0].x, points[0].y, points[1].x, points[1].y};
          } else
            m_gameChat.editableBounds = {};
          source = SrfGameTextSource::Automation;
        } else if (evidence.checked && !evidence.editable && m_gameChat.tsfEvidence.checked &&
                   !m_gameChat.tsfEvidence.editable) {
          m_gameChat.dismissedIdentity = 0;
        }
      }
    }
  }
  if (!nativeFocusValid ||
      (nativeFocusValid && (!IsWindowVisible(info.hwndFocus) || !IsWindowEnabled(info.hwndFocus))))
    m_gameChat.dismissedIdentity = 0;
  if (!EqualRect(&m_gameChat.editableBounds, &previousBounds)) {
    const LONG width = m_gameChat.editableBounds.right - m_gameChat.editableBounds.left;
    const UINT fieldWidth =
        width >= 120
            ? static_cast<UINT>(std::clamp(
                  MulDiv(width, 96, DpiForScreenRect(&m_gameChat.editableBounds)), 260, 4096))
            : 0;
    if (fieldWidth != m_gameChat.candidateFieldWidthDip) {
      m_gameChat.candidateFieldWidthDip = fieldWidth;
      InvalidateCandidatePageLayoutCache();
    }
  }
  // Manual activation may precede the field becoming visible. Once confirmed,
  // bind it to that field so a mouse click outside ends the session too.
  if (m_gameChat.chatActive && m_gameChat.chatSource == SrfGameTextSource::Manual &&
      !m_gameChat.chatEditableIdentity && m_gameChat.editableVerified)
    m_gameChat.chatEditableIdentity = m_gameChat.editableIdentity;
  if (m_gameChat.chatActive && m_gameChat.chatEditableIdentity &&
      (!m_gameChat.editableVerified ||
       m_gameChat.editableIdentity != m_gameChat.chatEditableIdentity)) {
    SetGameChatActive(false);
  }
  if (m_gameChat.editableIdentity && m_gameChat.editableIdentity != m_gameChat.dismissedIdentity)
    m_gameChat.dismissedIdentity = 0;
  const bool awaiting = m_gameChat.chatPhase == SrfGameChatPhase::Awaiting;
  const bool autoMode = EffectiveGameInputMode() == SrfGameInputMode::AutoText;
  const bool verifiedOpen = autoMode && m_gameChat.editableVerified &&
                            m_gameChat.editableIdentity != m_gameChat.dismissedIdentity;
  if (!m_gameChat.chatActive &&
      (verifiedOpen || EffectiveGameInputMode() == SrfGameInputMode::Chinese)) {
    m_gameChat.chatSource = verifiedOpen ? source : SrfGameTextSource::AlwaysChinese;
    SetGameChatActive(true);
    if (m_gameChat.chatActive && source == SrfGameTextSource::Automation && !knownAutomationField &&
        !automationField.app.empty() && !automationField.windowClasses.empty()) {
      constexpr size_t kMaxLearnedFields = 16;
      if (m_gameChat.learnedFields.size() == kMaxLearnedFields)
        m_gameChat.learnedFields.erase(m_gameChat.learnedFields.begin());
      m_gameChat.learnedFields.push_back(std::move(automationField));
    }
    if (m_gameChat.chatActive) return;
  }
  const ULONGLONG now = GetTickCount64();
  if (awaiting && now >= m_gameChat.awaitingUntil) {
    const auto attempt = m_gameChat.openAttemptAt;
    SetGameChatActive(false);
    ShowGameInputStatus(L"未确认输入栏，请用中文聊天热键");
    const wchar_t* reason = !nativeFocusValid ? L"no_native_focus"
                            : (!m_pFocusContext || !contextFocused || !contextOwner)
                                ? L"no_tsf_context"
                            : !writable ? L"readonly_tsf_context"
                                        : L"editable_not_verified";
    std::wstring detail = L"phase=passthrough reason=";
    detail += reason;
    detail += L" app=";
    detail += CompatibilityAppName();
    SrfTsfDiagnosticLog(L"game-chat.open", detail.c_str());
    LogGameChatEvent(L"open_missed", reason, attempt ? now - attempt : 0);
  } else if (awaiting && m_gameChat.awaitingHintAt && now >= m_gameChat.awaitingHintAt) {
    m_gameChat.awaitingHintAt = 0;
    ShowGameInputStatus(L"等待确认聊天输入栏");
  }
}

void CSrfTip::ObserveGameChatOpen(UINT vk, LPARAM lParam) {
  if (EffectiveGameInputMode() != SrfGameInputMode::AutoText || !ShouldHandleGameChatHotkey() ||
      m_gameChat.chatActive || (lParam & 0x40000000)) return;
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  if (!options || !IsConfiguredHotkey(vk, options->gameChatOpenKey)) return;
  m_gameChat.chatPhase = SrfGameChatPhase::Awaiting;
  m_gameChat.chatOwner = m_compatibilityHwnd;
  m_gameChat.chatOwnerProcessId = m_compatibilityProcessId;
  const ULONGLONG now = GetTickCount64();
  m_gameChat.awaitingUntil = now + 1200;
  m_gameChat.openAttemptAt = now;
  m_gameChat.openingFocus = m_gameChat.lastNativeFocus;
  m_gameChat.awaitingHintAt = now + 600;
  m_gameChat.dismissedIdentity = 0;
  if (m_deferredTimerHwnd) SetTimer(m_deferredTimerHwnd, kGameChatProbeTimerId, 50, nullptr);
  std::wstring detail = L"phase=awaiting reason=configured_open_key app=";
  detail += CompatibilityAppName();
  SrfTsfDiagnosticLog(L"game-chat.open", detail.c_str());
  // The physical opening key remains owned by the game.
}

bool CSrfTip::ObserveGameChatExit(UINT vk, LPARAM lParam) {
  RefreshKeyHotPathState();
  const bool repeated = (lParam & 0x40000000) != 0;
  const bool modified = HasCtrlOrAltDown() || (GetKeyState(VK_SHIFT) & 0x8000);
  const bool hasActiveComposition =
      !m_compositionState.reading.empty() ||
      m_gameChat.chatPhase == SrfGameChatPhase::Committing ||
      (m_pKeySink && m_pKeySink->m_pendingKeyEdits.Pending());
  const bool fieldHandlesEnter =
      vk == VK_RETURN && !modified && (m_gameChat.activeFieldProfile >> 4) != 0;
  const auto enterBehavior = EffectiveGameEnterBehavior();
  const auto resetChatToChineseOnEnter = [&]() {
    if (IsGameHotkeyPassthroughActive() && vk == VK_RETURN && !modified && !repeated &&
        !hasActiveComposition && !m_imeOpen && enterBehavior != SrfGameEnterBehavior::Stay) {
      m_imeOpen = true;
      ResetRuntimeAsciiFallbackFailures();
      ApplyDefaultPunctuationForImeMode();
      SyncCompartmentState();
      SyncStatusModel();
      RebuildContextModel();
      RedrawCandidateUi();
    }
  };
  if (EffectiveGameInputMode() == SrfGameInputMode::Chinese) {
    resetChatToChineseOnEnter();
    return false;
  }
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  const bool configuredClose =
      options ? IsConfiguredHotkey(vk, options->gameChatCloseKey)
              : (vk == VK_ESCAPE && !HasCtrlOrAltDown() && !(GetKeyState(VK_SHIFT) & 0x8000));
  const bool close = configuredClose && !fieldHandlesEnter;
  const bool enter = vk == VK_RETURN &&
                     SrfGameExitOnEnter(enterBehavior, m_gameChat.editableVerified);
  if (m_gameChat.chatPhase == SrfGameChatPhase::Awaiting && close && !repeated) {
    SetGameChatActive(false);
    return true;
  }
  if (!SrfGameShouldExitChat(IsGameHotkeyPassthroughActive(), m_gameChat.chatActive,
                             hasActiveComposition,
                             close || enter, close ? false : modified, repeated)) {
    if (m_gameChat.chatActive) resetChatToChineseOnEnter();
    return false;
  }
  SetGameChatActive(false);
  return true;
}

void CSrfTip::RefreshGameInputHealth() {
  if (RefreshPureGameModeFromRegistry()) return;
  if (!GetForegroundWindow() &&
      (m_gameChat.chatActive || m_gameChat.chatPhase == SrfGameChatPhase::Awaiting)) {
    SetGameChatActive(false);
  }
  if (m_gameChat.chatActive && m_pKeySink &&
      m_pKeySink->m_pendingKeyEdits.TimedOut(GetTickCount64())) {
    SetGameChatActive(false);
    SrfTsfDiagnosticLog(L"game-key.edit", L"status=cancelled reason=edit_session_timeout");
  }
  // The existing low-rate timer also clears candidates when a self-drawn field
  // closes without delivering any TSF key/focus notification.
  if (m_pThreadMgr && GetForegroundWindow() &&
      (m_gameChat.chatActive || m_gameChat.chatPhase == SrfGameChatPhase::Awaiting ||
       EffectiveGameInputMode() == SrfGameInputMode::AutoText))
    RefreshCompatibilityStateThrottled(true);
}

bool CSrfTip::ShouldHandleImeHotkeys() const {
  // Chat activation and transparent Shift taps have independent policies.
  if (IsGameHotkeyPassthroughActive() && !IsGameChatImeHotkeysAllowed()) return false;
  if (ShouldForceAsciiForCompatibility()) return false;
  switch (EffectiveHotkeyScope()) {
    case SrfHotkeyScope::Global:
      return true;
    case SrfHotkeyScope::TextOnly:
      return m_imeOpen && !m_compositionState.reading.empty();
    case SrfHotkeyScope::DisabledInGame:
      return !IsGameHotkeyPassthroughActive() || IsGameChatImeHotkeysAllowed();
    case SrfHotkeyScope::PerApp:
    default:
      return false;
  }
}

void CSrfTip::UpdatePreservedKeysForHotkeyScope() {
  const SrfHotkeyScope scope = EffectiveHotkeyScope();
  // Text-only keys remain registered so they can become available while a
  // composition is active; OnPreservedKey lets the idle keystroke pass on.
  const bool gameBlocksHotkeys = IsGameHotkeyPassthroughActive() && !IsGameChatImeHotkeysAllowed();
  const bool suppress = gameBlocksHotkeys || ShouldForceAsciiForCompatibility() ||
                        scope == SrfHotkeyScope::PerApp ||
                        (scope == SrfHotkeyScope::DisabledInGame && gameBlocksHotkeys);
  if (!m_preservedKeysRegistered && !m_preservedKeysSuppressedForHotkeyScope) return;
  const bool wantsGameKey = ShouldHandleGameChatHotkey();
  if (suppress == m_preservedKeysSuppressedForHotkeyScope &&
      wantsGameKey == m_registeredGameChatPolicy)
    return;
  // Release the previous registration before replacing a chat-only key set.
  UnregisterPreservedKeys();
  (void)RegisterPreservedKeys();
  m_preservedKeysSuppressedForHotkeyScope = suppress;
}

void CSrfTip::ToggleImeOpen() {
  const bool wasRuntimeFallback = m_runtimeAsciiFallbackActive;
  if (wasRuntimeFallback) {
    ClearRuntimeAsciiFallback();
    m_imeOpen = true;
  } else {
    m_imeOpen = !m_imeOpen;
    if (m_imeOpen) ResetRuntimeAsciiFallbackFailures();
  }
  if (!m_imeOpen) EndInputSession(L"english-mode");
  ApplyDefaultPunctuationForImeMode();
  // In-game language changes belong to this session only.
  if (!IsGameHotkeyPassthroughActive()) {
    if (CanRememberAppMode()) {
      const DWORD open = m_imeOpen ? 1u : 0u;
      const std::wstring path = std::wstring(kStateRegPath) + L"\\AppModes";
      RegSetKeyValueW(HKEY_CURRENT_USER, path.c_str(), m_activeAppName.c_str(),
                      REG_DWORD, &open, sizeof(open));
    } else if (!m_config.rememberAppMode || m_config.globalAscii) {
      SaveGlobalAsciiState(!m_imeOpen);
    }
  }
  SyncCompartmentState();
  SyncStatusModel();
  if (wasRuntimeFallback) UpdatePreservedKeysForHotkeyScope();
  RebuildContextModel();
  RedrawCandidateUi();
  if (m_config.ShouldShowNotification(SrfNotificationKind::Ime)) {
    // 与设置页说明一致：轻按 Shift 切换；通知用语使用中文。
    ShowNotification(SrfNotificationKind::Ime, m_imeOpen ? L"\u4e2d\u6587" : L"\u82f1\u6587");
  }
}

void CSrfTip::ToggleFullShape() {
  m_fullShape = !m_fullShape;
  SyncCompartmentState();
  SyncStatusModel();
  if (m_config.ShouldShowNotification(SrfNotificationKind::FullShape)) {
    ShowNotification(SrfNotificationKind::FullShape,
                     m_fullShape ? L"Full shape on" : L"Full shape off");
  }
}

void CSrfTip::ToggleChinesePunctuation() {
  m_cnPunct = !m_cnPunct;
  SyncCompartmentState();
  SyncStatusModel();
  if (m_config.ShouldShowNotification(SrfNotificationKind::Punctuation)) {
    ShowNotification(SrfNotificationKind::Punctuation,
                     m_cnPunct ? L"Chinese punctuation on" : L"Chinese punctuation off");
  }
}

void CSrfTip::ToggleFuzzyPinyin() {
  m_fuzzyPinyin = !m_fuzzyPinyin;
  SyncCompartmentState();
  SyncStatusModel();
  if (!m_compositionState.reading.empty()) {
    RefreshCandidatesAsync();
    RedrawCandidateUi();
  }
  if (m_config.ShouldShowNotification(SrfNotificationKind::Fuzzy)) {
    ShowNotification(SrfNotificationKind::Fuzzy,
                     m_fuzzyPinyin ? L"Fuzzy pinyin on" : L"Fuzzy pinyin off");
  }
}

void CSrfTip::ToggleDoublePinyin() {
  m_doublePinyin = !m_doublePinyin;
  m_prefixCandidateCache.clear();
  SrfTip_ClearLookupCache();
  SyncCompartmentState();
  SyncStatusModel();
  if (!m_compositionState.reading.empty()) {
    RefreshCandidatesAsync();
    RedrawCandidateUi();
  }
  if (m_config.ShouldShowNotification(SrfNotificationKind::DoublePinyin)) {
    ShowNotification(SrfNotificationKind::DoublePinyin,
                     m_doublePinyin ? m_config.input.doubleScheme.c_str() : L"已切换到全拼");
  }
}

void CSrfTip::ToggleTraditionalOutput() {
  m_traditionalOutput = !m_traditionalOutput;
  ApplyRustModeFlags();
  SyncStatusModel();
  if (!m_compositionState.reading.empty()) {
    RefreshCandidatesAsync();
    RedrawCandidateUi();
  }
  if (m_config.ShouldShowNotification(SrfNotificationKind::Ime)) {
    ShowNotification(SrfNotificationKind::Ime, m_traditionalOutput ? L"\u7e41\u9ad4\u8f38\u51fa"
                                                                   : L"\u7b80\u4f53\u8f93\u51fa");
  }
}

void CSrfTip::CaptureManualModeOwner() {
  HWND hwnd = m_compatibilityHwnd;
  DWORD processId = m_compatibilityProcessId;
  std::wstring appName = m_compatibilityAppName;
  if (!hwnd) {
    hwnd = GetForegroundWindow();
    HWND root = hwnd ? GetAncestor(hwnd, GA_ROOT) : nullptr;
    if (root && IsWindowVisible(root)) hwnd = root;
    appName = ProcessNameForWindow(hwnd, &processId);
  }
  m_manualModeHwnd = hwnd;
  m_manualModeProcessId = processId;
  m_manualModeAppName = std::move(appName);
}

void CSrfTip::ClearManualModeOwner() {
  m_manualModeHwnd = nullptr;
  m_manualModeProcessId = 0;
  m_manualModeAppName.clear();
}

void CSrfTip::RestoreImeModeFromCurrentAppOptions() {
  const bool previousImeOpen = m_imeOpen;
  if (const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName())) {
    if (options->hasAsciiMode) {
      m_imeOpen = !options->asciiMode;
    }
  } else if (m_config.globalAscii) {
    m_imeOpen = !LoadGlobalAsciiState();
  } else if (CanRememberAppMode()) {
    m_imeOpen = RememberedImeOpen();
  } else {
    m_imeOpen = true;
  }
  if (previousImeOpen != m_imeOpen) {
    ApplyDefaultPunctuationForImeMode();
    SyncCompartmentState();
  }
}

bool CSrfTip::ReconcileManualModeOwner() {
  const bool manualModeActive =
      m_manualGameCompatActive || m_manualAsciiModeActive || m_manualCompatibilityBypass;
  if (!manualModeActive) {
    ClearManualModeOwner();
    return false;
  }
  if (!m_manualModeHwnd && m_manualModeProcessId == 0 && m_manualModeAppName.empty()) {
    CaptureManualModeOwner();
    return false;
  }

  const bool sameWindow = m_manualModeHwnd == m_compatibilityHwnd;
  const bool sameProcess =
      m_manualModeProcessId == 0 || m_manualModeProcessId == m_compatibilityProcessId;
  const bool sameApp = m_manualModeAppName.empty() || m_compatibilityAppName.empty() ||
                       WildcardMatchNoCase(m_manualModeAppName, m_compatibilityAppName) ||
                       WildcardMatchNoCase(m_compatibilityAppName, m_manualModeAppName);
  if (sameWindow && sameProcess && sameApp) return false;

  m_manualGameCompatActive = false;
  m_manualAsciiModeActive = false;
  m_manualCompatibilityBypass = false;
  ClearManualModeOwner();
  // bypass 曾把 m_imeOpen 强制为 true；切窗后按新窗口的配置恢复，
  // 否则非 TSF 宿主（只走按键驱动刷新）会把中文泄漏到下一个窗口。
  RestoreImeModeFromCurrentAppOptions();
  if (m_candidateUi) m_candidateUi->End();
  SrfTsfDiagnosticLog(L"manual-compatibility.owner-cleared", L"reason=foreground-changed");
  return true;
}

void CSrfTip::ToggleManualGameCompat(TfEditCookie ec) {
  // 非 TSF 宿主可能长期不触发兼容刷新；先刷新前台窗口，避免手动 owner
  // 抓到过期窗口而被下一次对账误清。
  RefreshCompatibilityState();
  if (ShouldHandleGameChatHotkey()) {
    if (m_gameChat.chatActive) {
      // The setup wizard can request field learning even in an auto-opened chat.
      if (LearnGameChatField()) return;
      SetGameChatActive(false);
      return;
    }
    m_gameChat.autoGameChatDismissedFocus = m_gameChat.autoGameChatFocus;
    m_gameChat.autoGameChatFocus = nullptr;
    m_gameChat.chatSource = SrfGameTextSource::Manual;
    m_gameChat.dismissedIdentity = 0;
    SetGameChatActive(true);
    if (m_gameChat.chatActive) LearnGameChatField();
    return;
  }
  ReconcileManualModeOwner();
  const bool forcedByAutomaticPolicy =
      ShouldForceAsciiForCompatibility() && !m_config.privacy.enabled && !m_sensitiveInputActive;
  const wchar_t* notificationText = nullptr;
  if (m_manualAsciiModeActive) {
    m_manualAsciiModeActive = false;
    notificationText = L"临时英文关";
  } else if (m_manualGameCompatActive) {
    m_manualGameCompatActive = false;
    notificationText = L"游戏兼容关";
  } else if (m_manualCompatibilityBypass) {
    m_manualCompatibilityBypass = false;
    m_manualGameCompatActive = false;
    RestoreImeModeFromCurrentAppOptions();
    notificationText = L"已恢复自动兼容策略";
  } else if (forcedByAutomaticPolicy) {
    // The existing game hotkey doubles as an explicit “恢复中文” action when
    // an automatic compatibility rule has taken over the current window.
    ClearRuntimeAsciiFallback();
    m_manualCompatibilityBypass = true;
    m_manualGameCompatActive = false;
    if (!m_imeOpen) {
      m_imeOpen = true;
      ApplyDefaultPunctuationForImeMode();
      SyncCompartmentState();
    }
    notificationText = L"已恢复中文（仅当前窗口）";
  } else {
    m_manualGameCompatActive = !m_manualGameCompatActive;
    notificationText = m_manualGameCompatActive ? L"游戏兼容开" : L"游戏兼容关";
  }
  if (m_manualGameCompatActive || m_manualCompatibilityBypass) {
    CaptureManualModeOwner();
  } else if (!m_manualAsciiModeActive) {
    ClearManualModeOwner();
  }
  // 手动开启后若策略为强制 ASCII，同步清理组合与候选窗（与临时英文开关一致）。
  // preserved-key 路径没有 EditSession cookie，改走异步 cleanup。
  if (ShouldForceAsciiForCompatibility()) {
    EndInputSession(L"manual-game-ascii", ec);
  }
  UpdatePreservedKeysForHotkeyScope();
  SyncStatusModel();
  RebuildContextModel();
  RedrawCandidateUi();
  if (m_config.ShouldShowNotification(SrfNotificationKind::AppOptions) && notificationText) {
    ShowNotification(SrfNotificationKind::AppOptions, notificationText);
  }
}

void CSrfTip::ToggleManualAsciiMode(TfEditCookie ec) {
  // 非 TSF 宿主可能长期不触发兼容刷新；先刷新前台窗口，避免手动 owner
  // 抓到过期窗口而被下一次对账误清。
  RefreshCompatibilityState();
  ReconcileManualModeOwner();
  const wchar_t* notificationText = nullptr;
  if (m_manualAsciiModeActive) {
    m_manualAsciiModeActive = false;
    notificationText = L"临时英文关";
  } else if (m_manualCompatibilityBypass) {
    m_manualCompatibilityBypass = false;
    RestoreImeModeFromCurrentAppOptions();
    notificationText = L"已恢复自动兼容策略";
  } else if (ShouldForceAsciiForCompatibility() && !m_config.privacy.enabled &&
             !m_sensitiveInputActive) {
    // 临时英文快捷键在自动 ASCII 状态下提供同一个明确的“恢复中文”入口。
    // 该分支只会在 bypass 为 false 时到达（前一支已拦截 true），故恒为开启。
    ClearRuntimeAsciiFallback();
    m_manualCompatibilityBypass = true;
    if (!m_imeOpen) {
      m_imeOpen = true;
      ApplyDefaultPunctuationForImeMode();
      SyncCompartmentState();
    }
    notificationText = L"已恢复中文（仅当前窗口）";
  } else {
    m_manualAsciiModeActive = true;
    m_manualCompatibilityBypass = false;
    notificationText = L"临时英文开";
  }
  if (m_manualAsciiModeActive) {
    EndInputSession(L"manual-ascii-enter", ec);
  }
  if (m_manualAsciiModeActive || m_manualCompatibilityBypass) {
    CaptureManualModeOwner();
  } else {
    ClearManualModeOwner();
  }
  UpdatePreservedKeysForHotkeyScope();
  SyncStatusModel();
  RebuildContextModel();
  RedrawCandidateUi();
  if (m_config.ShouldShowNotification(SrfNotificationKind::Ime) && notificationText) {
    ShowNotification(SrfNotificationKind::Ime, notificationText);
  }
}

void CSrfTip::LearnCommittedText(const std::wstring& committedText) {
  if (m_sensitiveInputActive || ShouldForceAsciiForCompatibility() ||
      ShouldSuppressLearningForPrivacy()) {
    return;
  }
  if (!m_compositionState.reading.empty() && !committedText.empty()) {
    SrfTip_LearnCommit(m_compositionState.reading, committedText);
  }
}

HRESULT CSrfTip::RequestCommitCandidate(size_t idx) {
  ITfContext* context = m_compositionState.pCompositionContext
                            ? m_compositionState.pCompositionContext
                            : m_pFocusContext;
  if (!context || m_tid == 0) return E_FAIL;
  if (m_candidateView.candidatesReading != m_compositionState.reading) return S_OK;

  const std::wstring snapshotReading = m_compositionState.reading;
  const std::wstring snapshotCommitted =
      idx < m_candidateView.candidates.size() ? m_candidateView.candidates[idx] : std::wstring();
  const CandidateMetaParts snapshotMeta = idx < m_candidateView.candidateMeta.size()
                                              ? m_candidateView.candidateMeta[idx]
                                              : CandidateMetaParts{};
  std::vector<std::wstring> snapshotSkippedCandidates;
  if (idx < m_candidateView.candidates.size()) {
    const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
    const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
    const size_t weakStart = std::max(static_cast<size_t>(pageStart), idx + 1);
    const size_t weakEnd =
        std::min(static_cast<size_t>(pageEndExclusive), m_candidateView.candidates.size());
    snapshotSkippedCandidates.reserve(idx + (weakEnd > weakStart ? weakEnd - weakStart : 0));
    for (size_t i = 0; i < idx; ++i) {
      snapshotSkippedCandidates.push_back(m_candidateView.candidates[i]);
    }
    for (size_t i = weakStart; i < weakEnd; ++i) {
      snapshotSkippedCandidates.push_back(m_candidateView.candidates[i]);
    }
  }
  if (snapshotMeta.prefixPlaceholder) {
    std::wstring line = L"idx=" + std::to_wstring(idx);
    line += L", reading=";
    line += ShortenForLog(m_compositionState.reading, 24);
    SrfTsfDiagnosticLog(L"commit-candidate.skip-placeholder", line.c_str());
    return S_OK;
  }

  CEditSessionCommitCandidate* edit = new (std::nothrow)
      CEditSessionCommitCandidate(this, context, idx, snapshotReading, snapshotCommitted,
                                  snapshotMeta, std::move(snapshotSkippedCandidates), true);
  if (!edit) return E_OUTOFMEMORY;

  HRESULT hrSession = E_FAIL;
  const ULONGLONG requestStart = GetTickCount64();
  HRESULT hr = context->RequestEditSession(m_tid, edit, TF_ES_SYNC | TF_ES_READWRITE, &hrSession);
  if (FAILED(hr) || hrSession == TS_E_SYNCHRONOUS) {
    hrSession = E_FAIL;
    hr = context->RequestEditSession(m_tid, edit, TF_ES_ASYNC | TF_ES_READWRITE, &hrSession);
  }
  const ULONGLONG requestElapsed = GetTickCount64() - requestStart;
  edit->Release();
  std::wstring line = L"idx=" + std::to_wstring(idx);
  line += L", wait_ms=";
  line += std::to_wstring(requestElapsed);
  wchar_t hrBuf[16] = {};
  line += L", hr=0x";
  swprintf_s(hrBuf, L"%08lX", static_cast<unsigned long>(hr));
  line += hrBuf;
  line += L", session=0x";
  swprintf_s(hrBuf, L"%08lX", static_cast<unsigned long>(hrSession));
  line += hrBuf;
  line += L", reading_len=";
  line += std::to_wstring(snapshotReading.size());
  line += L", committed_len=";
  line += std::to_wstring(snapshotCommitted.size());
  SrfTsfDiagnosticLog(L"commit-candidate.request-edit-session", line.c_str());
  if (FAILED(hr)) return hr;
  return hrSession;
}

HRESULT CSrfTip::CommitReadingTextAndToggle(TfEditCookie ec, ITfContext* pic,
                                            bool toggleImeAfterCommit) {
  const HRESULT hr = CommitReadingText(ec, pic);
  if (SUCCEEDED(hr)) {
    ResetRuntimeAsciiFallbackFailures();
    if (toggleImeAfterCommit) {
      ToggleImeOpen();
    }
  }
  return hr;
}

HRESULT CSrfTip::RequestCommitReadingText(bool toggleImeAfterCommit) {
  ITfContext* context = m_compositionState.pCompositionContext
                            ? m_compositionState.pCompositionContext
                            : m_pFocusContext;
  if (!context || m_tid == 0) return E_FAIL;

  CEditSessionCommitReadingText* edit =
      new (std::nothrow) CEditSessionCommitReadingText(this, toggleImeAfterCommit);
  if (!edit) return E_OUTOFMEMORY;

  HRESULT hrSession = E_FAIL;
  HRESULT hr = context->RequestEditSession(m_tid, edit, TF_ES_SYNC | TF_ES_READWRITE, &hrSession);
  if (!edit->Executed() && (FAILED(hr) || hrSession == TS_E_SYNCHRONOUS)) {
    hrSession = E_FAIL;
    hr = context->RequestEditSession(m_tid, edit, TF_ES_ASYNC | TF_ES_READWRITE, &hrSession);
  }
  edit->Release();
  if (FAILED(hr)) return hr;
  return hrSession;
}

std::wstring CSrfTip::TranslateDirectKey(UINT vk, LPARAM lParam, bool shiftDown) const {
  if (vk == VK_SPACE) return L" ";

  std::array<BYTE, 256> keyboardState = {};
  (void)GetKeyboardState(keyboardState.data());
  auto syncToggleOrModifier = [&](int key) {
    const SHORT state = GetKeyState(key);
    keyboardState[key] = static_cast<BYTE>(((state & 0x8000) != 0 ? 0x80 : 0x00) |
                                           ((state & 0x0001) != 0 ? 0x01 : 0x00));
  };
  syncToggleOrModifier(VK_CONTROL);
  syncToggleOrModifier(VK_MENU);
  syncToggleOrModifier(VK_CAPITAL);
  syncToggleOrModifier(VK_NUMLOCK);
  keyboardState[VK_SHIFT] =
      static_cast<BYTE>((keyboardState[VK_SHIFT] & 0x01) | (shiftDown ? 0x80 : 0x00));
  keyboardState[VK_LSHIFT] =
      static_cast<BYTE>((keyboardState[VK_LSHIFT] & 0x01) | (shiftDown ? 0x80 : 0x00));
  keyboardState[VK_RSHIFT] =
      static_cast<BYTE>((keyboardState[VK_RSHIFT] & 0x01) | (shiftDown ? 0x80 : 0x00));
  const bool capsLockOn = (keyboardState[VK_CAPITAL] & 0x01) != 0;

  const UINT scanCode = HIWORD(static_cast<DWORD>(lParam)) & 0xff
                            ? (HIWORD(static_cast<DWORD>(lParam)) & 0xff)
                            : MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
  std::array<wchar_t, 8> buffer = {};
  const int rc = ToUnicodeEx(vk, scanCode, keyboardState.data(), buffer.data(),
                             static_cast<int>(buffer.size()), 0, GetKeyboardLayout(0));
  if (rc < 0) {
    std::array<BYTE, 256> emptyState = {};
    (void)ToUnicodeEx(vk, scanCode, emptyState.data(), buffer.data(),
                      static_cast<int>(buffer.size()), 0, GetKeyboardLayout(0));
    return FallbackPrintableText(vk, shiftDown, capsLockOn);
  }
  if (rc <= 0) return FallbackPrintableText(vk, shiftDown, capsLockOn);
  return std::wstring(buffer.data(), rc);
}

namespace {

bool SrfBuildCompletedPunctuationPair(wchar_t ch, std::wstring* pair) {
  if (!pair) return false;

  switch (ch) {
    case L'(':
      pair->assign(L"()");
      return true;
    case L'[':
      pair->assign(L"[]");
      return true;
    case L'{':
      pair->assign(L"{}");
      return true;
    case L'<':
      pair->assign(L"<>");
      return true;
    case L'"':
      pair->assign(L"\"\"");
      return true;
    case L'\'':
      pair->assign(L"''");
      return true;
    case L'\uff08':
      pair->assign(L"\uff08\uff09");
      return true;
    case L'\u3010':
      pair->assign(L"\u3010\u3011");
      return true;
    case L'\uff3b':
      pair->assign(L"\uff3b\uff3d");
      return true;
    case L'\uff5b':
      pair->assign(L"\uff5b\uff5d");
      return true;
    case L'\u300a':
      pair->assign(L"\u300a\u300b");
      return true;
    case L'\uff1c':
      pair->assign(L"\uff1c\uff1e");
      return true;
    case L'\u201c':
      pair->assign(L"\u201c\u201d");
      return true;
    case L'\u2018':
      pair->assign(L"\u2018\u2019");
      return true;
    case L'\uff02':
      pair->assign(L"\uff02\uff02");
      return true;
    case L'\uff07':
      pair->assign(L"\uff07\uff07");
      return true;
    case L'\u3008':
      pair->assign(L"\u3008\u3009");
      return true;
    case L'\u300c':
      pair->assign(L"\u300c\u300d");
      return true;
    case L'\u300e':
      pair->assign(L"\u300e\u300f");
      return true;
    case L'\u3014':
      pair->assign(L"\u3014\u3015");
      return true;
    case L'\u3016':
      pair->assign(L"\u3016\u3017");
      return true;
    default:
      return false;
  }
}

}  // namespace

std::wstring CSrfTip::ConvertDirectText(std::wstring text) {
  return SrfConvertDirectText(text, m_config.input, m_cnPunct, m_fullShape, m_nextDoubleQuoteOpen,
                              m_nextSingleQuoteOpen);
}

std::wstring CSrfTip::ConvertDirectTextWithCompletion(std::wstring text, LONG* cursorOffset) {
  if (cursorOffset) *cursorOffset = -1;

  if (m_config.input.autoPairPunct && text.size() == 1) {
    std::wstring pair;
    const wchar_t raw = text[0];
    if (raw == L'"') {
      if (!m_config.input.chineseHalfwidth && m_cnPunct && m_config.input.curlyPunct) {
        pair.assign(L"\u201c\u201d");
      } else if (!m_config.input.chineseHalfwidth &&
                 (m_cnPunct || m_config.input.symbolFullwidth || m_fullShape)) {
        pair.assign(L"\uff02\uff02");
      } else {
        pair.assign(L"\"\"");
      }
      if (cursorOffset) *cursorOffset = 1;
      return pair;
    }
    if (raw == L'\'') {
      if (!m_config.input.chineseHalfwidth && m_cnPunct && m_config.input.curlyPunct) {
        pair.assign(L"\u2018\u2019");
      } else if (!m_config.input.chineseHalfwidth &&
                 (m_cnPunct || m_config.input.symbolFullwidth || m_fullShape)) {
        pair.assign(L"\uff07\uff07");
      } else {
        pair.assign(L"''");
      }
      if (cursorOffset) *cursorOffset = 1;
      return pair;
    }
  }

  std::wstring converted = ConvertDirectText(std::move(text));
  if (m_config.input.autoPairPunct && converted.size() == 1) {
    std::wstring pair;
    if (SrfBuildCompletedPunctuationPair(converted[0], &pair)) {
      if (cursorOffset) *cursorOffset = 1;
      return pair;
    }
  }

  return converted;
}

bool CSrfTip::ShouldHandleDirectKey(UINT vk) const {
  if (HasCtrlOrAltDown()) return false;
  return IsPrintableDirectVk(vk);
}

std::wstring CSrfTip::BuildCompositionDisplay() const {
  return m_compositionState.reading;
}

void CSrfTip::LoadConfiguration() {
  m_config = LoadSrfConfig();
  m_loadedConfigVersion = GetSrfConfigVersion();
  SrfTip_SetRetryOnFailureEnabled(m_config.engine.retryOnFailure);
}

bool CSrfTip::ReloadConfigurationIfChanged() {
  const uint64_t version = GetSrfConfigVersion();
  if (version == 0 || version == m_loadedConfigVersion) {
    return false;
  }

  EndInputSession(L"configuration-reload");
  LoadConfiguration();
  return true;
}

bool CSrfTip::HasConfigurationChanged() const {
  const uint64_t version = GetSrfConfigVersion();
  return version != 0 && version != m_loadedConfigVersion;
}

void CSrfTip::ApplyRuntimeConfigReload() {
  const bool previousDouble = m_config.input.defaultDoublePinyin;
  const bool previousDefaultFullShape = m_config.input.defaultFullShape;
  if (!ReloadConfigurationIfChanged()) {
    m_configReloadPending = false;
    return;
  }
  m_configReloadPending = false;
  if (previousDouble != m_config.input.defaultDoublePinyin) {
    m_doublePinyin = m_config.input.defaultDoublePinyin;
  }
  SrfTip_ClearLookupCache();
  m_prefixCandidateCache.clear();
  if (previousDefaultFullShape != m_config.input.defaultFullShape) {
    m_fullShape = m_config.input.defaultFullShape;
  }
  UnregisterPreservedKeys();
  (void)RegisterPreservedKeys();
  m_uiStyle = ResolveUiStyleForApp(m_activeAppName);
  InvalidateCandidatePageLayoutCache();
  InvalidateHotPathStateCache();
  RefreshCompatibilityState();
  ApplyRustModeFlags();
  SyncCompartmentState();
  ClampCandidateState();
  RebuildContextModel();
  SyncStatusModel();
  SrfTsfDiagnosticLog(L"config-reload.apply", L"runtime configuration reloaded");
}

void CSrfTip::ApplyPendingRuntimeConfigIfSafe() {
  if (!m_configReloadPending) return;
  if (!m_compositionState.reading.empty()) return;
  ApplyRuntimeConfigReload();
}

SrfUIStyle CSrfTip::ResolveUiStyleForApp(const std::wstring& appName) const {
  SrfUIStyle style = m_config.style;
  if (const SrfAppOptions* matchedOptions = FindAppOptions(m_config, appName)) {
    const SrfAppOptions& options = *matchedOptions;
    if (options.hasInlinePreedit) style.inlinePreedit = options.inlinePreedit;
    if (options.hasEnhancedPosition) style.enhancedPosition = options.enhancedPosition;
    if (options.hasCandidateTopmost) style.candidateTopmost = options.candidateTopmost;
    if (options.hasOverlayScale) {
      style.candidateScalePercent = std::clamp(options.overlayScalePercent, 50u, 200u);
    }
    if (options.hasOverlayAnchor) style.candidateOverlayAnchor = options.overlayAnchor;
    if (options.hasGameProfile && options.gameCompactProfile) {
      style.candidateHorizontal = true;
      style.candidateHorizontalCompact = true;
      style.candidatePageSize = std::min(style.candidatePageSize, 5u);
      style.candidateHorizontalCount = std::min(style.candidateHorizontalCount, 5u);
      style.candidateTopmost = true;
      style.candidateOpacity = 100;
      style.candidateMaterial = SrfCandidateMaterial::Solid;
      style.candidateDensity = SrfCandidateDensity::Compact;
      style.candidateLayoutVariant = SrfCandidateLayoutVariant::Compact;
      style.candidateLeftClick = false;
      style.candidateRightClick = false;
      style.showCandidateReading = false;
      style.showCandidateScore = false;
      style.showCandidateSource = false;
      style.showModeInCandidateHeader = false;
    }
  }
  return style;
}

SrfFocusPolicy CSrfTip::EffectiveFocusPolicy() const {
  const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName());
  if (options && options->hasFocusPolicy) {
    return options->focusPolicy;
  }
  if (IsBuiltinStrictFocusProcessName(m_activeAppName)) return SrfFocusPolicy::Strict;
  return SrfFocusPolicy::Normal;
}

const wchar_t* CSrfTip::EffectiveFocusPolicyName() const {
  switch (EffectiveFocusPolicy()) {
    case SrfFocusPolicy::Strict:
      return L"strict";
    case SrfFocusPolicy::Window:
      return L"window";
    case SrfFocusPolicy::Normal:
    default:
      return L"normal";
  }
}

void CSrfTip::InvalidateHotPathStateCache() {
  m_lastKeyHotPathRefreshTick = 0;
  m_lastCompatibilityRefreshTick = 0;
}

void CSrfTip::RefreshRuntimeConfig() {
  if (!HasConfigurationChanged()) {
    ApplyPendingRuntimeConfigIfSafe();
    return;
  }
  if (!m_compositionState.reading.empty()) {
    if (!m_configReloadPending) {
      SrfTsfDiagnosticLog(L"config-reload.defer", L"composition active; deferring reload");
    }
    m_configReloadPending = true;
    return;
  }
  ApplyRuntimeConfigReload();
}

bool CSrfTip::RefreshPureGameModeFromRegistry() {
  DWORD value = 0;
  DWORD bytes = sizeof(value);
  const bool enabled = RegGetValueW(HKEY_CURRENT_USER, kStateRegPath, kStatePureGameModeValue,
                                    RRF_RT_REG_DWORD, nullptr, &value, &bytes) == ERROR_SUCCESS &&
                       value != 0;
  if (enabled == m_pureGameMode) return enabled;
  m_pureGameMode = enabled;
  m_shiftTapTracker.Reset();
  m_lastKeyHotPathRefreshTick = 0;
  if (enabled) {
    // Cancel rather than commit pending input. Leave m_imeOpen and the saved
    // normal ASCII preference intact so turning the override off restores it.
    SetGameChatActive(false);
    EndInputSession(L"pure-game-mode");
    if (m_pKeySink) m_pKeySink->m_pendingKeyEdits.Cancel();
    m_notificationWindow.Hide();
  }
  UpdatePreservedKeysForHotkeyScope();
  SyncStatusModel();
  return enabled;
}

void CSrfTip::RefreshKeyHotPathState() {
  if (RefreshPureGameModeFromRegistry()) return;
  const ULONGLONG now = GetTickCount64();
  const HWND foreground = GetForegroundWindow();
  if (foreground != m_keyHotPathForeground) {
    m_keyHotPathForeground = foreground;
    m_lastKeyHotPathRefreshTick = 0;
  }
  if (m_lastKeyHotPathRefreshTick != 0 &&
      now - m_lastKeyHotPathRefreshTick < kKeyHotPathRefreshMs) {
    ApplyPendingRuntimeConfigIfSafe();
    if (IsGameHotkeyPassthroughActive() &&
        (m_gameChat.chatActive || EffectiveGameInputMode() == SrfGameInputMode::AutoText))
      RefreshGameChatFocus();
    SyncStatusModel();
    return;
  }

  RefreshRuntimeConfig();
  RefreshCompatibilityState();
  m_lastCompatibilityRefreshTick = now;
  ApplyGlobalAsciiStateFromRegistry();
  SyncStatusModel();
  m_lastKeyHotPathRefreshTick = now;
}

void CSrfTip::RefreshCompatibilityStateThrottled(bool force) {
  const ULONGLONG now = GetTickCount64();
  if (!force && m_lastCompatibilityRefreshTick != 0 &&
      now - m_lastCompatibilityRefreshTick < kCompatibilityRefreshMs) {
    return;
  }
  RefreshCompatibilityState();
  m_lastCompatibilityRefreshTick = now;
}

void CSrfTip::RefreshCompatibilityState() {
  if (RefreshPureGameModeFromRegistry()) return;
  const SrfUIStyle previousEffectiveStyle = EffectiveCandidateUiStyle();

  HWND hwnd = GetForegroundWindow();
  HWND root = hwnd ? GetAncestor(hwnd, GA_ROOT) : nullptr;
  if (root && IsWindowVisible(root)) hwnd = root;

  if (m_compatibilityHwnd != hwnd) {
    m_shiftTapTracker.Reset();
    m_notificationWindow.Hide();
    m_gameCompatActive = false;
    m_configuredGameCompatActive = false;
    m_builtinGameCompatActive = false;
    m_fullscreenCompatActive = false;
    m_compatLastRawHitTick = 0;
    m_fullscreenCompatCandidateHwnd = nullptr;
    m_fullscreenCompatCandidateSince = 0;
  }
  m_compatibilityHwnd = hwnd;
  m_compatibilityAppName = ProcessNameForWindow(hwnd, &m_compatibilityProcessId);
  if (m_compatibilityAppName.empty()) m_compatibilityAppName = m_activeAppName;
  (void)ReconcileManualModeOwner();

  const bool wasSensitiveInputActive = m_sensitiveInputActive;
  m_sensitiveInputActive = SrfIsSensitiveInputContext(m_activeAppName);
  if (!wasSensitiveInputActive && m_sensitiveInputActive) {
    SrfTip_ClearLookupCache();
    ReleaseCompositionState();
    SrfTsfDiagnosticLog(L"sensitive-context.enter", L"status=cleared sensitive=1");
  }

  const ULONGLONG now = GetTickCount64();
  const bool rawFullscreen =
      m_config.compatibility.fullscreenDetection && IsFullscreenForegroundWindow(hwnd);
  std::wstring className = WindowClassName(hwnd);
  const bool genericFrameworkClass =
      _wcsicmp(className.c_str(), L"GLFW30") == 0 || _wcsicmp(className.c_str(), L"SDL_app") == 0;
  const bool builtinGameClassMatch =
      IsBuiltinGameWindowClass(className) && (!genericFrameworkClass || rawFullscreen);
  const std::wstring& compatibilityAppName = CompatibilityAppName();
  const bool rawConfiguredGameCompat = IsConfiguredGameProcessName(m_config, compatibilityAppName);
  const bool rawBuiltinGameCompat =
      m_config.compatibility.builtinGameList &&
      SrfClassifyGame(false, IsBuiltinGameProcessName(compatibilityAppName), builtinGameClassMatch);
  const bool rawGameCompat = rawConfiguredGameCompat || rawBuiltinGameCompat;

  const LONG_PTR foregroundStyle = hwnd ? GetWindowLongPtrW(hwnd, GWL_STYLE) : 0;
  // Known game surfaces can be classified immediately.  Unknown fullscreen
  // windows retain the short debounce below so a launcher/desktop transition
  // cannot unexpectedly switch transports while the user is typing.
  const bool immediateFullscreenCompat =
      rawFullscreen &&
      ((foregroundStyle & WS_POPUP) != 0 || rawBuiltinGameCompat || rawConfiguredGameCompat);
  if (!rawFullscreen) {
    m_fullscreenCompatCandidateHwnd = nullptr;
    m_fullscreenCompatCandidateSince = 0;
  } else if (m_fullscreenCompatCandidateHwnd != hwnd) {
    m_fullscreenCompatCandidateHwnd = hwnd;
    m_fullscreenCompatCandidateSince = now;
  }
  const bool stableFullscreen =
      rawFullscreen && (immediateFullscreenCompat || m_fullscreenCompatActive ||
                        (m_fullscreenCompatCandidateSince != 0 &&
                         now - m_fullscreenCompatCandidateSince >= kFullscreenCompatStableMs));

  const bool rawCompat = rawGameCompat || stableFullscreen;
  if (rawCompat) {
    m_compatLastRawHitTick = now;
    m_gameCompatActive = rawGameCompat;
    m_configuredGameCompatActive = rawConfiguredGameCompat;
    m_builtinGameCompatActive = rawBuiltinGameCompat;
    m_fullscreenCompatActive = stableFullscreen;
  } else if (m_compatLastRawHitTick != 0 &&
             now - m_compatLastRawHitTick < kCompatibilityReleaseDebounceMs) {
    // Keep the previous protection briefly while launchers hand off to the real game window.
  } else {
    m_gameCompatActive = false;
    m_configuredGameCompatActive = false;
    m_builtinGameCompatActive = false;
    m_fullscreenCompatActive = false;
  }
  if (m_runtimeHideUiFallbackActive &&
      (compatibilityAppName.empty() ||
       !WildcardMatchNoCase(m_runtimeHideUiFallbackAppName, compatibilityAppName))) {
    m_runtimeHideUiFallbackActive = false;
    m_runtimeHideUiFallbackAppName.clear();
  }
  const bool runtimeAsciiAppMismatch =
      !m_runtimeAsciiFallbackAppName.empty() &&
      (compatibilityAppName.empty() ||
       !WildcardMatchNoCase(m_runtimeAsciiFallbackAppName, compatibilityAppName));
  const bool runtimeAsciiExpired =
      m_runtimeAsciiFallbackActive &&
      (m_runtimeAsciiFallbackSinceTick == 0 || now < m_runtimeAsciiFallbackSinceTick ||
       now - m_runtimeAsciiFallbackSinceTick >= kRuntimeAsciiFallbackExpireMs);
  if (runtimeAsciiAppMismatch || runtimeAsciiExpired) {
    if (runtimeAsciiExpired && !runtimeAsciiAppMismatch) {
      SrfTsfDiagnosticLog(L"compatibility-fallback.expired",
                          L"runtime=ascii action=cleared reason=ttl_60s");
    }
    ClearRuntimeAsciiFallback();
  }

  RefreshGameChatFocus();
  const SrfFullscreenPolicy policy = EffectiveCompatibilityPolicy();
  const bool enteredAscii =
      (!m_hasLastCompatibilityPolicy || m_lastCompatibilityPolicy != SrfFullscreenPolicy::Ascii) &&
      policy == SrfFullscreenPolicy::Ascii;
  m_lastCompatibilityPolicy = policy;
  m_hasLastCompatibilityPolicy = true;
  if (enteredAscii) {
    m_compatibilityAsciiCleanupPending = true;
    EndInputSession(L"compatibility-ascii-enter");
  }
  const bool compatibilityHidesUi =
      policy == SrfFullscreenPolicy::Ascii || policy == SrfFullscreenPolicy::HideUi;
  m_uiStyle.candidateTopmost =
      ResolveUiStyleForApp(compatibilityAppName).candidateTopmost && !compatibilityHidesUi;
  UpdatePreservedKeysForHotkeyScope();

  if (ShouldSuppressCandidatesForPrivacy() && !m_candidateView.candidates.empty()) {
    m_candidateView.candidates.clear();
    m_candidateView.candidateMeta.clear();
    m_candidateView.candidateHasMore = false;
    ResetCandidateFullLookupState();
    m_candidateView.candidatesReading.clear();
    SetCandidateViewState(SrfCandidateViewState::Empty, L"privacy-refresh");
    InvalidateCandidatePageLayoutCache();
    ClampCandidateState();
    RebuildContextModel();
  }

  const SrfUIStyle currentEffectiveStyle = EffectiveCandidateUiStyle();
  if (!m_candidateView.candidates.empty() &&
      !CandidateWindowLayoutStyleEquals(previousEffectiveStyle, currentEffectiveStyle)) {
    InvalidateCandidatePageLayoutCache();
    ClampCandidateState();
    RebuildContextModel();
  }
}

void CSrfTip::RequestCompatibilityAsciiCleanup() {
  if (!m_compatibilityAsciiCleanupPending) return;
  if (!m_compositionState.pComposition) {
    m_compatibilityAsciiCleanupPending = false;
    if (!m_compositionState.reading.empty()) ReleaseCompositionState();
    return;
  }
  if (!m_compositionState.pCompositionContext || m_tid == 0) return;

  CEditSessionCompatibilityAsciiCleanup* edit =
      new (std::nothrow) CEditSessionCompatibilityAsciiCleanup(this);
  if (!edit) return;
  HRESULT hrSession = E_FAIL;
  const HRESULT hr = m_compositionState.pCompositionContext->RequestEditSession(
      m_tid, edit, TF_ES_ASYNC | TF_ES_READWRITE, &hrSession);
  edit->Release();
  if (SUCCEEDED(hr) || SUCCEEDED(hrSession)) {
    m_compatibilityAsciiCleanupPending = false;
    return;
  }
  if (SrfTsfDebugTraceEnabled()) {
    wchar_t line[144] = {};
    swprintf_s(line, L"compatibility ASCII cleanup request failed hr=0x%08lX session=0x%08lX",
               static_cast<unsigned long>(hr), static_cast<unsigned long>(hrSession));
    SrfTsfDebugLog(line);
  }
}

void CSrfTip::HandleCompatibilityAsciiCleanupEditSession(TfEditCookie ec) {
  if (!ShouldForceAsciiForCompatibility()) {
    m_compatibilityAsciiCleanupPending = false;
    return;
  }
  m_compatibilityAsciiCleanupPending = false;
  if (m_compositionState.pComposition) {
    CancelCompositionEdit(ec);
  } else {
    ReleaseCompositionState();
  }
  RebuildContextModel();
  SyncStatusModel();
}

const std::wstring& CSrfTip::CompatibilityAppName() const {
  return m_compatibilityAppName.empty() ? m_activeAppName : m_compatibilityAppName;
}

SrfFullscreenPolicy CSrfTip::EffectiveCompatibilityPolicy() const {
  if (m_config.privacy.enabled) return SrfFullscreenPolicy::Ascii;
  if (m_manualAsciiModeActive) return SrfFullscreenPolicy::Ascii;
  if (m_sensitiveInputActive) return SrfFullscreenPolicy::Ascii;
  if (IsGameHotkeyPassthroughActive()) {
    if (SrfGameShouldPassThrough(true, EffectiveGameInputMode(), m_gameChat.chatActive, false))
      return SrfFullscreenPolicy::Ascii;
    return SrfFullscreenPolicy::ShowUi;
  }
  if (m_manualCompatibilityBypass) return SrfFullscreenPolicy::Off;
  if (m_manualGameCompatActive) return m_config.compatibility.fullscreenPolicy;
  if (IsRuntimeAsciiFallbackActive()) return SrfFullscreenPolicy::Ascii;
  if (m_runtimeHideUiFallbackActive) return SrfFullscreenPolicy::HideUi;
  const std::wstring& appName = CompatibilityAppName();
  if (IsBuiltinAsciiOnlyProcessName(appName)) return SrfFullscreenPolicy::Ascii;
  if (const SrfAppOptions* matchedOptions = FindAppOptions(m_config, appName)) {
    const SrfAppOptions& options = *matchedOptions;
    if (options.hasHideUi && options.hideUi) return SrfFullscreenPolicy::HideUi;
    if (options.hasAsciiMode && options.asciiMode) return SrfFullscreenPolicy::Ascii;
    if ((options.hasAsciiMode && !options.asciiMode) || (options.hasHideUi && !options.hideUi)) {
      return SrfFullscreenPolicy::ShowUi;
    }
  }
  if (m_configuredGameCompatActive || m_builtinGameCompatActive || m_gameCompatActive) {
    return m_config.compatibility.fullscreenPolicy;
  }
  if (!m_fullscreenCompatActive) return SrfFullscreenPolicy::Off;
  return m_config.compatibility.fullscreenPolicy;
}

bool CSrfTip::ShouldHideUiForCompatibility() const {
  if (ShouldSuppressCandidatesForPrivacy()) return true;
  const SrfFullscreenPolicy policy = EffectiveCompatibilityPolicy();
  return policy == SrfFullscreenPolicy::Ascii || policy == SrfFullscreenPolicy::HideUi;
}

const wchar_t* CSrfTip::EffectiveCompatibilityPolicyName() const {
  switch (EffectiveCompatibilityPolicy()) {
    case SrfFullscreenPolicy::Ascii:
      return L"ascii";
    case SrfFullscreenPolicy::HideUi:
      return L"hide_ui";
    case SrfFullscreenPolicy::ShowUi:
      return L"show_ui";
    case SrfFullscreenPolicy::Off:
    default:
      return L"off";
  }
}

SrfOverlayBackend CSrfTip::EffectiveCandidateOverlayBackend() const {
  if (const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName())) {
    if (options->hasOverlayBackend) return options->overlayBackend;
  }
  return SrfOverlayBackend::Auto;
}

bool CSrfTip::ShouldOverrideHostCandidateVisibility() const {
  const auto* options = FindAppOptions(m_config, CompatibilityAppName());
  return options && options->overlayForceUi;
}

bool CSrfTip::ShouldUseExternalCandidateOverlay() const {
  if (CurrentProcessAppContainerState(nullptr)) return false;
  return ShouldUseExternalCandidateOverlayBackend(EffectiveCandidateOverlayBackend(),
                                                  CandidateGameOverlayActive(), m_uiLessMode,
                                                  ShouldHideUiForCompatibility());
}

SrfCommitTransport CSrfTip::RequestedCommitTransport() const {
  const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName());
  return options && options->hasCommitTransport ? options->commitTransport
                                                : m_config.compatibility.commitTransport;
}

SrfCommitTransport CSrfTip::EffectiveCommitTransport() const {
  const auto requested = RequestedCommitTransport();
  return requested == SrfCommitTransport::Auto ? SrfCommitTransport::Tsf : requested;
}

bool CSrfTip::CanUseNativeGameEdit(ITfContext* context) const {
  if (!context || !m_gameChat.chatActive || m_config.privacy.enabled || m_sensitiveInputActive ||
      !m_gameChat.nativeEdit || GetFocus() != m_gameChat.nativeEdit ||
      GetWindowThreadProcessId(m_gameChat.nativeEdit, nullptr) != GetCurrentThreadId() ||
      RequestedCommitTransport() != SrfCommitTransport::Auto ||
      m_gameChat.tsfEvidence.context != reinterpret_cast<std::uintptr_t>(context) ||
      m_gameChat.tsfEvidence.nativeFocus != m_gameChat.nativeEdit ||
      m_gameChat.tsfEvidence.generation != m_focusGeneration ||
      !SrfGameFocusEvidenceFresh(m_gameChat.tsfEvidence.checked, GetTickCount64()) ||
      !m_gameChat.tsfEvidence.insertProbePerformed ||
      m_gameChat.tsfEvidence.insertAtSelectionAvailable)
    return false;
  return IsWindowEnabled(m_gameChat.nativeEdit) && IsWindowVisible(m_gameChat.nativeEdit) &&
         !(GetWindowLongPtrW(m_gameChat.nativeEdit, GWL_STYLE) & (ES_READONLY | ES_PASSWORD));
}

const wchar_t* CSrfTip::EffectiveCommitTransportName() const {
  switch (EffectiveCommitTransport()) {
    case SrfCommitTransport::ClipboardPaste:
      return L"clipboard_paste";
    case SrfCommitTransport::UnicodeSendInput:
      return L"unicode_sendinput";
    case SrfCommitTransport::Auto:
      return L"auto";
    case SrfCommitTransport::Tsf:
    default:
      return L"tsf";
  }
}

bool CSrfTip::ShouldForceAsciiForCompatibility() const {
  return EffectiveCompatibilityPolicy() == SrfFullscreenPolicy::Ascii;
}

const wchar_t* CSrfTip::EffectiveInputModeSource() const {
  if (m_pureGameMode) return L"pure_game";
  if (m_config.privacy.enabled || m_sensitiveInputActive) return L"privacy";
  if (m_gameChat.chatActive) return L"game_chat";
  if (IsGameHotkeyPassthroughActive()) return L"game";
  if (m_manualCompatibilityBypass) return L"recovery";
  if (m_manualAsciiModeActive) return L"manual";
  if (IsRuntimeAsciiFallbackActive()) return L"fallback";

  const std::wstring& appName = CompatibilityAppName();
  if (const SrfAppOptions* options = FindAppOptions(m_config, appName)) {
    if (options->hasAsciiMode && options->asciiMode) return L"app";
    if (options->hasGameProfile && options->gameCompactProfile) return L"game";
  }
  if (IsBuiltinAsciiOnlyProcessName(appName) &&
      EffectiveCompatibilityPolicy() == SrfFullscreenPolicy::Ascii) {
    return L"game";
  }
  if (m_fullscreenCompatActive) {
    return L"fullscreen";
  }
  if (m_configuredGameCompatActive || m_builtinGameCompatActive || m_gameCompatActive ||
      m_manualGameCompatActive) {
    return L"game";
  }
  if (!m_imeOpen) return L"global";
  return L"chinese";
}

bool CSrfTip::ShouldUseBlindCommitForCompatibility() const {
  if (ShouldSuppressCandidatesForPrivacy()) return false;
  return EffectiveCompatibilityPolicy() == SrfFullscreenPolicy::HideUi;
}

bool CSrfTip::ShouldSuppressLearningForPrivacy() const {
  return m_config.privacy.enabled ||
         MatchesConfiguredProcessList(m_config.privacy.neverLearnProcessList, m_activeAppName);
}

bool CSrfTip::ShouldSuppressClipboardForPrivacy() const {
  return m_config.privacy.enabled ||
         MatchesConfiguredProcessList(m_config.privacy.neverClipboardProcessList, m_activeAppName);
}

bool CSrfTip::ShouldSuppressCandidatesForPrivacy() const {
  return m_config.privacy.enabled ||
         MatchesConfiguredProcessList(m_config.privacy.neverCandidateProcessList, m_activeAppName);
}

void CSrfTip::RecordCompatibilityUiFallback(const wchar_t* reason, HRESULT hr) {
  if (!m_config.compatibility.autoSuggestAppOptions) return;
  if (EffectiveCompatibilityPolicy() != SrfFullscreenPolicy::ShowUi) return;

  std::wstring appName = m_activeAppName;
  if (appName.empty()) appName = FocusedProcessName();
  if (appName.empty()) appName = L"(unknown)";

  m_runtimeHideUiFallbackActive = true;
  m_runtimeHideUiFallbackAppName = appName;

  wchar_t hrText[32] = {};
  swprintf_s(hrText, L"0x%08lX", static_cast<unsigned long>(hr));
  const std::wstring key = appName + L"|ui|" + (reason ? reason : L"CandidateUI") + L"|" + hrText;
  if (key == m_lastCompatibilityLogKey) return;
  m_lastCompatibilityLogKey = key;

  std::wstring line = L"Compatibility fallback: app=" + appName;
  line += L", api=";
  line += reason ? reason : L"CandidateUI";
  line += L", hr=";
  line += hrText;
  line += L", runtime=hide_ui, suggested_ini=[app:";
  line += appName;
  line += L"] hide_ui=1";
  AppendUtf8FileLine(LocalDataDir() / L"compatibility.log", line);

  if (SrfTsfDebugTraceEnabled()) {
    SrfTsfDebugLog(line.c_str());
  }
}

bool CSrfTip::IsRuntimeAsciiFallbackActive() const {
  if (!m_runtimeAsciiFallbackActive || m_runtimeAsciiFallbackSinceTick == 0) return false;
  const ULONGLONG now = GetTickCount64();
  return now >= m_runtimeAsciiFallbackSinceTick &&
         now - m_runtimeAsciiFallbackSinceTick < kRuntimeAsciiFallbackExpireMs;
}

void CSrfTip::ResetRuntimeAsciiFallbackFailures() {
  m_runtimeAsciiFallbackFailCount = 0;
  m_runtimeAsciiFallbackLastFailTick = 0;
}

void CSrfTip::ClearRuntimeAsciiFallback() {
  m_runtimeAsciiFallbackActive = false;
  m_runtimeAsciiFallbackAppName.clear();
  m_runtimeAsciiFallbackFailCount = 0;
  m_runtimeAsciiFallbackLastFailTick = 0;
  m_runtimeAsciiFallbackSinceTick = 0;
}

void CSrfTip::RecordCompatibilityFallback(const wchar_t* apiName, HRESULT hr) {
  if (!m_config.compatibility.autoSuggestAppOptions) return;

  std::wstring appName = m_activeAppName;
  if (appName.empty()) appName = FocusedProcessName();
  if (appName.empty()) appName = L"(unknown)";

  const ULONGLONG now = GetTickCount64();
  const bool sameApp = !m_runtimeAsciiFallbackAppName.empty() &&
                       WildcardMatchNoCase(m_runtimeAsciiFallbackAppName, appName);
  const bool withinWindow =
      sameApp && m_runtimeAsciiFallbackLastFailTick != 0 &&
      now >= m_runtimeAsciiFallbackLastFailTick &&
      (now - m_runtimeAsciiFallbackLastFailTick) <= kRuntimeAsciiFallbackFailWindowMs;
  if (withinWindow) {
    ++m_runtimeAsciiFallbackFailCount;
  } else {
    m_runtimeAsciiFallbackActive = false;
    m_runtimeAsciiFallbackSinceTick = 0;
    m_runtimeAsciiFallbackAppName = appName;
    m_runtimeAsciiFallbackFailCount = 1;
  }
  m_runtimeAsciiFallbackLastFailTick = now;

  wchar_t hrText[32] = {};
  swprintf_s(hrText, L"0x%08lX", static_cast<unsigned long>(hr));

  if (m_runtimeAsciiFallbackFailCount < kRuntimeAsciiFallbackFailThreshold) {
    std::wstring diag = L"app=" + appName;
    diag += L", api=";
    diag += apiName ? apiName : L"TSF";
    diag += L", hr=";
    diag += hrText;
    diag += L", streak=";
    diag += std::to_wstring(m_runtimeAsciiFallbackFailCount);
    diag += L"/";
    diag += std::to_wstring(kRuntimeAsciiFallbackFailThreshold);
    SrfTsfDiagnosticLog(L"compatibility-fallback.transient", diag.c_str());
    return;
  }

  m_runtimeAsciiFallbackActive = true;
  m_runtimeAsciiFallbackAppName = appName;
  m_runtimeAsciiFallbackSinceTick = now;

  const std::wstring key = appName + L"|" + (apiName ? apiName : L"TSF") + L"|" + hrText;
  if (key == m_lastCompatibilityLogKey) return;
  m_lastCompatibilityLogKey = key;

  std::wstring line = L"Compatibility fallback: app=" + appName;
  line += L", api=";
  line += apiName ? apiName : L"TSF";
  line += L", hr=";
  line += hrText;
  line += L", runtime=ascii, suggested_ini=[app:";
  line += appName;
  line += L"] ascii_mode=1";
  AppendUtf8FileLine(LocalDataDir() / L"compatibility.log", line);

  if (SrfTsfDebugTraceEnabled()) {
    SrfTsfDebugLog(line.c_str());
  }
}

void CSrfTip::SyncStatusModel() {
  m_status.Reset();
  m_status.asciiMode = !m_imeOpen || ShouldForceAsciiForCompatibility();
  m_status.disabled = ShouldForceAsciiForCompatibility();
  m_status.composing = !m_compositionState.reading.empty();
  m_status.fullShape = m_fullShape;
  m_status.chinesePunctuation = m_cnPunct;
  m_status.fuzzyPinyin = m_fuzzyPinyin;
  m_status.doublePinyin = m_doublePinyin;
  m_status.appName = m_activeAppName;
  m_status.modeSource = EffectiveInputModeSource();
  PublishTrayInputStatus(m_status.asciiMode, m_status.fullShape, m_status.chinesePunctuation,
                         m_status.modeSource);
}

void CSrfTip::SyncCandidateContextState(const CandidatePageLayoutMetrics* layout) {
  if (m_candidateView.candSel != m_candidateView.lastSyncedCandSel ||
      m_candidateView.candPage != m_candidateView.lastSyncedCandPage) {
    ++m_candidateView.candidateInteractionVersion;
    m_candidateView.lastSyncedCandSel = m_candidateView.candSel;
    m_candidateView.lastSyncedCandPage = m_candidateView.candPage;
  }
  if (m_candidateView.candidates.empty() || ShouldSuppressCandidatesForPrivacy()) {
    m_context.candidates.currentPage = 0;
    m_context.candidates.totalPages = 0;
    m_context.candidates.highlighted = 0;
    m_context.candidates.isLastPage = false;
    return;
  }

  CandidatePageLayoutMetrics ownedLayout;
  const CandidatePageLayoutMetrics& resolvedLayout = [&]() -> const CandidatePageLayoutMetrics& {
    if (layout) return *layout;
    ownedLayout = BuildCandidatePageLayout();
    return ownedLayout;
  }();

  const UINT totalPages = std::max(1u, static_cast<UINT>(resolvedLayout.pageStarts.size()));
  m_context.candidates.currentPage = std::min(m_candidateView.candPage, totalPages - 1);
  m_context.candidates.totalPages = totalPages;
  m_context.candidates.highlighted =
      std::min(m_candidateView.candSel, static_cast<UINT>(m_candidateView.candidates.size() - 1));
  m_context.candidates.isLastPage = m_context.candidates.currentPage + 1 >= totalPages;
}

void CSrfTip::RebuildContextModel() {
  m_context.Clear();

  if (!m_compositionState.reading.empty()) {
    m_context.preedit.str = m_doublePinyin ? CandidateBarMainTitle() : BuildCompositionDisplay();
    SrfTextAttribute attr = {};
    attr.range.start = 0;
    attr.range.end = m_context.preedit.str.size();
    attr.range.cursor =
        static_cast<int>(std::min(m_compositionState.readingCursor, m_context.preedit.str.size()));
    attr.type = SrfTextAttributeType::Highlighted;
    m_context.preedit.attributes.push_back(attr);
  }

  if (!m_candidateView.candidates.empty() && !ShouldSuppressCandidatesForPrivacy()) {
    // 缓存一次布局指标，避免 CandidatePageCount/CandidateIndexInPage 在循环内反复构建布局。
    const CandidatePageLayoutMetrics layout = BuildCandidatePageLayout();
    SyncCandidateContextState(&layout);

    size_t pageIdx = 0;
    size_t nextStartIdx = layout.pageStarts.size() >= 2 ? static_cast<size_t>(layout.pageStarts[1])
                                                        : static_cast<size_t>(-1);

    for (size_t i = 0; i < m_candidateView.candidates.size(); ++i) {
      if (nextStartIdx != static_cast<size_t>(-1) && i == nextStartIdx) {
        ++pageIdx;
        nextStartIdx = (pageIdx + 1 < layout.pageStarts.size())
                           ? static_cast<size_t>(layout.pageStarts[pageIdx + 1])
                           : static_cast<size_t>(-1);
      }
      const UINT indexInPage =
          static_cast<UINT>(i - static_cast<size_t>(layout.pageStarts[pageIdx]));

      const CandidateMetaParts* metaPtr = i < m_candidateView.VisibleMetadata().size()
                                              ? &m_candidateView.candidateMeta[i]
                                              : nullptr;
      const CandidateMetaParts emptyMeta;
      const CandidateMetaParts& meta = metaPtr ? *metaPtr : emptyMeta;

      SrfText item = {};
      item.str = meta.display.empty() ? m_candidateView.candidates[i] : meta.display;
      PrefixCandidateDisplayText(&item.str, meta, m_uiStyle);
      m_context.candidates.items.push_back(std::move(item));

      SrfText label = {};
      label.str = std::to_wstring(indexInPage + 1);
      m_context.candidates.labels.push_back(std::move(label));

      SrfText comment = {};
      std::wstring cmt;
      if (meta.clipboardQuick) {
        auto appendClipboardDetail = [&](const std::wstring& detail) {
          if (detail.empty()) return;
          if (!cmt.empty()) cmt += L" \u00b7 ";
          cmt += detail;
        };
        appendClipboardDetail(meta.clipboardSource);
        appendClipboardDetail(meta.clipboardTime);
        if (!meta.clipboardType.empty()) {
          cmt.push_back(L'\t');
          cmt += meta.clipboardType;
        }
      } else if (m_uiStyle.showCorrectedReading && meta.correctionCandidate &&
                 !meta.correctedReading.empty()) {
        AppendCommentPart(&cmt, meta.correctedReading);
      } else if (m_uiStyle.showCandidateReading && !m_compositionState.reading.empty()) {
        AppendCommentPart(&cmt, meta.doubleReading.empty() || m_config.input.doubleDisplay == L"raw"
                                    ? m_compositionState.reading : meta.doubleReading);
      }
      if (!meta.clipboardQuick && m_uiStyle.showCandidateSource) {
        AppendCommentPart(&cmt, CandidateSourceComment(meta));
      }
      if (!meta.annotation.empty()) {
        AppendCommentPart(&cmt, meta.annotation);
      }
      if (m_uiStyle.showCandidateScore && !meta.score.empty()) {
        AppendCommentPart(&cmt, meta.score);
      }
      comment.str = std::move(cmt);
      m_context.candidates.comments.push_back(std::move(comment));
    }
  }

  SyncStatusModel();
}

std::wstring CSrfTip::FocusedProcessName() {
  HWND hwnd = ResolveContextWindow(m_pFocusContext);
  if (!hwnd) {
    m_cachedFocusedHwnd = nullptr;
    m_cachedFocusedProcessId = 0;
    m_cachedFocusedProcessName.clear();
    return {};
  }

  DWORD processId = 0;
  GetWindowThreadProcessId(hwnd, &processId);
  if (processId == 0) {
    m_cachedFocusedHwnd = hwnd;
    m_cachedFocusedProcessId = 0;
    m_cachedFocusedProcessName.clear();
    return {};
  }
  if (hwnd == m_cachedFocusedHwnd && processId == m_cachedFocusedProcessId) {
    return m_cachedFocusedProcessName;
  }

  const std::wstring processName = ProcessNameForWindow(hwnd, &processId);

  m_cachedFocusedHwnd = hwnd;
  m_cachedFocusedProcessId = processId;
  m_cachedFocusedProcessName = processName;
  return processName;
}

SrfFocusSnapshot CSrfTip::CaptureFocusSnapshot(ITfContext* context) const {
  ITfContext* resolvedContext =
      context ? context
              : (m_compositionState.pCompositionContext ? m_compositionState.pCompositionContext
                                                        : m_pFocusContext);
  SrfFocusSnapshot snapshot = {};
  snapshot.contextCookie = reinterpret_cast<uintptr_t>(resolvedContext);
  snapshot.hwnd = resolvedContext ? ResolveContextWindow(resolvedContext) : GetForegroundWindow();
  if (snapshot.hwnd) {
    HWND root = RootWindowForPlacement(snapshot.hwnd);
    if (root) snapshot.hwnd = root;
    (void)GetWindowThreadProcessId(snapshot.hwnd, &snapshot.processId);
  }
  snapshot.processName = m_activeAppName;
  snapshot.generation = m_focusGeneration;
  snapshot.inputSession = m_inputSession.Capture();
  return snapshot;
}

bool CSrfTip::FocusSnapshotMatches(const SrfFocusSnapshot& snapshot) const {
  if (snapshot.generation != m_focusGeneration || !m_inputSession.Matches(snapshot.inputSession))
    return false;

  const SrfFocusSnapshot current = CaptureFocusSnapshot(m_compositionState.pCompositionContext
                                                            ? m_compositionState.pCompositionContext
                                                            : m_pFocusContext);
  if (snapshot.contextCookie != 0 && current.contextCookie != 0 &&
      snapshot.contextCookie != current.contextCookie) {
    return false;
  }
  if (snapshot.hwnd && current.hwnd && snapshot.hwnd != current.hwnd) return false;
  if (snapshot.processId != 0 && current.processId != 0 &&
      snapshot.processId != current.processId) {
    return false;
  }
  if (!snapshot.processName.empty() && !current.processName.empty() &&
      !WildcardMatchNoCase(snapshot.processName, current.processName)) {
    return false;
  }
  return true;
}

std::wstring CSrfTip::FormatFocusSnapshotForLog(const SrfFocusSnapshot& snapshot) const {
  std::wstring line = L"{gen=";
  line += std::to_wstring(snapshot.generation);
  line += L",ctx=";
  line += FormatPointerForLog(reinterpret_cast<const void*>(snapshot.contextCookie));
  line += L",hwnd=";
  line += FormatPointerForLog(snapshot.hwnd);
  line += L",pid=";
  line += std::to_wstring(snapshot.processId);
  line += L",app=";
  line += SanitizeDiagnosticValue(snapshot.processName);
  line += L"}";
  return line;
}

void CSrfTip::ShowNotification(SrfNotificationKind kind, const std::wstring& text) {
  RefreshCompatibilityState();
  if (IsGameHotkeyPassthroughActive() || m_fullscreenCompatActive) {
    SrfTsfDiagnosticLog(L"notification.skip", L"game-compatibility-active");
    return;
  }
  if (ShouldHideUiForCompatibility()) {
    SrfTsfDiagnosticLog(L"notification.skip", L"compatibility policy hides UI");
    return;
  }
  const RECT* anchor = m_anchor.hasLastCandidateRect ? &m_anchor.lastCandidateRect : nullptr;
  std::wstring line = L"anchor=";
  line += anchor ? FormatRectForLog(*anchor) : L"(none)";
  line += L", text=";
  line += ShortenForLog(text, 96);
  SrfTsfDiagnosticLog(L"notification.show", line.c_str());
  SrfNotificationTone tone = SrfNotificationTone::Default;
  if (kind == SrfNotificationKind::Ime) {
    if (text.find(L"\u82f1\u6587") != std::wstring::npos) {
      tone = SrfNotificationTone::English;
    } else if (text.find(L"\u4e2d\u6587") != std::wstring::npos) {
      tone = SrfNotificationTone::Chinese;
    }
  }
  m_notificationWindow.Show(text, anchor, m_config.showNotificationsTimeMs, tone);
}

void CSrfTip::MaybeNotifyEngineHealth() {
  if (m_compositionState.reading.empty()) return;
  if (!m_candidateView.candidates.empty()) return;

  const SrfEngineState engineState = SrfTip_GetEngineState();
  if (engineState == SrfEngineState::Ready) {
    SrfTsfDiagnosticLog(L"engine-health.skip", L"engine is ready");
    m_engineHealthNotifiedThisComposition = false;
    return;
  }

  m_engineHealthNotifiedThisComposition = true;
  std::wstring line = L"state=";
  line += EngineStateName(engineState);
  const std::wstring failure = SrfTip_GetEngineFailureDetail();
  if (!failure.empty()) {
    line += L", failure=";
    line += ShortenForLog(failure, 96);
  }
  line += L", ui=tray";
  SrfTsfDiagnosticLog(L"engine-health.silent", line.c_str());
}

void CSrfTip::MoveReadingCaretBySyllable(bool forward) {
  std::array<uint32_t, 48> bounds{};
  size_t n = 0;
  if (m_doublePinyin && m_candidateView.candidatesReading == m_compositionState.reading &&
      m_candidateView.candSel < m_candidateView.candidateMeta.size()) {
    const auto& widths = m_candidateView.candidateMeta[m_candidateView.candSel].doubleWidths;
    if (!widths.empty()) {
      bounds[n++] = 0;
      for (wchar_t width : widths) {
        if (width < L'1' || width > L'9' || n == bounds.size()) break;
        bounds[n] = bounds[n - 1] + static_cast<uint32_t>(width - L'0');
        ++n;
      }
      if (bounds[n - 1] != m_compositionState.reading.size()) n = 0;
    }
  }
  if (n == 0) {
    n = SrfTip_SyllableBoundaryOffsetsUtf16(m_compositionState.reading.c_str(),
                                             m_compositionState.reading.size(),
                                             bounds.data(), bounds.size());
  }
  const uint32_t cur = static_cast<uint32_t>(m_compositionState.readingCursor);
  if (n < 2) {
    if (forward) {
      if (m_compositionState.readingCursor < m_compositionState.reading.size())
        ++m_compositionState.readingCursor;
    } else if (m_compositionState.readingCursor > 0) {
      --m_compositionState.readingCursor;
    }
    return;
  }
  if (forward) {
    for (size_t i = 0; i < n; ++i) {
      if (bounds[i] > cur) {
        m_compositionState.readingCursor = static_cast<size_t>(bounds[i]);
        return;
      }
    }
  } else {
    size_t i = n;
    while (i > 0) {
      --i;
      if (bounds[i] < cur) {
        m_compositionState.readingCursor = static_cast<size_t>(bounds[i]);
        return;
      }
    }
  }
}

bool CSrfTip::CanRememberAppMode() const {
  if (!m_config.rememberAppMode || m_config.globalAscii || m_activeAppName.empty() ||
      m_sensitiveInputActive || ShouldSuppressLearningForPrivacy() ||
      IsGameHotkeyPassthroughActive() || m_pureGameMode || m_manualCompatibilityBypass ||
      m_manualAsciiModeActive || m_activeAppName.find_first_of(L"\\/") != std::wstring::npos)
    return false;
  const auto* app = FindAppOptions(m_config, m_activeAppName);
  return !app || !app->hasAsciiMode;
}

bool CSrfTip::RememberedImeOpen() const {
  const std::wstring path = std::wstring(kStateRegPath) + L"\\AppModes";
  DWORD value = 0, bytes = sizeof(value);
  if (RegGetValueW(HKEY_CURRENT_USER, path.c_str(), m_activeAppName.c_str(),
                   RRF_RT_REG_DWORD, nullptr, &value, &bytes) == ERROR_SUCCESS && value <= 1)
    return value != 0;
  return !m_config.input.defaultAscii;
}

bool CSrfTip::LoadGlobalAsciiState() const {
  bool asciiMode = false;
  return TryLoadGlobalAsciiState(&asciiMode) && asciiMode;
}

bool CSrfTip::TryLoadGlobalAsciiState(bool* asciiMode) const {
  if (!asciiMode) return false;
  DWORD value = 0;
  DWORD cb = sizeof(value);
  const LONG status = RegGetValueW(HKEY_CURRENT_USER, kStateRegPath, kStateAsciiValue,
                                   RRF_RT_REG_DWORD, nullptr, &value, &cb);
  if (status != ERROR_SUCCESS) return false;
  *asciiMode = value != 0;
  return true;
}

void CSrfTip::SaveGlobalAsciiState(bool asciiMode) const {
  HKEY key = nullptr;
  if (RegCreateKeyExW(HKEY_CURRENT_USER, kStateRegPath, 0, nullptr, 0, KEY_WRITE, nullptr, &key,
                      nullptr) != ERROR_SUCCESS) {
    return;
  }

  const DWORD value = asciiMode ? 1u : 0u;
  const bool wrote =
      RegSetValueExW(key, kStateAsciiValue, 0, REG_DWORD, reinterpret_cast<const BYTE*>(&value),
                     sizeof(value)) == ERROR_SUCCESS;
  RegCloseKey(key);
  if (wrote) NotifyTrayAsciiStateChanged(asciiMode);
}

void CSrfTip::ApplyGlobalAsciiStateFromRegistry() {
  if (m_gameChat.chatActive || (m_config.rememberAppMode && !m_config.globalAscii)) return;
  const SrfAppOptions* options = FindAppOptions(m_config, CompatibilityAppName());
  if (options && options->hasAsciiMode) return;

  bool asciiMode = false;
  if (!TryLoadGlobalAsciiState(&asciiMode)) return;
  const bool nextImeOpen = !asciiMode;
  if (nextImeOpen == m_imeOpen) return;
  if (!nextImeOpen) EndInputSession(L"global-english-mode");

  m_imeOpen = nextImeOpen;
  ApplyDefaultPunctuationForImeMode();
  SyncCompartmentState();
  SyncStatusModel();
  UpdatePreservedKeysForHotkeyScope();
  RebuildContextModel();
  RedrawCandidateUi();
}
