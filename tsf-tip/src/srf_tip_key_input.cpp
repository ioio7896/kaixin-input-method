#include <fstream>
#include <algorithm>
#include "srf_tip_detail.h"

using namespace srf_tip_detail;

#include "kaixin_tip_ffi.h"
#include "wintranslator_protocol.h"

namespace {

static_assert(sizeof(wchar_t) == sizeof(uint16_t), "Windows UTF-16 wchar_t expected");

void AssignUtf16Sink(void* ctx, const uint16_t* data, size_t len) {
  if (!ctx) return;
  auto* out = static_cast<std::wstring*>(ctx);
  if (data && len > 0) {
    out->assign(reinterpret_cast<const wchar_t*>(data), len);
  } else {
    out->clear();
  }
}

void AssignStringBytesSink(void* ctx, const uint8_t* data, size_t len) {
  if (!ctx) return;
  auto* out = static_cast<std::string*>(ctx);
  if (data && len > 0) {
    out->assign(reinterpret_cast<const char*>(data), len);
  } else {
    out->clear();
  }
}

std::wstring ReadLocalIniValue(const std::filesystem::path& iniPath, const wchar_t* section,
                               const wchar_t* key, const wchar_t* fallback) {
  const std::wstring rawPath = iniPath.wstring();
  std::wstring value;
  if (!rawPath.empty() && section && key &&
      kx_tip_ini_read_value_from_file(reinterpret_cast<const uint16_t*>(rawPath.data()),
                                      rawPath.size(), reinterpret_cast<const uint16_t*>(section),
                                      wcslen(section), reinterpret_cast<const uint16_t*>(key),
                                      wcslen(key), AssignUtf16Sink, &value)) {
    return value;
  }
  return fallback ? std::wstring(fallback) : std::wstring();
}

class SrfScopedPerfTimer {
 public:
  explicit SrfScopedPerfTimer(const wchar_t* stage) : m_stage(stage), m_start(GetTickCount64()) {}
  ~SrfScopedPerfTimer() { DebugLogPerfMs(m_stage, m_start); }

 private:
  const wchar_t* m_stage = nullptr;
  ULONGLONG m_start = 0;
};

}  // namespace

namespace srf_tip_detail {

bool IsShiftedDirectSymbolText(const std::wstring& text) {
  if (text.size() != 1) return false;
  const wchar_t ch = text[0];
  if (ch == L' ') return false;
  if ((ch >= L'0' && ch <= L'9') || (ch >= L'a' && ch <= L'z') || (ch >= L'A' && ch <= L'Z')) {
    return false;
  }
  return IsDirectInsertPreferredChar(ch);
}

std::atomic<unsigned long long> g_candidateTranslationRequestCounter{1};

bool IsContinuousTranslateFlagPresent() {
  static std::atomic<ULONGLONG> lastCheckedTick{0};
  static std::atomic<bool> cachedEnabled{false};
  const ULONGLONG now = GetTickCount64();
  const ULONGLONG prev = lastCheckedTick.load(std::memory_order_relaxed);
  if (prev != 0 && now - prev < 500) {
    return cachedEnabled.load(std::memory_order_relaxed);
  }
  wchar_t localRoot[MAX_PATH] = {};
  bool enabled = false;
  if (GetEnvironmentVariableW(L"LOCALAPPDATA", localRoot, MAX_PATH)) {
    const auto flag = std::filesystem::path(localRoot) / L"kaixin" / L"translate_continuous.flag";
    const DWORD attrs = GetFileAttributesW(flag.c_str());
    enabled = attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0;
  }
  cachedEnabled.store(enabled, std::memory_order_relaxed);
  lastCheckedTick.store(now, std::memory_order_relaxed);
  return enabled;
}

bool IsTranslatorLikelyAvailable() {
  if (WaitNamedPipeW(wintranslator_protocol::kHyMtRequestPipe, 0) != 0 ||
      WaitNamedPipeW(wintranslator_protocol::kRequestPipe, 0) != 0) {
    return true;
  }
  wchar_t envBuf[MAX_PATH] = {};
  if (GetEnvironmentVariableW(L"HYMT_TRANSLATOR_EXE", envBuf, MAX_PATH) &&
      GetFileAttributesW(envBuf) != INVALID_FILE_ATTRIBUTES) {
    return true;
  }
  if (GetEnvironmentVariableW(L"WINTRANSLATOR_EXE", envBuf, MAX_PATH) &&
      GetFileAttributesW(envBuf) != INVALID_FILE_ATTRIBUTES) {
    return true;
  }
  wchar_t localRoot[MAX_PATH] = {};
  if (GetEnvironmentVariableW(L"LOCALAPPDATA", localRoot, MAX_PATH)) {
    const auto ini = std::filesystem::path(localRoot) / L"kaixin" / L"kaixin.ini";
    const std::wstring configured = ReadLocalIniValue(ini, L"tools", L"wintranslator_path", L"");
    if (!configured.empty() && GetFileAttributesW(configured.c_str()) != INVALID_FILE_ATTRIBUTES) {
      return true;
    }
    const auto defaultHyMt =
        std::filesystem::path(localRoot) / L"Programs" / L"Hy-MT2" / L"hy-mt2-desktop.exe";
    if (GetFileAttributesW(defaultHyMt.c_str()) != INVALID_FILE_ATTRIBUTES) return true;
    const auto defaultWinTr =
        std::filesystem::path(localRoot) / L"Programs" / L"WinTranslator" / L"WinTranslator.exe";
    if (GetFileAttributesW(defaultWinTr.c_str()) != INVALID_FILE_ATTRIBUTES) return true;
  }
  const wchar_t* regPath =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\hy-mt2-desktop.exe";
  for (HKEY hive : {HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE}) {
    wchar_t regVal[MAX_PATH] = {};
    DWORD regSize = sizeof(regVal);
    if (RegGetValueW(hive, regPath, nullptr, RRF_RT_REG_SZ, nullptr, regVal, &regSize) ==
            ERROR_SUCCESS &&
        regVal[0] != L'\0' && GetFileAttributesW(regVal) != INVALID_FILE_ATTRIBUTES) {
      return true;
    }
  }
  return false;
}

bool TryHandoffToRunningPreview(const std::string& request) {
  constexpr wchar_t kPreviewPipe[] = LR"(\\.\pipe\Kaixin.TranslationPreview.Control)";
  if (WaitNamedPipeW(kPreviewPipe, 80) == 0) return false;
  HANDLE pipe = CreateFileW(kPreviewPipe, GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
  if (pipe == INVALID_HANDLE_VALUE) return false;
  DWORD written = 0;
  const BOOL ok =
      WriteFile(pipe, request.data(), static_cast<DWORD>(request.size()), &written, nullptr);
  CloseHandle(pipe);
  return ok != 0 && written == request.size();
}

bool LaunchCandidateTranslation(const std::wstring& text, HWND targetHwnd, uint64_t focusGeneration,
                                const RECT* caretRect, const wchar_t* targetOverride,
                                const wchar_t* originOverride, bool ephemeral,
                                bool allowClipboardFallback) {
  if (!targetHwnd) return false;
  if (text.empty() && !allowClipboardFallback) return false;
  if (!IsTranslatorLikelyAvailable()) return false;

  const auto executable = FindTrayHelper(
      ModuleDirFromAddress(reinterpret_cast<const void*>(&LaunchCandidateTranslation)));
  if (executable.empty()) return false;

  DWORD targetProcessId = 0;
  GetWindowThreadProcessId(targetHwnd, &targetProcessId);
  const unsigned long long counter =
      g_candidateTranslationRequestCounter.fetch_add(1, std::memory_order_relaxed);
  const std::wstring requestId = std::to_wstring(GetCurrentProcessId()) + L"-" +
                                 std::to_wstring(GetTickCount64()) + L"-" +
                                 std::to_wstring(counter);
  std::wstring target = L"auto-opposite", resultAction = L"show";
  wchar_t localRoot[MAX_PATH] = {};
  if (GetEnvironmentVariableW(L"LOCALAPPDATA", localRoot, MAX_PATH)) {
    const auto ini = std::filesystem::path(localRoot) / L"kaixin" / L"kaixin.ini";
    target = ReadLocalIniValue(ini, L"tools", L"translate_target_language", L"auto-opposite");
    resultAction = ReadLocalIniValue(ini, L"tools", L"translate_result_action", L"show");
  }
  if (targetOverride && targetOverride[0] != L'\0') {
    target = targetOverride;
  }
  std::wstring effectiveText = text;
  if (effectiveText.empty()) {
    // Allow `vv tr` with no argument to translate current clipboard text safely.
    if (OpenClipboard(nullptr)) {
      HANDLE clip = GetClipboardData(CF_UNICODETEXT);
      if (clip) {
        if (const wchar_t* ptr = static_cast<const wchar_t*>(GlobalLock(clip))) {
          effectiveText = ptr;
          GlobalUnlock(clip);
        }
      }
      CloseClipboard();
    }
    if (effectiveText.empty()) return false;
  }
  const std::wstring origin =
      (originOverride && originOverride[0] != L'\0') ? originOverride : L"kaixin-ime-candidate";
  KxTranslationRequestParams params = {};
  params.request_id = reinterpret_cast<const uint16_t*>(requestId.data());
  params.request_id_len = requestId.size();
  params.text = reinterpret_cast<const uint16_t*>(effectiveText.data());
  params.text_len = effectiveText.size();
  params.target = reinterpret_cast<const uint16_t*>(target.data());
  params.target_len = target.size();
  params.origin = reinterpret_cast<const uint16_t*>(origin.data());
  params.origin_len = origin.size();
  params.result_action = reinterpret_cast<const uint16_t*>(resultAction.data());
  params.result_action_len = resultAction.size();
  params.target_hwnd = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(targetHwnd));
  params.target_process_id = static_cast<uint32_t>(targetProcessId);
  params.focus_generation = focusGeneration;
  params.ephemeral = ephemeral;
  if (caretRect && (caretRect->left != 0 || caretRect->bottom != 0)) {
    params.has_caret_rect = true;
    params.caret_left = static_cast<int32_t>(caretRect->left);
    params.caret_top = static_cast<int32_t>(caretRect->top);
    params.caret_right = static_cast<int32_t>(caretRect->right);
    params.caret_bottom = static_cast<int32_t>(caretRect->bottom);
  }
  std::string request;
  if (!kx_tip_build_translation_request_json(&params, AssignStringBytesSink, &request)) {
    return false;
  }
  if (request.empty()) return false;
  if (request.back() != '\n') {
    if (request.size() + 1 > wintranslator_protocol::kMaximumRequestBytes) return false;
    request.push_back('\n');
  } else if (request.size() > wintranslator_protocol::kMaximumRequestBytes) {
    return false;
  }

  try {
    return StartDetachedBackgroundWorker([request = std::move(request), executable]() {
      if (TryHandoffToRunningPreview(request)) return;
      SECURITY_ATTRIBUTES security{sizeof(SECURITY_ATTRIBUTES), nullptr, TRUE};
      HANDLE reader = nullptr, writer = nullptr;
      if (!CreatePipe(&reader, &writer, &security, 0)) return;
      SetHandleInformation(writer, HANDLE_FLAG_INHERIT, 0);
      STARTUPINFOEXW startup{};
      startup.StartupInfo.cb = sizeof(startup);
      startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
      startup.StartupInfo.hStdInput = reader;
      SIZE_T bytes = 0;
      InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes);
      std::vector<unsigned char> attributes(bytes);
      startup.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(attributes.data());
      if (!InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &bytes)) {
        CloseHandle(reader);
        CloseHandle(writer);
        return;
      }
      if (!UpdateProcThreadAttribute(startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                                     &reader, sizeof(reader), nullptr, nullptr)) {
        DeleteProcThreadAttributeList(startup.lpAttributeList);
        CloseHandle(reader);
        CloseHandle(writer);
        return;
      }
      std::wstring command = L"\"" + executable.wstring() + L"\" --tool=tray --translation-preview";
      PROCESS_INFORMATION process{};
      const BOOL launched =
          CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, TRUE,
                         CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT, nullptr,
                         executable.parent_path().c_str(), &startup.StartupInfo, &process);
      DeleteProcThreadAttributeList(startup.lpAttributeList);
      CloseHandle(reader);
      if (launched) {
        DWORD written = 0;
        WriteFile(writer, request.data(), static_cast<DWORD>(request.size()), &written, nullptr);
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
      }
      CloseHandle(writer);
    });
  } catch (...) {
    return false;
  }
}

}  // namespace srf_tip_detail

namespace {
struct InlineOptions {
  DWORD delay = 0;
  UINT key = VK_TAB;
};
// Publish delay and shortcut together, across all TSF threads in this process.
std::atomic<InlineOptions> inlineSnapshot{InlineOptions{}};
std::atomic<ULONGLONG> nextInlineRefresh{0};

InlineOptions ReadInlineOptions() {
  InlineOptions prefs;
  wchar_t root[MAX_PATH] = {};
  const auto len = GetEnvironmentVariableW(L"LOCALAPPDATA", root, MAX_PATH);
  if (len && len < MAX_PATH) {
    std::ifstream file(std::filesystem::path(root) / L"kaixin" / L"translate_inline.flag");
    DWORD delay;
    std::string key;
    if (file >> delay >> key) {
      prefs.delay = std::clamp<DWORD>(delay, 100, 1000);
      prefs.key = key == "F8" ? VK_F8 : VK_TAB;
    }
  }
  return prefs;
}

void CALLBACK RefreshInlineOptions(PTP_CALLBACK_INSTANCE instance, void* context) noexcept {
  FreeLibraryWhenCallbackReturns(instance, static_cast<HMODULE>(context));
  try {
    inlineSnapshot.store(ReadInlineOptions());
  } catch (...) {
    // Retain the previous snapshot on exceptions. Never unwind into the host.
  }
  nextInlineRefresh.store(GetTickCount64() + 500);
}

InlineOptions CurrentInlineOptions() {
  auto next = nextInlineRefresh.load();
  const auto now = GetTickCount64();
  if (now >= next && nextInlineRefresh.compare_exchange_strong(next, ~0ULL)) {
    // Pin the DLL until the callback has returned, including during TSF teardown.
    HMODULE module = nullptr;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                            reinterpret_cast<LPCWSTR>(&RefreshInlineOptions), &module)) {
      nextInlineRefresh.store(now + 500);
    } else if (!TrySubmitThreadpoolCallback(RefreshInlineOptions, module, nullptr)) {
      FreeLibrary(module);
      nextInlineRefresh.store(now + 500);
    }
  }
  return inlineSnapshot.load();
}
}
struct CSrfTip::InlineJob {
  void* token = kx_inline_new();
  ~InlineJob() { kx_inline_free(token); }
  std::wstring source, result, language;
  HWND target = nullptr;
  uint64_t generation = 0;
  ULONGLONG due = 0;
  bool started = false;
  std::atomic<bool> done{false};
};

void CSrfTip::CancelInline() {
  if (m_inline) kx_inline_cancel(m_inline->token);
  m_inline.reset();
}

std::wstring CSrfTip::InlineCaption() {
  const auto prefs = CurrentInlineOptions();
  const auto index = m_candidateView.candSel;
  HWND target = GetForegroundWindow();
  DWORD pid = 0;
  if (!prefs.delay || !target || !GetWindowThreadProcessId(target, &pid) ||
      pid != GetCurrentProcessId() || m_sensitiveInputActive || m_config.privacy.enabled ||
      m_gameChat.chatActive || m_compositionState.reading.empty() ||
      m_compositionState.reading.starts_with(L"vv") ||
      m_candidateView.candidatesReading != m_compositionState.reading ||
      index >= m_candidateView.candidates.size() || !CandidateViewInteractive() ||
      (index < m_candidateView.candidateMeta.size() &&
       (m_candidateView.candidateMeta[index].clipboardQuick ||
        m_candidateView.candidateMeta[index].prefixPlaceholder))) {
    CancelInline();
    return {};
  }
  const auto& src = m_candidateView.candidates[index];
  if (src.empty() || src.size() > 256 || src.find(L"://") != std::wstring::npos) {
    CancelInline();
    return {};
  }
  const auto now = GetTickCount64();
  if (!m_inline || m_inline->source != src || m_inline->target != target ||
      m_inline->generation != m_compositionGeneration || m_inline->language != m_inlineLanguage) {
    CancelInline();
    m_inline = std::make_shared<InlineJob>();
    m_inline->source = src;
    m_inline->target = target;
    m_inline->generation = m_compositionGeneration;
    m_inline->language = m_inlineLanguage;
    m_inline->due = now + prefs.delay;
  }
  auto job = m_inline;
  if (!job->started && now >= job->due) {
    job->started = true;
    if (!StartDetachedBackgroundWorker([job]() {
          kx_inline_translate(job->token, reinterpret_cast<const uint16_t*>(job->source.data()),
                              job->source.size(), reinterpret_cast<intptr_t>(job->target),
                              reinterpret_cast<const uint16_t*>(job->language.data()),
                              job->language.size(), AssignUtf16Sink, &job->result);
          job->done.store(true);
        })) job->done.store(true);
  }
  if (!job->done.load()) {
    ScheduleCandidateUiRedraw(job->started ? 32 : static_cast<DWORD>(job->due - now));
    return L"翻译中…";
  }
  if (job->result.empty()) return L"翻译不可用 · Ctrl+Shift+Enter 重试";
  auto display = job->result.substr(0, 64);
  if (!display.empty() && IS_HIGH_SURROGATE(display.back())) display.pop_back();
  if (display.size() < job->result.size()) display += L"…";
  for (auto& c : display) if (c < 32) c = L' ';
  return display + (prefs.key == VK_F8 ? L"  [F8]" : L"  [Tab]");
}

void CSrfTip::CommitReadingAndToggleImeOpen(ITfContext* /*pic*/) {
  if (m_imeOpen && !m_compositionState.reading.empty()) {
    const HRESULT hrCommit = RequestCommitReadingText(true);
    if (SUCCEEDED(hrCommit)) return;
  }
  ToggleImeOpen();
}

void CSrfTip::HandleObservedShiftTap(ITfContext* pic, UINT side) {
  RefreshKeyHotPathState();
  if (m_pureGameMode) return;
  const bool gameActive = IsGameHotkeyPassthroughActive();
  const SrfGameInputMode gameMode = EffectiveGameInputMode();
  const auto shiftMode = gameActive ? EffectiveGameShiftMode(side) : SrfGameShiftMode::Chat;
  if (gameActive && (shiftMode == SrfGameShiftMode::Off || m_sensitiveInputActive ||
                     m_config.privacy.enabled || !m_compatibilityHwnd ||
                     GetAncestor(GetForegroundWindow(), GA_ROOT) != m_compatibilityHwnd)) return;
  const bool manualShift = shiftMode == SrfGameShiftMode::Manual;
  const bool forceAsciiNonGame =
      !gameActive && (ShouldForceAsciiForCompatibility() || m_status.disabled);
  const SrfShiftTapAction action =
      SrfResolveShiftTapAction(m_config.input.shiftTapHotkeyEnabled, m_pureGameMode, gameActive,
                               gameMode, m_gameChat.chatActive, manualShift,
                               forceAsciiNonGame, ShouldHandleImeHotkeys());
  if (action == SrfShiftTapAction::None || !EnsureEngineInputReady()) return;

  if (action == SrfShiftTapAction::ToggleGameChat) {
    m_gameChat.autoGameChatDismissedFocus = m_gameChat.autoGameChatFocus;
    m_gameChat.autoGameChatFocus = nullptr;
    m_gameChat.chatSource = SrfGameTextSource::Manual;
    m_gameChat.dismissedIdentity = 0;
    SetGameChatActive(true);
    SrfTsfDiagnosticLog(L"game-chat.shift-toggle", L"action=open");
    return;
  }

  if (gameActive && m_gameChat.chatActive && manualShift &&
      m_gameChat.chatSource == SrfGameTextSource::Manual && !m_gameChat.editableVerified) {
    SetGameChatActive(false);
    return;
  }

  CommitReadingAndToggleImeOpen(pic);
}

bool CSrfTip::WouldEatKey(UINT vk) {
  SrfScopedPerfTimer perf(L"Key/WouldEat");
  RefreshKeyHotPathState();
  if (m_pureGameMode) return false;
  const bool gameCompatibilityActive = IsGameHotkeyPassthroughActive();
  if (gameCompatibilityActive) {
    // All physical Shift edges stay with the host, even without a trace sink.
    if (IsVkShift(vk) || (GetKeyState(VK_LWIN) & 0x8000) || (GetKeyState(VK_RWIN) & 0x8000))
      return false;
    if (ShouldHandleGameChatHotkey() && IsConfiguredHotkey(vk, m_config.input.gameModeHotkey))
      return EnsureEngineInputReady();
    if (ShouldForceAsciiForCompatibility()) return false;
    if (m_config.compatibility.gameBlockImeHotkeys &&
        (HasCtrlOrAltDown() || vk == VK_TAB || (vk >= VK_F1 && vk <= VK_F24))) return false;
    if (m_config.compatibility.gameBlockToolHotkeys && vk == VK_RETURN &&
        (GetKeyState(VK_CONTROL) & 0x8000) && (GetKeyState(VK_SHIFT) & 0x8000)) return false;
    if (m_compositionState.reading.empty() && vk == VK_SPACE &&
        (!m_pKeySink || !m_pKeySink->m_pendingKeyEdits.Pending())) return false;
  }
  if (!EnsureEngineInputReady()) return false;
  const bool allowImeHotkeys = ShouldHandleImeHotkeys();
  if (allowImeHotkeys && (IsConfiguredHotkey(vk, m_config.input.traditionalHotkey) ||
                          IsConfiguredHotkey(vk, m_config.input.gameModeHotkey) ||
                          IsConfiguredHotkey(vk, m_config.input.temporaryAsciiHotkey))) {
    return true;
  }
  if (ShouldForceAsciiForCompatibility()) return false;
  if (m_status.disabled) return false;
  if (CanReselect(vk)) return true;

  if (gameCompatibilityActive && m_gameChat.chatActive && m_pKeySink &&
      m_pKeySink->m_pendingKeyEdits.Pending() && (vk == VK_RETURN || vk == VK_ESCAPE))
    return true;

  // Transparent Shift-tap observation: when ITfKeyTraceEventSink is active,
  // never eat physical Shift so games (sprint/crouch/Steam overlay) and
  // desktop apps always receive authentic Shift edges while Shift-tap still
  // toggles Chinese/English cleanly on release.
  if (IsVkShift(vk)) {
    if (m_pKeySink && m_pKeySink->m_traceAvailable) {
      m_shiftTapActive = false;
      m_shiftTapUsedWithOtherKey = false;
      return false;
    }
    return allowImeHotkeys && m_config.input.shiftTapHotkeyEnabled;
  }

  // Fallback path only when key trace is unavailable and Shift was eaten.
  if ((!m_pKeySink || !m_pKeySink->m_traceAvailable) && allowImeHotkeys &&
      m_config.input.shiftTapHotkeyEnabled && m_shiftTapActive) {
    m_shiftTapUsedWithOtherKey = true;
    if (HasCtrlOrAltDown()) return false;
    if (m_compositionState.reading.empty()) return m_imeOpen && ShouldHandleDirectKey(vk);
    return true;
  }

  if (!m_compositionState.reading.empty()) {
    const bool translateCandidate = vk == VK_RETURN && (GetKeyState(VK_CONTROL) & 0x8000) != 0 &&
                                    (GetKeyState(VK_SHIFT) & 0x8000) != 0 &&
                                    (GetKeyState(VK_MENU) & 0x8000) == 0;
    if (translateCandidate) return true;
    const auto prefs = CurrentInlineOptions();
    if (!gameCompatibilityActive && prefs.delay && ((vk == prefs.key && !(GetKeyState(VK_MENU) & 0x8000)) ||
        (vk >= '1' && vk <= '5' && (GetKeyState(VK_MENU) & 0x8000) && !(GetKeyState(VK_CONTROL) & 0x8000)))) return true;
    return kx_composition_key(vk, (GetKeyState(VK_CONTROL) & 0x8000) != 0,
                              (GetKeyState(VK_MENU) & 0x8000) != 0);
  }

  if (vk == VK_BACK) return false;
  if (!m_imeOpen) return false;
  // 右侧小键盘数字/符号在中文模式下也应像普通直输键一样交给宿主应用。
  // 若由 TSF 接管再插入，部分宿主会短暂渲染成带下划线的预编辑文本。
  if (IsNumpadPrintableVk(vk)) return false;
  return ShouldHandleDirectKey(vk);
}

HRESULT CSrfTip::ProcessKey(TfEditCookie ec, ITfContext* pic, UINT vk, LPARAM lParam,
                            bool shiftDown, bool allowGameSelection, bool* pHandled) {
  SrfScopedPerfTimer perf(L"Key/ProcessKey");
  if (!pHandled) return E_POINTER;
  *pHandled = false;
  if (!pic) return E_INVALIDARG;

  RefreshKeyHotPathState();
  if (m_pureGameMode) return S_OK;
  const bool gameConfirm =
      m_gameChat.chatActive &&
      (vk == VK_SPACE || (vk == VK_RETURN && !shiftDown && !HasCtrlOrAltDown() &&
                          EffectiveGameEnterSelectCandidate()));
  if (gameConfirm && !allowGameSelection) {
    *pHandled = true;
    return S_OK;
  }
  const bool keyDownTransition = (lParam & 0x40000000) == 0;
  const bool allowImeHotkeys = ShouldHandleImeHotkeys();
  if (allowImeHotkeys && IsConfiguredHotkey(vk, m_config.input.traditionalHotkey)) {
    if (keyDownTransition) ToggleTraditionalOutput();
    *pHandled = true;
    return S_OK;
  }
  if ((allowImeHotkeys || ShouldHandleGameChatHotkey()) &&
      IsConfiguredHotkey(vk, m_config.input.gameModeHotkey)) {
    if (keyDownTransition) ToggleManualGameCompat(ec);
    *pHandled = true;
    return S_OK;
  }
  if (allowImeHotkeys && IsConfiguredHotkey(vk, m_config.input.temporaryAsciiHotkey)) {
    if (keyDownTransition) ToggleManualAsciiMode(ec);
    *pHandled = true;
    return S_OK;
  }
  if (ShouldForceAsciiForCompatibility()) {
    m_compatibilityAsciiCleanupPending = false;
    if (m_candidateUi) m_candidateUi->End();
    if (m_compositionState.pComposition) {
      CancelCompositionEdit(ec);
    } else {
      ReleaseCompositionState();
    }
    RebuildContextModel();
    SyncStatusModel();
    *pHandled = false;
    return S_OK;
  }
  if (CanReselect(vk)) {
    *pHandled = ReselectCandidate(ec, pic);
    return S_OK;
  }
  ClampReadingCursor();

  const auto inlinePrefs = CurrentInlineOptions();
  const bool inlineActive = inlinePrefs.delay && !m_compositionState.reading.empty() &&
      !m_sensitiveInputActive && !m_config.privacy.enabled && !m_gameChat.chatActive &&
      !m_compositionState.reading.starts_with(L"vv");
  if (inlineActive && vk >= '1' && vk <= '5' && (GetKeyState(VK_MENU) & 0x8000) &&
      !(GetKeyState(VK_CONTROL) & 0x8000)) {
    constexpr const wchar_t* langs[] = {L"en", L"zh", L"ja", L"ko", L"fr"};
    m_inlineLanguage = langs[vk - '1'];
    CancelInline();
    RedrawCandidateUi();
    *pHandled = true;
    return S_OK;
  }
  const bool inlineKey = inlineActive && vk == inlinePrefs.key && !(GetKeyState(VK_MENU) & 0x8000);
  if (inlineKey && !(GetKeyState(VK_CONTROL) & 0x8000)) {
    *pHandled = true;
    if (!keyDownTransition) return S_OK;
    const auto index = m_candidateView.candSel;
    auto job = m_inline;
    if (job && job->done.load() && !job->result.empty() && job->target == GetForegroundWindow() &&
        job->generation == m_compositionGeneration && index < m_candidateView.candidates.size() &&
        m_candidateView.candidatesReading == m_compositionState.reading &&
        job->source == m_candidateView.candidates[index] && CandidateViewInteractive()) {
      const std::wstring output = (GetKeyState(VK_SHIFT) & 0x8000) ?
          job->source + L"\n" + job->result : job->result;
      CancelInline();
      return CommitCandidateResolved(ec, pic, index, nullptr, &output, nullptr, nullptr, true, true);
    }
    RedrawCandidateUi();
    return S_OK;
  }
  const bool allowTranslation = !IsGameHotkeyPassthroughActive() ||
      (!m_config.compatibility.gameBlockToolHotkeys && !m_config.compatibility.gameBlockImeHotkeys);
  const bool translateCandidate = inlineKey || (allowTranslation && !m_compositionState.reading.empty() && vk == VK_RETURN &&
                                  (GetKeyState(VK_CONTROL) & 0x8000) != 0 &&
                                  (GetKeyState(VK_SHIFT) & 0x8000) != 0 &&
                                  (GetKeyState(VK_MENU) & 0x8000) == 0);
  if (translateCandidate) {
    if (keyDownTransition) {
      if (m_sensitiveInputActive || m_config.privacy.enabled) {
        MessageBeep(MB_ICONWARNING);
        *pHandled = true;
        return S_OK;
      }
      const std::wstring candidate = m_candidateView.candSel < m_candidateView.candidates.size()
                                         ? m_candidateView.candidates[m_candidateView.candSel]
                                         : m_compositionState.reading;
      const HWND target = GetForegroundWindow();
      RECT anchorRect = {};
      const RECT* anchorPtr = nullptr;
      if (pic && m_compositionState.pComposition) {
        ITfRange* range = nullptr;
        if (SUCCEEDED(m_compositionState.pComposition->GetRange(&range)) && range) {
          if (TryGetTextExtRect(ec, pic, range, &anchorRect)) {
            anchorPtr = &anchorRect;
          }
          range->Release();
        }
      }
      if (!anchorPtr && m_anchor.hasLastCandidateRect) {
        anchorPtr = &m_anchor.lastCandidateRect;
      }
      if (LaunchCandidateTranslation(candidate, target, m_compositionGeneration, anchorPtr, m_inlineLanguage.c_str(),
                                     L"kaixin-ime-candidate",
                                     ShouldSuppressClipboardForPrivacy())) {
        CancelCompositionEdit(ec);
        RebuildContextModel();
        SyncStatusModel();
      } else {
        MessageBeep(MB_ICONERROR);
      }
    }
    *pHandled = true;
    return S_OK;
  }

  // Shift-tap toggles Chinese/English。
  // lParam bit31：0=按下 1=释放（KeyUp 上完成轻按判定，见 key_sink OnKeyUp）。
  if (allowImeHotkeys && m_config.input.shiftTapHotkeyEnabled && IsVkShift(vk)) {
    const bool wasDown = (lParam & 0x80000000) != 0;
    if (!wasDown) {
      m_shiftTapActive = true;
      m_shiftTapUsedWithOtherKey = false;
      m_shiftTapStartTick = GetTickCount64();
      *pHandled = true;
      return S_OK;
    }

    const ULONGLONG now = GetTickCount64();
    const ULONGLONG heldMs = now >= m_shiftTapStartTick ? (now - m_shiftTapStartTick) : 0;
    const bool shouldToggle =
        m_shiftTapActive && !m_shiftTapUsedWithOtherKey && heldMs <= 420 && !HasCtrlOrAltDown();
    m_shiftTapActive = false;
    m_shiftTapUsedWithOtherKey = false;

    if (shouldToggle) {
      if (m_imeOpen && !m_compositionState.reading.empty()) {
        const HRESULT hr = CommitReadingText(ec, pic);
        *pHandled = true;
        if (FAILED(hr)) return hr;
      }
      ToggleImeOpen();
    }
    *pHandled = true;
    return S_OK;
  } else if (allowImeHotkeys && m_config.input.shiftTapHotkeyEnabled && m_shiftTapActive) {
    // WouldEatKey 已经避开 Ctrl/Alt 组合；进入这里的后续键均是 IME 需要处理的键。
    m_shiftTapUsedWithOtherKey = true;
    if (!m_imeOpen && m_compositionState.reading.empty()) {
      *pHandled = false;
      return S_OK;
    }
  }

  if (!m_compositionState.reading.empty()) {
    auto invalidateUserPhraseCompose = [&]() {
      const bool hadUserPhraseCompose = m_compositionState.userPhraseComposeActive ||
                                        m_compositionState.userPhraseComposeValid ||
                                        !m_compositionState.userPhraseComposeCommitted.empty();
      m_compositionState.userPhraseComposeActive = false;
      m_compositionState.userPhraseComposeValid = false;
      m_compositionState.userPhraseComposeOriginalReading.clear();
      m_compositionState.userPhraseComposeCommitted.clear();
      ApplyRustModeFlags();
      if (hadUserPhraseCompose) SrfTip_ResetLearningContext();
    };

    if (shiftDown && !HasCtrlOrAltDown() &&
        (IsLetterVk(vk) ||
         (m_config.input.shiftSymbolTemporaryAscii && (IsDigitVk(vk) || IsOemPrintableVk(vk))))) {
      std::wstring directAscii = TranslateDirectKey(vk, lParam, shiftDown);
      if (directAscii.empty() && IsLetterVk(vk)) {
        wchar_t ch = 0;
        if (vk >= 'a' && vk <= 'z') {
          ch = static_cast<wchar_t>(vk - 'a' + L'A');
        } else if (vk >= 'A' && vk <= 'Z') {
          ch = static_cast<wchar_t>(vk);
        }
        if (ch != 0) directAscii.assign(1, ch);
      }
      if (!directAscii.empty()) {
        invalidateUserPhraseCompose();
        const HRESULT hrCommit = CommitReadingText(ec, pic);
        if (FAILED(hrCommit)) {
          *pHandled = true;
          return hrCommit;
        }
        // CommitCandidate may have started a continuation composition (single-char
        // commit with remaining syllables). Cancel and release it for clean insertion.
        if (m_compositionState.pComposition) {
          CancelCompositionEdit(ec);
          ReleaseCompositionObjects();
        }
        // Shift with letters, and optionally symbols, is temporary ASCII input.
        const HRESULT hr = CommitDirectText(ec, pic, directAscii);
        *pHandled = true;
        return hr;
      }
    }

    std::wstring directText;
    bool directTextResolved = false;
    auto resolveDirectText = [&]() -> const std::wstring& {
      if (!directTextResolved) {
        directText = TranslateDirectKey(vk, lParam, shiftDown);
        directTextResolved = true;
      }
      return directText;
    };
    auto commitShiftedDirectSymbol = [&]() -> HRESULT {
      const std::wstring rawText = resolveDirectText();
      if (!shiftDown || HasCtrlOrAltDown() || !IsShiftedDirectSymbolText(rawText)) {
        return S_FALSE;
      }
      invalidateUserPhraseCompose();
      *pHandled = true;
      // Shift-number/OEM is handled before candidate number selection. By default
      // it still follows Chinese punctuation/fullwidth conversion; users can opt
      // into old temporary-ASCII behavior with shift_symbol_temporary_ascii=1.
      if (m_config.input.shiftSymbolTemporaryAscii) {
        return CommitReadingThenDirectTextWithCursor(ec, pic, rawText, -1);
      }
      LONG cursorOffset = -1;
      std::wstring output = ConvertDirectTextWithCompletion(rawText, &cursorOffset);
      return CommitReadingThenDirectTextWithCursor(ec, pic, output, cursorOffset);
    };
    auto currentCandidatesContainPrefixPlaceholder = [&]() {
      for (const auto& rawMeta : m_candidateView.candidateMeta) {
        if (rawMeta.prefixPlaceholder) return true;
      }
      return false;
    };
    auto candidatesReadyForCurrentReading = [&]() {
      return !m_candidateView.candidates.empty() &&
             m_candidateView.candidatesReading == m_compositionState.reading &&
             !currentCandidatesContainPrefixPlaceholder();
    };
    auto selectionCandidatesReadyForCurrentReading = [&]() {
      if (candidatesReadyForCurrentReading()) return true;
      if (EnsureBlindCommitCandidatesReady()) return true;
      RefreshCandidates();
      return candidatesReadyForCurrentReading();
    };

    const HRESULT shiftedSymbolHr = commitShiftedDirectSymbol();
    if (shiftedSymbolHr != S_FALSE) return shiftedSymbolHr;

    const wchar_t digitCh = DigitCharFromVk(vk);
    if (digitCh != 0 && IsFunctionKeyTokenPrefix(m_compositionState.reading)) {
      std::wstring next = m_compositionState.reading;
      next.insert(m_compositionState.readingCursor, 1, digitCh);
      if (IsValidFunctionKeyToken(next)) {
        invalidateUserPhraseCompose();
        m_compositionState.reading = std::move(next);
        ++m_compositionState.readingCursor;
        *pHandled = true;
        return SyncCompositionText(ec, pic, true);
      }
    }

    HRESULT clipboardQuickPageHr = S_OK;
    auto applyClipboardQuickPageControl = [&](bool nextPage) -> bool {
      std::wstring target;
      if (!ClipboardQuickPageTarget(nextPage, target)) return false;
      if (!target.empty())
        clipboardQuickPageHr = ApplyClipboardQuickBatch(ec, pic, nextPage, target);
      return true;
    };

    switch (vk) {
      case VK_BACK:
        invalidateUserPhraseCompose();
        if (m_compositionState.readingCursor > 0) {
          m_compositionState.reading.erase(m_compositionState.readingCursor - 1, 1);
          --m_compositionState.readingCursor;
          if (m_compositionState.reading.empty()) {
            CancelCompositionEdit(ec);
          } else {
            (void)SyncCompositionText(ec, pic, true);
          }
          *pHandled = true;
        } else {
          *pHandled = true;
        }
        return S_OK;
      case VK_ESCAPE:
        invalidateUserPhraseCompose();
        CancelCompositionEdit(ec);
        *pHandled = true;
        return S_OK;
      case VK_LEFT: {
        invalidateUserPhraseCompose();
        const bool ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
        if (ctrl) {
          MoveReadingCaretBySyllable(false);
        } else if (m_compositionState.readingCursor > 0) {
          --m_compositionState.readingCursor;
        }
        RebuildContextModel();
        UpdateCandidateWindow(ec);
        *pHandled = true;
        return S_OK;
      }
      case VK_RIGHT: {
        invalidateUserPhraseCompose();
        const bool ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
        if (ctrl) {
          MoveReadingCaretBySyllable(true);
        } else if (m_compositionState.readingCursor < m_compositionState.reading.size()) {
          ++m_compositionState.readingCursor;
        }
        RebuildContextModel();
        UpdateCandidateWindow(ec);
        *pHandled = true;
        return S_OK;
      }
      case VK_HOME:
        invalidateUserPhraseCompose();
        m_compositionState.readingCursor = 0;
        RebuildContextModel();
        UpdateCandidateWindow(ec);
        *pHandled = true;
        return S_OK;
      case VK_END:
        invalidateUserPhraseCompose();
        m_compositionState.readingCursor = m_compositionState.reading.size();
        RebuildContextModel();
        UpdateCandidateWindow(ec);
        *pHandled = true;
        return S_OK;
      case VK_UP:
        if (!candidatesReadyForCurrentReading()) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candSel > 0) --m_candidateView.candSel;
        ClampCandidateState();
        SyncCandidateContextState();
        RedrawCandidateUi();
        *pHandled = true;
        return S_OK;
      case VK_DOWN:
        if (!candidatesReadyForCurrentReading()) {
          *pHandled = true;
          return S_OK;
        }
        if (RequestMoreCandidatesForIndex(m_candidateView.candSel + 1)) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candSel + 1 < m_candidateView.candidates.size())
          ++m_candidateView.candSel;
        ClampCandidateState();
        SyncCandidateContextState();
        RedrawCandidateUi();
        *pHandled = true;
        return S_OK;
      case VK_PRIOR:
        if (!candidatesReadyForCurrentReading()) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candPage == 0 && applyClipboardQuickPageControl(false)) {
          *pHandled = true;
          return clipboardQuickPageHr;
        }
        if (!m_config.input.pagePgUpDown && !CurrentCandidatesClipboardQuickMode()) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candPage > 0) {
          const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
          --m_candidateView.candPage;
          const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
          const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
          m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
          ClampCandidateState();
          SyncCandidateContextState();
          RedrawCandidateUi();
        }
        *pHandled = true;
        return S_OK;
      case VK_NEXT:
        if (!candidatesReadyForCurrentReading()) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candPage >= MaxCandidatePage() &&
            applyClipboardQuickPageControl(true)) {
          *pHandled = true;
          return clipboardQuickPageHr;
        }
        if (m_candidateView.candPage >= MaxCandidatePage() &&
            RequestMoreCandidatesForPage(m_candidateView.candPage + 1)) {
          *pHandled = true;
          return S_OK;
        }
        if (!m_config.input.pagePgUpDown && !CurrentCandidatesClipboardQuickMode()) {
          *pHandled = true;
          return S_OK;
        }
        if (m_candidateView.candPage < MaxCandidatePage()) {
          const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
          ++m_candidateView.candPage;
          const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
          const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
          m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
          ClampCandidateState();
          SyncCandidateContextState();
          RedrawCandidateUi();
        }
        *pHandled = true;
        return S_OK;
      case VK_OEM_MINUS:
        if (!m_candidateView.candidates.empty()) {
          if (!candidatesReadyForCurrentReading()) {
            *pHandled = true;
            return S_OK;
          }
          if (applyClipboardQuickPageControl(false)) {
            *pHandled = true;
            return clipboardQuickPageHr;
          }
          if (m_config.input.pageMinusEqual || CurrentCandidatesClipboardQuickMode()) {
            if (m_candidateView.candPage > 0) {
              const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
              --m_candidateView.candPage;
              const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
              const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
              m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
              ClampCandidateState();
              SyncCandidateContextState();
              RedrawCandidateUi();
            }
            *pHandled = true;
            return S_OK;
          }
          break;
        }
        break;
      case VK_OEM_PLUS:
        if (!m_candidateView.candidates.empty()) {
          if (!candidatesReadyForCurrentReading()) {
            *pHandled = true;
            return S_OK;
          }
          if (applyClipboardQuickPageControl(true)) {
            *pHandled = true;
            return clipboardQuickPageHr;
          }
          if (m_candidateView.candPage >= MaxCandidatePage() &&
              RequestMoreCandidatesForPage(m_candidateView.candPage + 1)) {
            *pHandled = true;
            return S_OK;
          }
          if (m_config.input.pageMinusEqual || CurrentCandidatesClipboardQuickMode()) {
            if (m_candidateView.candPage < MaxCandidatePage()) {
              const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
              ++m_candidateView.candPage;
              const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
              const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
              m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
              ClampCandidateState();
              SyncCandidateContextState();
              RedrawCandidateUi();
            }
            *pHandled = true;
            return S_OK;
          }
          break;
        }
        break;
      case VK_OEM_COMMA:
      case VK_OEM_4:
        if (!m_candidateView.candidates.empty()) {
          if (m_config.input.pageCommaPeriod && m_candidateView.candPage > 0 &&
              resolveDirectText().empty()) {
            const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
            --m_candidateView.candPage;
            const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
            const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
            m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
            ClampCandidateState();
            SyncCandidateContextState();
            RedrawCandidateUi();
            *pHandled = true;
            return S_OK;
          }
          break;
        }
        break;
      case VK_OEM_PERIOD:
      case VK_OEM_6:
        if (!m_candidateView.candidates.empty()) {
          if (m_config.input.pageCommaPeriod && m_candidateView.candPage >= MaxCandidatePage() &&
              resolveDirectText().empty() &&
              RequestMoreCandidatesForPage(m_candidateView.candPage + 1)) {
            *pHandled = true;
            return S_OK;
          }
          if (m_config.input.pageCommaPeriod && m_candidateView.candPage < MaxCandidatePage() &&
              resolveDirectText().empty()) {
            const UINT offset = CandidateIndexInPage(m_candidateView.candSel);
            ++m_candidateView.candPage;
            const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
            const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
            m_candidateView.candSel = std::min(pageStart + offset, pageEndExclusive - 1);
            ClampCandidateState();
            SyncCandidateContextState();
            RedrawCandidateUi();
            *pHandled = true;
            return S_OK;
          }
          break;
        }
        break;
      case VK_TAB:
        if (!candidatesReadyForCurrentReading()) {
          *pHandled = true;
          return S_OK;
        }
        if (shiftDown) {
          if (m_candidateView.candSel > 0) --m_candidateView.candSel;
        } else if (m_candidateView.candSel + 1 < m_candidateView.candidates.size()) {
          ++m_candidateView.candSel;
        }
        ClampCandidateState();
        SyncCandidateContextState();
        RedrawCandidateUi();
        *pHandled = true;
        return S_OK;
      case VK_SPACE: {
        *pHandled = true;
        if (gameConfirm) return ConfirmGameCandidate(ec, pic);
        const bool hadVisibleCandidates = !m_candidateView.candidates.empty();
        const SrfEngineState stateBefore = SrfTip_GetEngineState();
        if (selectionCandidatesReadyForCurrentReading()) {
          return CommitCandidate(ec, m_candidateView.candSel);
        }
        const bool shouldWaitForCandidates = hadVisibleCandidates ||
                                             ShouldUseBlindCommitForCompatibility() ||
                                             stateBefore != SrfEngineState::Ready ||
                                             SrfTip_GetEngineState() == SrfEngineState::Loading;
        if (shouldWaitForCandidates) return S_OK;
        return CommitCandidate(ec, static_cast<size_t>(-1));
      }
      case VK_RETURN:
        *pHandled = true;
        if (gameConfirm) return ConfirmGameCandidate(ec, pic);
        return CommitReadingText(ec, pic);
      default:
        break;
    }

    const int candidateNumberIndex = CandidateNumberIndexFromVk(vk);
    const bool candidateNumberSelectKey =
        m_config.input.candidateNumberSelect && candidateNumberIndex >= 0 && IsDigitVk(vk);
    if (candidateNumberSelectKey) {
      *pHandled = true;
      if (!selectionCandidatesReadyForCurrentReading()) {
        std::wstring line = L"reading=";
        line += ShortenForLog(m_compositionState.reading, 24);
        line += L", vk=";
        line += std::to_wstring(vk);
        line += L", reason=candidates_not_ready";
        SrfTsfDiagnosticLog(L"candidate-number-select.defer", line.c_str());
        return S_OK;
      }
      const UINT pageStart = CandidatePageStart(m_candidateView.candPage);
      const UINT pageEndExclusive = CandidatePageEndExclusive(m_candidateView.candPage);
      const size_t idx = pageStart + static_cast<size_t>(candidateNumberIndex);
      if (idx >= pageEndExclusive) return S_OK;
      return CommitCandidate(ec, idx, true);
    }

    if (m_doublePinyin && m_config.input.doubleSemicolon && vk == VK_OEM_1 &&
        !shiftDown && !HasCtrlOrAltDown()) {
      size_t count = 0;
      for (size_t i = 0; i < m_compositionState.readingCursor && i < m_compositionState.reading.size(); ++i) {
        if (m_compositionState.reading[i] != L'\'') ++count;
      }
      if (count % 2 == 1) {
        invalidateUserPhraseCompose();
        m_compositionState.reading.insert(m_compositionState.readingCursor, L";");
        ++m_compositionState.readingCursor;
        *pHandled = true;
        return SyncCompositionText(ec, pic, true);
      }
    }
    std::wstring reading = resolveDirectText();
    if (reading.empty() && IsLetterVk(vk)) reading.push_back(static_cast<wchar_t>(vk));

    if (!reading.empty()) {
      const bool continueComposition = IsLetterVk(vk) || vk == VK_OEM_7;
      if (!continueComposition) {
        invalidateUserPhraseCompose();
        *pHandled = true;
        LONG cursorOffset = -1;
        std::wstring output = ConvertDirectTextWithCompletion(std::move(reading), &cursorOffset);
        return CommitReadingThenDirectTextWithCursor(ec, pic, output, cursorOffset);
      }
      for (wchar_t& ch : reading)
        ch = static_cast<wchar_t>(towlower(ch));
      invalidateUserPhraseCompose();
      m_compositionState.reading.insert(m_compositionState.readingCursor, reading);
      m_compositionState.readingCursor += reading.size();
      *pHandled = true;
      return SyncCompositionText(ec, pic, true);
    }

    return S_OK;
  }

  if (!m_imeOpen || !ShouldHandleDirectKey(vk)) return S_OK;

  // ShouldHandleDirectKey already excluded Ctrl and Alt.
  if (m_compositionState.reading.empty() &&
      kx_temporary_english(vk, shiftDown, !shiftDown && (GetKeyState(VK_CAPITAL) & 1),
                           m_config.input.shiftSymbolTemporaryAscii)) {
    std::wstring text = TranslateDirectKey(vk, lParam, shiftDown);
    if (text.empty()) return S_OK;
    *pHandled = true;
    return CommitDirectText(ec, pic, text);
  }

  if (IsLetterVk(vk)) {
    std::wstring reading = TranslateDirectKey(vk, lParam, shiftDown);
    if (reading.empty()) reading.push_back(static_cast<wchar_t>(vk));
    for (wchar_t& ch : reading)
      ch = static_cast<wchar_t>(towlower(ch));
    m_compositionState.reading = reading;
    m_compositionState.readingCursor = m_compositionState.reading.size();
    *pHandled = true;
    return SyncCompositionText(ec, pic, true);
  }

  std::wstring text = TranslateDirectKey(vk, lParam, shiftDown);
  LONG cursorOffset = -1;
  text = ConvertDirectTextWithCompletion(std::move(text), &cursorOffset);
  if (text.empty()) return S_OK;

  *pHandled = true;
  return CommitDirectTextWithCursor(ec, pic, text, cursorOffset);
}
