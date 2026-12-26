#include "key_sink.h"
#include "pinyin_stub.h"
#include "game_input_policy.h"
#include "tsf_edit_policy.h"
#include "input_injection_policy.h"

#include <cstdio>
#include <filesystem>
#include <new>
#include <shellapi.h>
#include <string>
#include <system_error>

#include "guids.h"
#include "srf_tip.h"

// 由 srf_tip.cpp 中的匿名命名空间提供。
extern bool SrfTsfDebugTraceEnabled();
extern void SrfTsfDebugLog(const wchar_t* msg);
extern void SrfTsfDiagnosticLog(const wchar_t* tag, const wchar_t* msg);
extern "C" IMAGE_DOS_HEADER __ImageBase;

namespace {

bool IsVkShift(UINT vk) {
  return vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT;
}

bool IsKeyDownNow(int vk) {
  return (GetKeyState(vk) & 0x8000) != 0 || (GetAsyncKeyState(vk) & 0x8000) != 0;
}

bool HasNonShiftModifiersDown() {
  return IsKeyDownNow(VK_CONTROL) || IsKeyDownNow(VK_MENU) || IsKeyDownNow(VK_LWIN) ||
         IsKeyDownNow(VK_RWIN);
}

bool MouseButtonUsed(bool includeRecent) {
  // Read every button to clear stale click history before starting a tap.
  bool used = false;
  for (int button : {VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2})
    used |= (GetAsyncKeyState(button) & (includeRecent ? 0x8001 : 0x8000)) != 0;
  return used;
}

bool OtherGameKeyDown(UINT side) {
  BYTE keys[256] = {};
  if (!GetKeyboardState(keys)) return true;
  for (UINT key = VK_BACK; key < 256; ++key) {
    if (key != VK_SHIFT && key != side && (keys[key] & 0x80)) return true;
  }
  return false;
}

bool CaptureShiftDown(UINT vk, LPARAM lParam, bool trackedShiftDown) {
  if (IsVkShift(vk)) {
    const bool keyUp = (lParam & 0x80000000) != 0;
    return !keyUp;
  }
  return trackedShiftDown || IsKeyDownNow(VK_SHIFT) || IsKeyDownNow(VK_LSHIFT) ||
         IsKeyDownNow(VK_RSHIFT);
}

UINT ResolveShiftVk(UINT vk, LPARAM lParam) {
  if (vk != VK_SHIFT) return vk;
  const UINT scanCode = HIWORD(static_cast<DWORD>(lParam)) & 0xff;
  if (scanCode == MapVirtualKeyW(VK_LSHIFT, MAPVK_VK_TO_VSC)) return VK_LSHIFT;
  if (scanCode == MapVirtualKeyW(VK_RSHIFT, MAPVK_VK_TO_VSC)) return VK_RSHIFT;
  return VK_SHIFT;
}

void UpdateTrackedShiftState(UINT vk, LPARAM lParam, bool down, bool* leftShiftDown,
                             bool* rightShiftDown) {
  if (!leftShiftDown || !rightShiftDown) return;
  switch (ResolveShiftVk(vk, lParam)) {
    case VK_LSHIFT:
      *leftShiftDown = down;
      break;
    case VK_RSHIFT:
      *rightShiftDown = down;
      break;
    case VK_SHIFT:
      *leftShiftDown = down;
      *rightShiftDown = down;
      break;
    default:
      break;
  }
}

void LaunchSystemScreenshot() {
  wchar_t modulePath[MAX_PATH] = {};
  const DWORD len = GetModuleFileNameW(reinterpret_cast<HMODULE>(&__ImageBase), modulePath,
                                       static_cast<DWORD>(_countof(modulePath)));
  if (len > 0 && len < _countof(modulePath)) {
    std::filesystem::path probe = std::filesystem::path(modulePath).parent_path();
    for (int i = 0; i < 6 && !probe.empty(); ++i) {
      const std::filesystem::path trayPath = probe / L"srf_ime_desktop.exe";
      std::error_code trayEc;
      if (std::filesystem::is_regular_file(trayPath, trayEc)) {
        const HWND targetHwnd = GetForegroundWindow();
        wchar_t params[128] = {};
        swprintf_s(params, L"--tool=tray --screenshot-capture --target-hwnd %Id",
                   reinterpret_cast<INT_PTR>(targetHwnd));
        HINSTANCE helperResult =
            ShellExecuteW(nullptr, L"open", trayPath.c_str(), params, probe.c_str(), SW_SHOWNORMAL);
        if (reinterpret_cast<INT_PTR>(helperResult) > 32) return;
      }

      probe = probe.parent_path();
    }
  }

  if (SrfTsfDebugTraceEnabled()) {
    SrfTsfDebugLog(L"Failed to launch native screenshot workflow");
  }
}

class CEditSessionProcessKey final : public ITfEditSession {
  LONG m_cRef = 1;
  CSrfTip* m_pTip = nullptr;
  ITfContext* m_pic = nullptr;
  UINT m_vk = 0;
  LPARAM m_lParam = 0;
  bool m_shiftDown = false;
  bool m_handled = false;
  SrfEditSessionOnce m_execution;
  SrfFocusSnapshot m_focus = {};
  HWND m_foreground = nullptr;
  CKeyEventSink* m_sink = nullptr;
  bool m_pending = true;
  std::uint64_t m_pendingGeneration = 0;
  std::uint64_t m_gameSelectionRevision = 0;
  SrfGameKeyCandidate m_gameKeyCandidate;

  void FinishPending() {
    if (!m_pending) return;
    m_pending = false;
    m_sink->m_pendingKeyEdits.Complete(m_pendingGeneration);
  }

 public:
  CEditSessionProcessKey(CSrfTip* tip, ITfContext* pic, UINT vk, LPARAM lParam, bool shiftDown,
                         CKeyEventSink* sink)
      : m_pTip(tip), m_vk(vk), m_lParam(lParam), m_shiftDown(shiftDown), m_sink(sink) {
    m_sink->AddRef();
    m_pendingGeneration = m_sink->m_pendingKeyEdits.Begin(GetTickCount64());
    m_gameSelectionRevision = m_sink->m_gameSelectionRevision;
    m_pic = pic;
    m_foreground = GetForegroundWindow();
    if (m_pTip) {
      m_pTip->AddRef();
      m_focus = m_pTip->CaptureFocusSnapshot(pic);
      m_gameKeyCandidate = m_pTip->CaptureGameKeyCandidate(vk);
    }
    if (m_pic) m_pic->AddRef();
  }
  ~CEditSessionProcessKey() {
    FinishPending();
    m_sink->Release();
    if (m_pTip) m_pTip->Release();
    if (m_pic) m_pic->Release();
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
    ULONG c = InterlockedDecrement(&m_cRef);
    if (c == 0) delete this;
    return c;
  }

  STDMETHODIMP DoEditSession(TfEditCookie ec) override {
    if (!m_execution.Begin()) return S_OK;
    struct PendingGuard {
      CEditSessionProcessKey* edit;
      ~PendingGuard() { edit->FinishPending(); }
    } guard{this};
    if (!m_pTip || !m_pic) return E_FAIL;
    if (GetForegroundWindow() != m_foreground || !m_pTip->FocusSnapshotMatches(m_focus))
      return S_OK;
    m_handled = false;
    if (!m_pTip->EnsureEngineInputReady()) return S_OK;
    const bool allowGameSelection =
        m_gameSelectionRevision == m_sink->m_gameSelectionRevision ||
        (!m_gameKeyCandidate.reading.empty() &&
         m_gameKeyCandidate.StillSelected(m_pTip->CaptureGameKeyCandidate(m_vk)));
    return m_pTip->ProcessKey(ec, m_pic, m_vk, m_lParam, m_shiftDown, allowGameSelection,
                              &m_handled);
  }

  bool Consumed() const { return m_handled; }
  bool Executed() const { return m_execution.Executed(); }
};

/// 请求编辑会话，先 SYNC 后 ASYNC 回退。
/// 返回 true 表示按键已被（或将被）消费。
bool RequestEditSessionWithFallback(ITfContext* pic, TfClientId tid,
                                    CEditSessionProcessKey* pEdit) {
  HRESULT hrSession = E_FAIL;
  HRESULT hr = pic->RequestEditSession(tid, pEdit, TF_ES_SYNC | TF_ES_READWRITE, &hrSession);
  // A callback failure may follow a partial commit. Replaying that physical
  // key in ASYNC would deliver text twice, even with transport fallback disabled.
  if (!SrfShouldRetryKeyEditSession(pEdit->Executed())) return pEdit->Consumed();
  if (SUCCEEDED(hr) && SUCCEEDED(hrSession)) return pEdit->Consumed();

  // 同步请求失败 — 回退到异步。
  // 异步模式下 DoEditSession 尚未执行，无法通过 Consumed() 判断结果，
  // 但 OnTestKeyDown 已承诺吃掉该键，因此预设 consumed = true。
  if (SrfTsfDebugTraceEnabled()) {
    wchar_t buf[120] = {};
    swprintf_s(buf, L"EditSession SYNC failed hr=0x%08lX session=0x%08lX, falling back to ASYNC",
               static_cast<unsigned long>(hr), static_cast<unsigned long>(hrSession));
    SrfTsfDebugLog(buf);
  }
  hrSession = E_FAIL;
  hr = pic->RequestEditSession(tid, pEdit, TF_ES_ASYNC | TF_ES_READWRITE, &hrSession);
  if (SUCCEEDED(hr) && SUCCEEDED(hrSession)) {
    return true;  // 异步已入队，预设消费
  }

  // SYNC + ASYNC 均失败
  if (SrfTsfDebugTraceEnabled()) {
    wchar_t buf[120] = {};
    swprintf_s(buf, L"EditSession ASYNC also failed hr=0x%08lX session=0x%08lX",
               static_cast<unsigned long>(hr), static_cast<unsigned long>(hrSession));
    SrfTsfDebugLog(buf);
  }
  return false;
}

}  // namespace

CKeyEventSink::CKeyEventSink(CSrfTip* tip) : m_pTip(tip) {
}

void CKeyEventSink::ResetKeyState() {
  m_touchPagePacketOwned = false;
  m_leftShiftDown = m_rightShiftDown = false;
  m_shiftTapSide = 0;
  m_shiftTapWindow = nullptr;
  m_keyOwnership.Reset();
  m_pendingKeyEdits.Cancel();
  m_gameToggleLatched = m_asciiToggleLatched = false;
  m_gameToggleRepeated = m_asciiToggleRepeated = false;
}

void CKeyEventSink::RefreshToggleLatches() {
  if (!m_pTip) return;
  if (!(GetAsyncKeyState(m_pTip->m_config.input.gameModeHotkey.vk) & 0x8000))
    m_gameToggleLatched = false;
  if (!(GetAsyncKeyState(m_pTip->m_config.input.temporaryAsciiHotkey.vk) & 0x8000))
    m_asciiToggleLatched = false;
}

STDMETHODIMP CKeyEventSink::QueryInterface(REFIID riid, void** ppv) {
  if (!ppv) return E_POINTER;
  *ppv = nullptr;
  if (riid == IID_IUnknown || riid == IID_ITfKeyEventSink) {
    *ppv = static_cast<ITfKeyEventSink*>(this);
    AddRef();
    return S_OK;
  }
  if (riid == IID_ITfKeyTraceEventSink) {
    *ppv = static_cast<ITfKeyTraceEventSink*>(this);
    AddRef();
    return S_OK;
  }
  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) CKeyEventSink::AddRef() {
  return InterlockedIncrement(&m_cRef);
}

STDMETHODIMP_(ULONG) CKeyEventSink::Release() {
  ULONG c = InterlockedDecrement(&m_cRef);
  if (c == 0) delete this;
  return c;
}

STDMETHODIMP CKeyEventSink::OnSetFocus(BOOL fForeground) {
  if (!fForeground) {
    m_touchPagePacketOwned = false;
    ResetKeyState();
    if (m_pTip) {
      m_pTip->m_shiftTapActive = false;
      m_pTip->m_shiftTapUsedWithOtherKey = false;
      m_pTip->m_shiftTapTracker.Reset();
      m_pTip->SetGameChatActive(false);
      m_pTip->EndInputSession(L"key-sink-focus-loss");
    }
  }
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnKeyTraceDown(WPARAM wParam, LPARAM lParam) {
  if (!m_pTip) return S_OK;
  const UINT vk = static_cast<UINT>(wParam);
  if (SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  const bool reselect = m_pTip->CanReselect(vk);
  if (!reselect && vk != VK_CONTROL && vk != VK_LCONTROL && vk != VK_RCONTROL &&
      vk != VK_SHIFT && vk != VK_LSHIFT && vk != VK_RSHIFT)
    m_pTip->m_recentCandidate = {};
  if (!reselect && m_pTip->m_lastLearnedCommitTick && m_pTip->m_compositionState.reading.empty()) {
    const bool ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
    const bool deletion = vk == VK_BACK || (ctrl && vk == 'Z');
    if (deletion || vk == VK_RETURN || vk == VK_TAB || vk == VK_DELETE ||
        (vk >= VK_PRIOR && vk <= VK_DOWN) || vk == VK_OEM_PERIOD ||
        vk == VK_OEM_2 || vk == VK_OEM_1 || (ctrl && (vk == 'V' || vk == 'X')) ||
        ((GetKeyState(VK_SHIFT) & 0x8000) && vk == '1')) {
      const bool recent = GetTickCount64() - m_pTip->m_lastLearnedCommitTick <= 2500;
      m_pTip->m_lastLearnedCommitTick = 0;
      SrfTip_ResetLearningContext(deletion && recent && !m_pTip->ShouldSuppressLearningForPrivacy());
    }
  }
  if (m_pTip->RefreshPureGameModeFromRegistry()) {
    m_pTip->m_shiftTapTracker.Reset();
    m_keyOwnership.ObserveDown(vk, (lParam & 0x40000000) != 0, true);
    return S_OK;
  }
  const bool repeated = (lParam & 0x40000000) != 0;
  if (vk != VK_SPACE && vk != VK_RETURN) {
    ++m_gameSelectionRevision;
    m_pTip->m_pendingGameSelection.Cancel();
  }
  // Refresh ownership and chat focus before deciding whether to observe a tap.
  // TestKey callbacks can be repeated or abandoned and must not exit a chat.
  const bool exited = m_pTip->ObserveGameChatExit(vk, lParam);
  if (m_traceAvailable) {
    auto& tracker = m_pTip->m_shiftTapTracker;
    if (IsVkShift(vk) && !repeated && !tracker.Active()) {
      m_shiftTapSide = ResolveShiftVk(vk, lParam);
      m_shiftTapWindow = GetForegroundWindow();
      const bool game = m_pTip->IsGameHotkeyPassthroughActive();
      const auto mode = game ? m_pTip->EffectiveGameShiftMode(m_shiftTapSide)
                             : SrfGameShiftMode::Chat;
      const bool watch = !game || (mode != SrfGameShiftMode::Off &&
          (m_pTip->m_gameChat.chatActive || mode == SrfGameShiftMode::Manual));
      if (watch) {
        const bool chord = HasNonShiftModifiersDown() || (game && OtherGameKeyDown(m_shiftTapSide));
        tracker.ObserveKeyDown(true, false, chord, MouseButtonUsed(false), GetTickCount64());
      }
    } else if (tracker.Active()) {
      tracker.ObserveKeyDown(IsVkShift(vk), repeated, false, false, GetTickCount64());
    }
  }
  if (vk == m_pTip->m_config.input.gameModeHotkey.vk) m_gameToggleRepeated = repeated;
  if (vk == m_pTip->m_config.input.temporaryAsciiHotkey.vk) m_asciiToggleRepeated = repeated;
  if (IsVkShift(vk)) UpdateTrackedShiftState(vk, lParam, true, &m_leftShiftDown, &m_rightShiftDown);
  if (!m_keyOwnership.KeepDown(vk, repeated, m_pTip->IsGameHotkeyPassthroughActive())) {
    m_keyOwnership.ObserveDown(vk, repeated, exited || !m_pTip->WouldEatKey(vk));
  }
  if (!exited) m_pTip->ObserveGameChatOpen(vk, lParam);
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnKeyTraceUp(WPARAM wParam, LPARAM lParam) {
  const UINT vk = static_cast<UINT>(wParam);
  if (SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  if (m_pTip && vk == m_pTip->m_config.input.gameModeHotkey.vk) {
    m_gameToggleLatched = false;
    m_gameToggleRepeated = false;
  }
  if (m_pTip && vk == m_pTip->m_config.input.temporaryAsciiHotkey.vk) {
    m_asciiToggleLatched = false;
    m_asciiToggleRepeated = false;
  }
  m_keyOwnership.ObserveUp(vk);
  if (IsVkShift(vk)) {
    UpdateTrackedShiftState(vk, lParam, false, &m_leftShiftDown, &m_rightShiftDown);
    if (m_traceAvailable && m_pTip && !m_pTip->RefreshPureGameModeFromRegistry()) {
      auto& tracker = m_pTip->m_shiftTapTracker;
      const UINT side = ResolveShiftVk(vk, lParam);
      const bool samePress = m_shiftTapWindow && m_shiftTapWindow == GetForegroundWindow() &&
                             side == m_shiftTapSide;
      if (tracker.Active() && tracker.ObserveShiftUp(HasNonShiftModifiersDown() || !samePress,
                                                     MouseButtonUsed(true), GetTickCount64())) {
        m_pTip->HandleObservedShiftTap(m_pTip->m_pFocusContext, side);
      }
      m_shiftTapSide = 0;
      m_shiftTapWindow = nullptr;
    }
  }
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnTestKeyDown(ITfContext* pic, WPARAM wParam, LPARAM lParam,
                                          BOOL* pfEaten) {
  if (!pfEaten) return E_POINTER;
  *pfEaten = FALSE;
  if (!m_pTip) return S_OK;
  if (m_pTip->RefreshPureGameModeFromRegistry()) return S_OK;
  const UINT vk = static_cast<UINT>(wParam);
  if (const UINT pageKey = SrfReadTouchKeyboardPageKey(vk)) {
    *pfEaten = pic && m_pTip->m_pFocusContext == pic &&
               !m_pTip->m_compositionState.reading.empty() &&
               !m_pTip->m_context.candidates.Empty() && m_pTip->WouldEatKey(pageKey);
    return S_OK;
  }
  if (SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  if ((m_traceAvailable || (lParam & 0x40000000)) &&
      m_keyOwnership.PassDown(vk, (lParam & 0x40000000) != 0,
                              m_pTip->IsGameHotkeyPassthroughActive()))
    return S_OK;
  if ((vk == VK_RETURN || vk == VK_ESCAPE || vk == VK_SPACE) &&
      m_keyOwnership.ConsumeRepeat(vk, (lParam & 0x40000000) != 0,
                                   m_pTip->IsGameHotkeyPassthroughActive())) {
    *pfEaten = TRUE;
    return S_OK;
  }
  if (m_pTip->WouldEatKey(vk)) {
    *pfEaten = TRUE;
  }
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnTestKeyUp(ITfContext* /*pic*/, WPARAM wParam, LPARAM lParam,
                                        BOOL* pfEaten) {
  if (!pfEaten) return E_POINTER;
  *pfEaten = FALSE;
  if (!m_pTip) return S_OK;
  if (m_pTip->RefreshPureGameModeFromRegistry()) return S_OK;
  const UINT vk = static_cast<UINT>(wParam);
  if (vk == VK_PACKET && static_cast<ULONG_PTR>(GetMessageExtraInfo()) != kSrfInjectedInputMarker) {
    *pfEaten = m_touchPagePacketOwned;
    return S_OK;
  }
  if (SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  const bool passedDown = m_keyOwnership.PassRelease(vk);
  if (passedDown) return S_OK;
  // When ITfKeyTraceEventSink is available, Shift-tap is observed transparently
  // without eating physical Shift edges so games and shortcuts never lose Shift.
  if (!m_traceAvailable && IsVkShift(vk)) {
    const bool wouldEat = m_pTip->WouldEatKey(vk);
    if (wouldEat) {
      *pfEaten = TRUE;
    }
  }
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnKeyDown(ITfContext* pic, WPARAM wParam, LPARAM lParam,
                                      BOOL* pfEaten) {
  if (!pfEaten) return E_POINTER;
  *pfEaten = FALSE;
  if (!pic || !m_pTip) return S_OK;

  // Some hosts deliver the actual callback without a test or focus callback.
  // Bind before capturing the edit session so old candidates cannot cross fields.
  if (m_pTip->m_pFocusContext != pic) m_pTip->SetFocusContext(pic);

  const UINT packetPageKey = SrfReadTouchKeyboardPageKey(static_cast<UINT>(wParam));
  const UINT vk = packetPageKey ? packetPageKey : static_cast<UINT>(wParam);
  if (packetPageKey &&
      (m_pTip->m_compositionState.reading.empty() || m_pTip->m_context.candidates.Empty()))
    return S_OK;
  if (!packetPageKey && SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  if (!m_traceAvailable) OnKeyTraceDown(wParam, lParam);
  if (m_pTip->RefreshPureGameModeFromRegistry()) return S_OK;
  if (m_keyOwnership.PassDown(vk, (lParam & 0x40000000) != 0,
                              m_pTip->IsGameHotkeyPassthroughActive()))
    return S_OK;
  if ((vk == VK_RETURN || vk == VK_ESCAPE || vk == VK_SPACE) &&
      m_keyOwnership.ConsumeRepeat(vk, (lParam & 0x40000000) != 0,
                                   m_pTip->IsGameHotkeyPassthroughActive())) {
    *pfEaten = TRUE;
    return S_OK;
  }
  if (m_pTip->ShouldHandleGameChatHotkey() &&
      m_pTip->IsConfiguredHotkey(vk, m_pTip->m_config.input.gameModeHotkey)) {
    if ((lParam & 0x40000000) == 0 && (!m_traceAvailable || !m_gameToggleLatched)) {
      const ULONGLONG now = GetTickCount64();
      if (now - m_pTip->m_lastManualToggleTick >= CSrfTip::kManualToggleDedupMs) {
        m_pTip->m_lastManualToggleTick = now;
        m_gameToggleLatched = true;
        m_pTip->ToggleManualGameCompat(TF_INVALID_COOKIE);
      }
    }
    *pfEaten = TRUE;
    return S_OK;
  }
  if (IsVkShift(vk)) {
    UpdateTrackedShiftState(vk, lParam, true, &m_leftShiftDown, &m_rightShiftDown);
  }
  if (!m_pTip->WouldEatKey(vk)) return S_OK;

  const bool shiftDown = CaptureShiftDown(vk, lParam, m_leftShiftDown || m_rightShiftDown);
  CEditSessionProcessKey* pEdit =
      new (std::nothrow) CEditSessionProcessKey(m_pTip, pic, vk, lParam, shiftDown, this);
  if (!pEdit) return S_OK;

  const bool consumed = RequestEditSessionWithFallback(pic, m_pTip->m_tid, pEdit);
  pEdit->Release();

  if (consumed) {
    *pfEaten = TRUE;
    if (packetPageKey) m_touchPagePacketOwned = true;
  }
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnKeyUp(ITfContext* pic, WPARAM wParam, LPARAM lParam, BOOL* pfEaten) {
  if (!pfEaten) return E_POINTER;
  *pfEaten = FALSE;
  if (!pic || !m_pTip) return S_OK;

  const UINT vk = static_cast<UINT>(wParam);
  if (vk == VK_PACKET && static_cast<ULONG_PTR>(GetMessageExtraInfo()) != kSrfInjectedInputMarker) {
    *pfEaten = m_touchPagePacketOwned;
    m_touchPagePacketOwned = false;
    return S_OK;
  }
  if (SrfIsInjectedTextEvent(vk, GetMessageExtraInfo())) return S_OK;
  if (!m_traceAvailable) OnKeyTraceUp(wParam, lParam);
  if (m_pTip->RefreshPureGameModeFromRegistry()) return S_OK;
  if (!IsVkShift(vk) || m_traceAvailable) return S_OK;
  const bool shiftDown = CaptureShiftDown(vk, lParam, m_leftShiftDown || m_rightShiftDown);
  UpdateTrackedShiftState(vk, lParam, false, &m_leftShiftDown, &m_rightShiftDown);
  if (!m_pTip->WouldEatKey(vk)) return S_OK;

  CEditSessionProcessKey* pEdit =
      new (std::nothrow) CEditSessionProcessKey(m_pTip, pic, vk, lParam, shiftDown, this);
  if (!pEdit) return S_OK;

  const bool consumed = RequestEditSessionWithFallback(pic, m_pTip->m_tid, pEdit);
  pEdit->Release();

  if (consumed) *pfEaten = TRUE;
  return S_OK;
}

STDMETHODIMP CKeyEventSink::OnPreservedKey(ITfContext* /*pic*/, REFGUID rguid, BOOL* pfEaten) {
  if (!pfEaten) return E_POINTER;
  *pfEaten = FALSE;
  if (!m_pTip) return S_OK;

  // PreserveKey is global to the active TSF profile. Keep a final runtime
  // guard as foreground transitions can race dynamic unregistration.
  m_pTip->RefreshKeyHotPathState();
  const bool gameChatKey =
      IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_GAME_MODE) && m_pTip->ShouldHandleGameChatHotkey();
  if (!gameChatKey && !m_pTip->ShouldHandleImeHotkeys()) return S_OK;
  if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_SCREENSHOT) &&
      m_pTip->IsGameHotkeyPassthroughActive()) return S_OK;

  const bool hasReading = m_pTip->m_imeOpen && !m_pTip->m_compositionState.reading.empty();
  if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_IME) ||
      IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_IME_CTRL_SPACE)) {
    if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_IME) && !hasReading) {
      return S_OK;
    }
    if (m_pTip->ShouldSuppressImeTogglePreservedKey()) {
      *pfEaten = TRUE;
      return S_OK;
    }
    m_pTip->CommitReadingAndToggleImeOpen(m_pTip->m_pFocusContext);
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_FULLSHAPE)) {
    m_pTip->ToggleFullShape();
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_PUNCT)) {
    if (!hasReading) return S_OK;
    m_pTip->ToggleChinesePunctuation();
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_FUZZY)) {
    if (!hasReading) return S_OK;
    m_pTip->ToggleFuzzyPinyin();
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TOGGLE_DOUBLE)) {
    if (!hasReading) return S_OK;
    m_pTip->ToggleDoublePinyin();
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_SCREENSHOT)) {
    LaunchSystemScreenshot();
  } else if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_GAME_MODE) ||
             IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_TEMP_ASCII)) {
    // preserved key 对所有注册 TIP 派发；非本 TIP 激活时按键让给激活方。
    if (!m_pTip->IsActiveTextServiceProfile()) return S_OK;
    const bool gameToggle = IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_GAME_MODE);
    bool& latched = gameToggle ? m_gameToggleLatched : m_asciiToggleLatched;
    const bool repeated = gameToggle ? m_gameToggleRepeated : m_asciiToggleRepeated;
    if (latched || (m_traceAvailable && repeated)) {
      *pfEaten = TRUE;
      return S_OK;
    }
    const ULONGLONG now = GetTickCount64();
    if (now - m_pTip->m_lastManualToggleTick >= CSrfTip::kManualToggleDedupMs) {
      m_pTip->m_lastManualToggleTick = now;
      latched = true;
      if (IsEqualGUID(rguid, GUID_PRESERVEDKEY_SRF_GAME_MODE)) {
        SrfTsfDiagnosticLog(L"manual-compatibility.hotkey", L"source=preserved-key,action=game");
        m_pTip->ToggleManualGameCompat(TF_INVALID_COOKIE);
      } else {
        SrfTsfDiagnosticLog(L"manual-compatibility.hotkey",
                            L"source=preserved-key,action=temp-ascii");
        m_pTip->ToggleManualAsciiMode(TF_INVALID_COOKIE);
      }
    }
  } else {
    return S_OK;
  }

  *pfEaten = TRUE;
  return S_OK;
}
