#include <cstdlib>
#include <iostream>
#include <string>
#include <vector>

#include "../src/privacy_sensitive_context.cpp"
#include "candidate_layout_policy.h"
#include "candidate_result_stability.h"
#include "clipboard_quick_policy.h"
#include "input_mode_policy.h"
#include "direct_text_conversion.h"
#include "game_input_policy.h"
#include "game_key_ownership.h"
#include "input_injection_policy.h"
#include "engine_recovery_policy.h"
#include "input_session.h"
#include "tsf_edit_policy.h"
#include <thread>
#include <atomic>

namespace {

void Check(bool condition, const char* message) {
  if (!condition) {
    std::cerr << "FAILED: " << message << '\n';
    std::exit(1);
  }
}

void TestTsfHostFailureSequences() {
  // Fault injection: the host writes the entire text, then refuses to end the
  // composition. Compatibility delivery must observe the write result.
  std::wstring document;
  unsigned endingDepth = 0;
  int writes = 0, finishes = 0, fallbackWrites = 0;
  const auto result = SrfWriteAndFinishComposition(
      [&]() {
        ++writes;
        document += L"你好";
        return S_OK;
      },
      [&]() {
        ++finishes;
        const SrfScopedCompositionEnd ending(endingDepth);
        Check(endingDepth == 1, "synchronous termination callback recognizes our own end");
        {
          const SrfScopedCompositionEnd nested(endingDepth);
          Check(endingDepth == 2, "nested host callback keeps termination guard active");
        }
        Check(endingDepth == 1, "inner cleanup cannot clear outer termination guard");
        return E_FAIL;
      });
  if (result.MayRetryText()) {
    ++fallbackWrites;
    document += L"你好";
  }
  Check(document == L"你好" && writes == 1 && finishes == 1 && fallbackWrites == 0,
        "end failure never resends an already written candidate");
  Check(result.TextWritten() && FAILED(result.finish) && endingDepth == 0,
        "write success and cleanup failure remain separate");

  const auto denied = SrfWriteAndFinishComposition([]() { return E_ACCESSDENIED; },
                                                   [&]() {
                                                     ++finishes;
                                                     return S_OK;
                                                   });
  Check(denied.MayRetryText() && finishes == 1,
        "denied write permits fallback without ending preedit");
  const auto partial =
      SrfWriteAndFinishComposition([]() { return HRESULT_FROM_WIN32(ERROR_PARTIAL_COPY); },
                                   [&]() {
                                     ++finishes;
                                     return S_OK;
                                   });
  Check(!partial.MayRetryText() && finishes == 1, "partially delivered input is never replayed");

  SrfEditSessionOnce callback;
  SrfInputSession input;
  const auto epoch = input.Capture();
  int executions = 0;
  if (callback.Begin()) {
    ++executions;
    Check(!callback.Begin(), "reentrant edit callback cannot replay a key");
  }
  Check(!SrfShouldRetryKeyEditSession(callback.Executed()),
        "host failure after execution cannot queue another delivery");
  Check(!callback.Begin() && executions == 1, "duplicate async delivery runs at most once");
  SrfEditSessionOnce queued;
  Check(SrfShouldRetryKeyEditSession(queued.Executed()),
        "denied sync lock can fall back asynchronously");
  input.End();
  if (queued.Begin() && input.Matches(epoch)) ++executions;
  Check(executions == 1, "queued old-field key cannot run after session end");

  Check(!SrfSelectionOutsideComposition(S_OK, 0, S_OK, 0),
        "caret on composition boundary stays active");
  Check(!SrfSelectionOutsideComposition(S_OK, 1, S_OK, -1),
        "selection inside preedit stays active");
  Check(SrfSelectionOutsideComposition(S_OK, -1, S_OK, -1), "caret before preedit ends input");
  Check(SrfSelectionOutsideComposition(S_OK, 1, S_OK, 1), "caret after preedit ends input");
  Check(SrfSelectionOutsideComposition(S_OK, -1, S_OK, 1), "selection covering preedit ends input");
  Check(!SrfSelectionOutsideComposition(E_FAIL, -1, S_OK, 1),
        "unknown range never falsely ends input");
}

void TestChineseHalfwidth() {
  SrfInputOptions input;
  bool doubleOpen = true, singleOpen = true;
  input.symbolFullwidth = input.numberFullwidth = true;
  Check(SrfConvertDirectText(L"-1A", input, true, true, doubleOpen, singleOpen) ==
            L"\uff0d\uff11\uff21",
        "disabled option preserves fullwidth conversion");
  input.chineseHalfwidth = true;
  std::wstring ascii;
  for (wchar_t ch = 0x20; ch <= 0x7e; ++ch)
    ascii.push_back(ch);
  Check(SrfConvertDirectText(ascii, input, true, true, doubleOpen, singleOpen) == ascii,
        "halfwidth overrides Chinese punctuation and all fullwidth options");
  Check(doubleOpen && singleOpen, "halfwidth quotes do not alter Chinese quote state");
  Check(SrfConvertDirectText(L"\u4e2d\u6587-", input, true, true, doubleOpen, singleOpen) ==
            L"\u4e2d\u6587-",
        "Chinese text remains intact beside halfwidth hyphen");
  input.chineseHalfwidth = false;
  Check(SrfConvertDirectText(L",", input, true, false, doubleOpen, singleOpen) == L"\uff0c",
        "turning off halfwidth restores Chinese punctuation");
}

void TestGameInputPolicy() {
  using M = SrfGameInputMode;
  for (const auto configured : {M::Manual, M::Passthrough, M::Chinese, M::AutoText}) {
    Check(SrfEffectiveGameInputMode(false, configured) == configured,
          "disabling pure game override restores the configured policy unchanged");
    for (const bool chat : {false, true}) {
      for (const bool editable : {false, true}) {
        Check(SrfGameShouldPassThrough(true, SrfEffectiveGameInputMode(true, configured), chat,
                                       editable),
              "pure game override cannot be escaped by chat, editable fields, or app Chinese mode");
      }
    }
  }
  SrfGameKeyOwnership pureOwnership;
  for (const unsigned key :
       {unsigned('W'), unsigned(VK_SHIFT), unsigned(VK_RETURN), unsigned(VK_SPACE)}) {
    pureOwnership.ObserveDown(key, false, true);
    Check(pureOwnership.PassDown(key, true, false),
          "game retains a key held while pure mode is turned off");
    pureOwnership.ObserveUp(key);
    Check(pureOwnership.PassRelease(key), "game receives both edges of a pure-mode key");
  }
  SrfPendingKeyEdits pending;
  const auto oldEdit = pending.Begin(100);
  const auto secondEdit = pending.Begin(150);
  pending.Complete(oldEdit);
  Check(pending.Pending() && pending.TimedOut(1101), "oldest pending key has a bounded wait");
  pending.Cancel();
  const auto newEdit = pending.Begin(1200);
  pending.Complete(secondEdit);
  Check(pending.Pending() && !pending.TimedOut(1300),
        "late cancelled callback cannot consume a new chat edit");
  pending.Complete(newEdit);
  Check(!pending.Pending() && !pending.TimedOut(9999),
        "new chat completes independently after timeout cancellation");
  SrfGameKeyOwnership ownership;
  // A speculative test is a read: repeated tests cannot change ownership.
  Check(!ownership.KeepDown('W', false, true), "fresh W can be handled after chat confirmation");
  Check(!ownership.PassRelease('W'), "abandoned tests never acquire physical ownership");
  ownership.ObserveDown('W', false, true);
  Check(ownership.PassDown('W', false, true),
        "opening event stays with game even if chat activates before testing");
  Check(ownership.KeepDown('W', true, true), "W held before chat remains game-owned");
  ownership.ObserveDown('W', true, false);
  Check(ownership.KeepDown('W', true, true), "state changes cannot steal an existing repeat");
  ownership.ObserveUp('W');
  Check(ownership.PassRelease('W'), "game receives W up after the real trace-up notification");
  Check(ownership.PassRelease('W'), "repeated release tests are read-only");
  ownership.ObserveDown('W', false, false);
  Check(ownership.ConsumeRepeat('W', true, true), "IME ownership lasts until physical release");
  ownership.ObserveDown(VK_RETURN, false, false);
  Check(ownership.ConsumeRepeat(VK_RETURN, true, true),
        "held selection Enter cannot become game-send Enter");
  ownership.ObserveUp(VK_RETURN);
  ownership.ObserveDown(VK_RETURN, false, true);
  Check(!ownership.ConsumeRepeat(VK_RETURN, true, true), "fresh empty Enter belongs to game");
  Check(!ownership.KeepDown('W', true, true), "a fresh W inside chat is IME-owned");
  ownership.Reset();
  Check(ownership.KeepDown('W', true, true), "unknown held key after Alt-Tab stays with game");
  Check(!ownership.KeepDown(256, true, true), "out-of-range events cannot access key arrays");
  using E = SrfGameEnterBehavior;
  const SrfGameKeyCandidate visible{L"nihao", L"你好", 10, 1};
  Check(visible.StillSelected(visible), "fast typing preserves a ready selection on key-down");
  Check(!SrfGameKeyCandidate{}.StillSelected(visible) &&
            !visible.StillSelected({L"nihao", L"拟好", 10, 1}),
        "a subsequent key takes priority over an unseen or changed candidate");
  SrfPendingGameSelection selection;
  selection.Arm(L"nihao", 10, 0);
  Check(!selection.Pending(), "a delayed selection requires a verified field");
  selection.Arm(L"nihao", 10, 1);
  Check(!selection.TakeIfReady(L"nihao", 10, 1, false) && selection.Pending(),
        "an incomplete result preserves one pending selection");
  Check(
      selection.TakeIfReady(L"nihao", 10, 1, true) && !selection.TakeIfReady(L"nihao", 10, 1, true),
      "one confirmed selection commits only once");
  selection.Arm(L"nihao", 10, 1);
  Check(!selection.TakeIfReady(L"niha", 10, 1, true) && !selection.Pending(),
        "editing the reading cancels the old selection");
  selection.Arm(L"nihao", 10, 1);
  Check(!selection.TakeIfReady(L"nihao", 10, 2, true) && !selection.Pending(),
        "changing fields cancels a delayed selection");
  selection.Arm(L"nihao", 10, 1);
  Check(!selection.TakeIfReady(L"nihao", 11, 1, true) && !selection.Pending(),
        "restarting the composition invalidates the same reading");
  selection.Arm(L"nihao", 10, 1);
  selection.Cancel();
  Check(!selection.TakeIfReady(L"nihao", 10, 1, true),
        "a cancelled confirmation never commits or replays");
  Check(SrfResolveGameFieldProfile(0, 10, 10) == 1 && SrfGameFieldEnter(1, E::Close) == E::Close,
        "legacy signature retains inherited chat behavior after restart");
  Check(SrfResolveGameFieldProfile(0x22, 10, 10) == 0x22 &&
            SrfGameFieldEnter(0x22, E::Close) == E::Stay &&
            SrfGameFieldEnter(0x13, E::Stay) == E::Close,
        "relearning the legacy signature overrides its role; search and rename keep separate Enter "
        "behavior");
  Check(SrfResolveGameFieldProfile(0xff, 11, 10) == 0 && SrfResolveGameFieldProfile(0, 0, 0) == 0 &&
            SrfGameFieldEnter(0, E::Auto) == E::Auto,
        "invalid, absent and unrelated fields keep the per-game Enter behavior");
  Check(!SrfGameExitOnEnter(E::Auto, true), "persistent verified field keeps chat after sending");
  Check(SrfGameExitOnEnter(E::Auto, false),
        "unverified manual field returns to game on empty Enter");
  Check(SrfGameExitOnEnter(E::Close, true), "explicit close overrides persistent field");
  Check(!SrfGameExitOnEnter(E::Stay, false), "explicit stay supports self-drawn chat");
  Check(!SrfCandidateHostMayShow(false, false), "UI-less host may take over candidate rendering");
  Check(SrfCandidateHostMayShow(false, true),
        "explicit per-game override permits troubleshooting overlay");
  Check(!SrfClassifyGame(false, false, true),
        "shared Unity/SDL class does not classify a tool as a game");
  Check(SrfClassifyGame(true, false, false), "explicit game profile remains authoritative");
  Check(!SrfGameFocusEvidenceFresh(100, 451), "stale provider response cannot enable chat");
  Check(!SrfGameFocusEvidenceFresh(0, 10), "missing provider evidence remains passive");
  Check(!SrfGameFocusEvidenceFresh(100, 99), "future provider timestamp is rejected");
  Check(SrfGameTextEvidenceReady(100, 100, false, false),
        "a verified edit control requires no settling time");
  Check(!SrfGameTextEvidenceReady(199, 100, true, false) &&
            SrfGameTextEvidenceReady(200, 100, true, false),
        "an unfamiliar custom field is stable for 100 ms before activation");
  Check(SrfGameTextEvidenceReady(100, 100, true, true),
        "a verified field matching the learned identity skips the settling time");
  Check(SrfIsInjectedTextEvent(VK_PACKET, 0), "Unicode packets do not loop back into pinyin");
  Check(SrfTouchKeyboardPageKey(0xf003, 0) == VK_NEXT, "touch keyboard next page");
  Check(SrfTouchKeyboardPageKey(0xf004, 0) == VK_PRIOR, "touch keyboard previous page");
  Check(SrfTouchKeyboardPageKey(L'你', 0) == 0, "ordinary Unicode text still bypasses pinyin");
  Check(SrfTouchKeyboardPageKey(0xf003, kSrfInjectedInputMarker) == 0,
        "own injected packets cannot trigger paging");
  Check(SrfIsInjectedTextEvent('V', kSrfInjectedInputMarker), "tagged paste events bypass the IME");
  bool active = true;
  SrfGameChatPhase phase = SrfGameChatPhase::Editing;
  {
    SrfGameCommitScope scope(phase, active);
    Check(phase == SrfGameChatPhase::Committing, "in-flight write is a distinct chat phase");
    active = false;
  }
  Check(phase == SrfGameChatPhase::Passive, "commit cleanup cannot resurrect a lost chat session");
  Check(!SrfTsfCommitResult{HRESULT_FROM_WIN32(ERROR_CANCELLED)}.MayRetryText(),
        "focus cancellation never retries into another window");
  Check(!SrfShouldRetryKeyEditSession(true),
        "failed or partially committed callback is never replayed");
  Check(SrfShouldRetryKeyEditSession(false), "denied sync lock may queue one async callback");
  Check(SrfGameKeepHeldKey(true, true), "held movement repeats stay with game after opening chat");
  Check(!SrfGameKeepHeldKey(true, false), "new down edge can start pinyin");
  Check(!SrfGameKeepHeldKey(false, true), "IME-owned key repeats stay with IME");
  Check(!SrfGameShouldPassThrough(false, M::Manual, false, false), "desktop retains IME");
  Check(SrfGameShouldPassThrough(true, M::Manual, false, false), "game starts in pass-through");
  Check(!SrfGameShouldPassThrough(true, M::Manual, true, false), "explicit chat accepts pinyin");
  Check(SrfGameShouldPassThrough(true, M::Passthrough, true, true),
        "English game never captures keys");
  Check(!SrfGameShouldPassThrough(true, M::Chinese, false, false), "Chinese game profile");
  Check(SrfGameShouldPassThrough(true, M::AutoText, false, false),
        "unknown chat surface stays passive");
  Check(!SrfGameShouldPassThrough(true, M::AutoText, false, true), "verified editable surface");
  Check(SrfGameShouldExitChat(true, true, false, true, false, false), "empty Enter/Escape exits");
  Check(!SrfGameShouldExitChat(true, true, true, true, false, false),
        "Enter selects reading first");
  Check(!SrfGameShouldExitChat(true, true, false, true, true, false),
        "modified keys retain session");
  Check(!SrfGameShouldExitChat(true, true, false, true, false, true),
        "held Enter cannot close chat");

  // Transparent Shift-tap and in-game chat Shift policy tests.
  Check(SrfGameAllowChatImeHotkeys(false, false, M::Manual, false),
        "desktop always allows IME hotkeys");
  Check(!SrfGameAllowChatImeHotkeys(true, false, M::Manual, false),
        "game passthrough blocks ordinary IME hotkeys");
  Check(SrfGameAllowChatImeHotkeys(true, false, M::Manual, true),
        "active game chat re-enables IME hotkeys");
  Check(SrfGameAllowChatImeHotkeys(true, false, M::Chinese, false),
        "always-Chinese game allows IME hotkeys");
  Check(!SrfGameAllowChatImeHotkeys(true, false, M::Passthrough, true),
        "strict passthrough game never enables IME hotkeys");
  Check(!SrfGameAllowChatImeHotkeys(true, true, M::Chinese, true),
        "pure game override never enables IME hotkeys");

  Check(SrfResolveShiftTapAction(true, false, false, M::AutoText, false, false, false, true) ==
            SrfShiftTapAction::ToggleImeOpen,
        "desktop Shift tap toggles CN/EN");
  Check(SrfResolveShiftTapAction(true, false, true, M::AutoText, true, false, false, true) ==
            SrfShiftTapAction::ToggleImeOpen,
        "active game chat Shift tap toggles CN/EN even when game_shift_toggle is off");
  Check(SrfResolveShiftTapAction(true, false, true, M::Chinese, false, false, false, true) ==
            SrfShiftTapAction::ToggleImeOpen,
        "always-Chinese game Shift tap toggles CN/EN");
  Check(SrfResolveShiftTapAction(true, false, true, M::AutoText, false, false, false, false) ==
            SrfShiftTapAction::None,
        "passthrough Shift taps stay silent");
  Check(SrfResolveShiftTapAction(true, false, true, M::AutoText, false, true, false, false) ==
            SrfShiftTapAction::ToggleGameChat,
        "game passthrough with game_shift_toggle on opens game chat");
  Check(SrfResolveShiftTapAction(true, false, true, M::Passthrough, false, true, false, false) ==
            SrfShiftTapAction::None,
        "strict passthrough game ignores Shift tap even with game_shift_toggle on");
  Check(SrfResolveShiftTapAction(true, true, true, M::Chinese, true, true, false, true) ==
            SrfShiftTapAction::None,
        "pure game override ignores Shift tap");

  SrfShiftTapTracker tracker;
  tracker.ObserveKeyDown(true, false, false, false, 100);
  Check(tracker.ObserveShiftUp(false, false, 105),
        "fast 5ms Shift tap succeeds without GetTickCount64 quantum rejection");
  tracker.ObserveKeyDown(true, false, false, false, 200);
  tracker.ObserveKeyDown(true, true, false, false, 350);
  Check(!tracker.ObserveShiftUp(false, false, 380),
        "repeated/held Shift (sprint/crouch) never triggers tap toggle");
  tracker.ObserveKeyDown(true, false, false, false, 500);
  tracker.ObserveKeyDown(false, false, false, false, 550);
  Check(!tracker.ObserveShiftUp(false, false, 600), "Shift+key chord never triggers tap toggle");
  tracker.ObserveKeyDown(true, false, false, false, 700);
  Check(!tracker.ObserveShiftUp(false, true, 750), "Shift+mouse click never triggers tap toggle");
  tracker.ObserveKeyDown(true, false, false, false, 900);
  Check(!tracker.ObserveShiftUp(false, false, 1400),
        "long Shift hold beyond 420ms never triggers tap toggle");
}

void TestClipboardQuickPolicy() {
  unsigned int page = 99;
  Check(ParseClipboardQuickPageToken(L"p2", &page) && page == 1, "filtered second batch");
  Check(!ParseClipboardQuickPageToken(L"0", &page), "zero clipboard page rejected");
  Check(!ParseClipboardQuickPageToken(L"4294967297", &page), "overflow cannot wrap to first page");
  Check(!ParseClipboardQuickPageToken(L"p-1", &page), "negative clipboard page rejected");
  Check(!ShouldChangeClipboardQuickBatch(true, 0, 1),
        "small screen visits remaining three rows first");
  Check(ShouldChangeClipboardQuickBatch(true, 1, 1), "next batch after all eight rows");
  Check(!ShouldChangeClipboardQuickBatch(false, 1, 1), "previous key visits first five rows first");
  Check(ShouldChangeClipboardQuickBatch(false, 0, 1), "previous batch at first visible page");
  Check(ShouldChangeClipboardQuickBatch(true, 0, 0), "large screen visits eight rows in one page");
  Check(!ClipboardQuickBatchHasNext(0, 0), "empty history cannot advance to a phantom batch");
  Check(!ClipboardQuickBatchHasNext(0, 1), "single batch cannot advance past its end");
  Check(ClipboardQuickBatchHasNext(0, 2), "two batches allow one forward transition");
  Check(!ClipboardQuickBatchHasNext(1, 2), "last batch cannot advance past its end");

  std::wstring target;
  Check(!ClipboardQuickBatchTarget({0, 2, 0, 3}, true, L"项目", target) && target.empty(),
        "advance through the visible rows before changing the filtered clipboard query");
  Check(ClipboardQuickBatchTarget({1, 2, 0, 3}, true, L"项目", target) && target == L"vvu p2 项目",
        "next from the last local page requests the next filtered batch");
  Check(ClipboardQuickBatchTarget({0, 2, 2, 3}, false, L"项目", target) && target == L"vvu p2 项目",
        "back from the first local page requests the preceding filtered batch");
  Check(ClipboardQuickBatchTarget({0, 1, 1, 3}, false, L"项目", target) && target == L"vvu 项目",
        "return to the first batch preserves the filter");
  Check(ClipboardQuickBatchTarget({0, 1, 0, 2}, true, L"", target) && target == L"vvu2" &&
            ClipboardQuickBatchTarget({0, 1, 1, 2}, false, L"", target) && target == L"vvu",
        "unfiltered one-page batches advance and return to the original query");
  Check(!ClipboardQuickBatchTarget({1, 2, 0, 3}, false, L"", target) && target.empty(),
        "back within the first batch stays on the same query");
  Check(ClipboardQuickBatchTarget({0, 2, 0, 3}, false, L"", target) && target.empty() &&
            ClipboardQuickBatchTarget({1, 2, 2, 3}, true, L"", target) && target.empty(),
        "neither history boundary requests a nonexistent batch");
  const CandidatePageNavigation singleBatch(1, 2);
  Check(singleBatch.DisplayPage() == 1 && singleBatch.DisplayCount() == 2,
        "a single batch split by monitor height shows its local page numbers");
}

void TestInputModePolicy() {
  const auto chinese = ResolveInitialInputModeState(false, true);
  Check(chinese.imeOpen && chinese.fullShape, "configured Chinese/full-shape defaults");
  const auto ascii = ResolveInitialInputModeState(true, false);
  Check(!ascii.imeOpen && !ascii.fullShape, "configured ASCII/half-shape defaults");
  Check(ClearSystemFullShapeConversion(0b1111, 0b0100) == 0b1011,
        "full-shape conversion flag is cleared");
  Check(ShouldRegisterFullShapeHotkey(true, false), "default full-shape registers hotkey");
  Check(!ShouldRegisterFullShapeHotkey(false, false), "disabled full-shape omits hotkey");
}

void TestCandidateLayoutPolicy() {
  Check(ShouldDelayHorizontalCandidateShrink(true, true, true, 800, 400, true),
        "horizontal content refresh delays shrink");
  Check(!ShouldDelayHorizontalCandidateShrink(false, true, true, 800, 400, true),
        "vertical layout never delays horizontal shrink");
  Check(ShouldShowCandidateComment(false, true, false), "vertical clipboard comment is visible");
  Check(!ShouldShowCandidateComment(true, true, true), "horizontal comment remains one line");
  Check(DefaultCandidateSelectedIndicator(true) == L"bottom_bar",
        "horizontal layout defaults to bottom pill indicator");
  Check(DefaultCandidateSelectedIndicator(false) == L"left_bar",
        "vertical layout defaults to left pill indicator");
  Check(ShouldAnimateCandidateWindow(false, true, false, false, true),
        "animations run when all policies allow them");
  Check(!ShouldAnimateCandidateWindow(true, true, false, false, true),
        "reduced motion disables animation");
}

void TestCandidateResultStability() {
  using namespace srf_candidate_stability;
  Check(ShouldRetainEmptyCandidateResult(true, true, false, true),
        "transient empty result retains visible candidates");
  Check(RemovePartialMetaFlag(L"source=core\tpartial=1\tselected") == L"source=core\tselected",
        "partial metadata is removed without damaging neighbors");

  const std::vector<std::wstring> current{L"甲", L"乙"};
  const std::vector<std::wstring> currentMeta{L"partial=1", L"partial=1"};
  std::vector<std::wstring> completed{L"乙", L"甲", L"丙"};
  std::vector<std::wstring> completedMeta{L"b", L"a", L"c"};
  Check(StabilizeCompletedBatch(current, currentMeta, &completed, &completedMeta, 3),
        "completed batch is stabilized");
  Check(completed == std::vector<std::wstring>({L"甲", L"乙", L"丙"}),
        "interactive candidate order remains stable");
  Check(completedMeta == std::vector<std::wstring>({L"a", L"b", L"c"}),
        "metadata follows stabilized candidates");
  completed = {L"丙", L"乙"};
  completedMeta = {L"c", L"b"};
  StabilizeCompletedBatch(current, currentMeta, &completed, &completedMeta, 3);
  Check(completed == std::vector<std::wstring>({L"乙", L"丙"}),
        "unselected completion removes rejected provisional words but retains survivor order");
  Check(CanRefreshCompletedPartialSnapshot(true, true, 4, 4),
        "untouched partial snapshot permits filtered stable merge");
  Check(!CanRefreshCompletedPartialSnapshot(true, true, 5, 4),
        "selection or page interaction requires frozen indexes");
  Check(!CanRefreshCompletedPartialSnapshot(true, false, 4, 4),
        "changed reading cannot refresh an old partial snapshot");

  std::vector<std::wstring> fullCandidates;
  std::vector<std::wstring> fullMeta;
  for (size_t i = 0; i < 300; ++i) {
    fullCandidates.push_back(L"候选" + std::to_wstring(i));
    fullMeta.push_back(L"meta" + std::to_wstring(i));
  }
  std::vector<std::wstring> interactive(fullCandidates.rbegin() + 282, fullCandidates.rend());
  std::vector<std::wstring> interactiveMeta(interactive.size(), L"partial=1");
  Check(srf_candidate_limits::kFullResult >= fullCandidates.size(),
        "full-result contract covers deep pages");
  Check(FreezeInteractiveBatch(interactive, interactiveMeta, &fullCandidates, &fullMeta,
                               srf_candidate_limits::kFullResult),
        "interactive full batch is frozen");
  Check(fullCandidates.size() == 300,
        "interactive freeze preserves candidates beyond the old 128-row limit");
  Check(fullCandidates.front() == L"候选17" && fullCandidates[17] == L"候选0",
        "interactive prefix remains stable across full completion");
}

void TestPrivacySensitiveContext() {
  Check(IsEditLikeWindowClass(L"Edit") && IsEditLikeWindowClass(L"EDIT") &&
            IsEditLikeWindowClass(L"edit"),
        "standard Win32 Edit class is recognized");
  Check(IsEditLikeWindowClass(L"RichEdit") && IsEditLikeWindowClass(L"RichEdit20A") &&
            IsEditLikeWindowClass(L"RichEdit20W") && IsEditLikeWindowClass(L"RichEdit50W") &&
            IsEditLikeWindowClass(L"RICHEDIT60W") && IsEditLikeWindowClass(L"RichEditD2DPT"),
        "RichEdit classes are recognized");
  Check(!IsEditLikeWindowClass(L"") && !IsEditLikeWindowClass(L"Button") &&
            !IsEditLikeWindowClass(L"SysListView32") && !IsEditLikeWindowClass(L"SysTreeView32") &&
            !IsEditLikeWindowClass(L"#32770") && !IsEditLikeWindowClass(L"ListBox") &&
            !IsEditLikeWindowClass(L"ComboBox") && !IsEditLikeWindowClass(L"Chrome_WidgetWin_1") &&
            !IsEditLikeWindowClass(L"Editor"),
        "non-Edit window classes are never treated as Edit controls");

  Check(IsBuiltinSensitiveProcessName(L"C:\\Program Files\\KeePass\\KeePass.exe") &&
            IsBuiltinSensitiveProcessName(L"CredentialUIBroker.exe"),
        "builtin password manager and credential UI processes remain sensitive");
  Check(
      !IsBuiltinSensitiveProcessName(L"notepad.exe") && !IsBuiltinSensitiveProcessName(L"code.exe"),
      "ordinary applications are not sensitive processes");

  const HINSTANCE hInst = GetModuleHandleW(nullptr);
  const std::wstring pidSuffix = std::to_wstring(GetCurrentProcessId());
  const std::wstring hostClass = L"KaixinPolicyHost_" + pidSuffix;
  const std::wstring passwordClass = L"KaixinPolicyPassword_" + pidSuffix;
  const std::wstring credentialClass = L"KaixinPolicyCredential_" + pidSuffix;

  auto registerClass = [&](const std::wstring& name) {
    WNDCLASSW wc = {};
    wc.lpfnWndProc = DefWindowProcW;
    wc.hInstance = hInst;
    wc.lpszClassName = name.c_str();
    return RegisterClassW(&wc) != 0;
  };
  Check(registerClass(hostClass) && registerClass(passwordClass) && registerClass(credentialClass),
        "test window classes registered");

  HWND host = CreateWindowExW(0, hostClass.c_str(), L"", WS_OVERLAPPED | ES_PASSWORD, 0, 0, 120,
                              120, nullptr, nullptr, hInst, nullptr);
  Check(host != nullptr && (GetWindowLongPtrW(host, GWL_STYLE) & ES_PASSWORD) != 0,
        "non-Edit host window carries style bit 0x0020");
  Check(!WindowOrParentHasPasswordStyle(host),
        "non-Edit window with style bit 0x0020 is not misclassified as a password field");

  HWND plainEdit =
      CreateWindowExW(0, L"Edit", L"", WS_CHILD, 0, 0, 100, 24, host, nullptr, hInst, nullptr);
  Check(plainEdit != nullptr && !WindowOrParentHasPasswordStyle(plainEdit),
        "ancestor style bit 0x0020 does not misclassify a plain child Edit as password");

  HWND passwordEdit = CreateWindowExW(0, L"Edit", L"", WS_CHILD | ES_PASSWORD, 0, 30, 100, 24, host,
                                      nullptr, hInst, nullptr);
  Check(passwordEdit != nullptr && WindowOrParentHasPasswordStyle(passwordEdit),
        "focused Edit with ES_PASSWORD is detected as sensitive");

  HWND leftTextButton = CreateWindowExW(0, L"Button", L"", WS_CHILD | BS_LEFTTEXT, 0, 60, 100, 24,
                                        host, nullptr, hInst, nullptr);
  Check(leftTextButton != nullptr &&
            (GetWindowLongPtrW(leftTextButton, GWL_STYLE) & ES_PASSWORD) != 0,
        "Button with BS_LEFTTEXT shares bit 0x0020");
  Check(!WindowOrParentHasPasswordStyle(leftTextButton),
        "Button with BS_LEFTTEXT is not misclassified as a password field");

  HWND passwordClassWnd = CreateWindowExW(0, passwordClass.c_str(), L"", WS_OVERLAPPED, 0, 0, 100,
                                          100, nullptr, nullptr, hInst, nullptr);
  Check(passwordClassWnd != nullptr && WindowOrParentHasPasswordStyle(passwordClassWnd),
        "window class matching *password* remains sensitive");

  HWND credentialHost = CreateWindowExW(0, credentialClass.c_str(), L"", WS_OVERLAPPED, 0, 0, 120,
                                        120, nullptr, nullptr, hInst, nullptr);
  HWND editInCredentialHost = CreateWindowExW(0, L"Edit", L"", WS_CHILD, 0, 0, 100, 24,
                                              credentialHost, nullptr, hInst, nullptr);
  Check(credentialHost != nullptr && editInCredentialHost != nullptr &&
            WindowOrParentHasPasswordStyle(editInCredentialHost),
        "ancestor class matching *credential* remains sensitive");

  DestroyWindow(editInCredentialHost);
  DestroyWindow(credentialHost);
  DestroyWindow(passwordClassWnd);
  DestroyWindow(leftTextButton);
  DestroyWindow(passwordEdit);
  DestroyWindow(plainEdit);
  DestroyWindow(host);
  UnregisterClassW(credentialClass.c_str(), hInst);
  UnregisterClassW(passwordClass.c_str(), hInst);
  UnregisterClassW(hostClass.c_str(), hInst);
}

}  // namespace

int main() {
  Check(CandidateColumnMatches(std::vector<bool>{true, false}, {true}, 2), "default flags");
  Check(!CandidateColumnMatches(std::vector<bool>{false, true}, {}, 2), "clear old flags");
  Check(CandidateColumnMatches(std::vector<std::wstring>{L"a"}, {L"a", L"b"}, 1),
        "ignore extra comments");
  Check(!CandidateColumnMatches(std::vector<std::wstring>{L"stale"}, {}, 1),
        "clear old comments");
  Check(CandidateLabelsMatch({L"A", L"2", L"3"}, {L"A", L""}, 3), "implicit labels");
  Check(!CandidateLabelsMatch({L"1", L"B"}, {}, 2), "reset custom labels");
  Check(!CandidateLabelsMatch({L"1"}, {}, 0), "page shrinks");
  TestTsfHostFailureSequences();
  SrfInputSession session;
  const auto pendingKey = session.Capture();
  const auto pendingLookup = session.Capture();
  Check(session.Matches(pendingKey), "current input session accepts its work");
  session.End();
  Check(!session.Matches(pendingKey) && !session.Matches(pendingLookup),
        "same-window input end invalidates both queued keys and candidate results");
  Check(session.Matches(session.Capture()), "new session accepts fresh work");
  SrfEngineRecoveryBudget recovery;
  std::atomic<int> accepted{0};
  std::vector<std::thread> recoveryCallers;
  for (int i = 0; i < 16; ++i)
    recoveryCallers.emplace_back([&] {
      if (recovery.TryAcquire()) ++accepted;
    });
  for (auto& worker : recoveryCallers)
    worker.join();
  Check(accepted == 3 && recovery.Exhausted(), "concurrent recovery cannot exceed three attempts");
  for (int i = 0; i < 100; ++i)
    Check(!recovery.TryAcquire(), "polling cannot reset exhausted recovery");
  recovery.Reset();
  Check(!recovery.Exhausted() && recovery.TryAcquire(),
        "successful readiness permits a new recovery episode");
  Check(kSrfRecoveryBackoffMs[0] < kSrfRecoveryBackoffMs[1] &&
            kSrfRecoveryBackoffMs[1] < kSrfRecoveryBackoffMs[2],
        "recovery delays increase");
  TestChineseHalfwidth();
  TestGameInputPolicy();
  TestClipboardQuickPolicy();
  TestInputModePolicy();
  TestCandidateLayoutPolicy();
  TestCandidateResultStability();
  TestPrivacySensitiveContext();
  std::cout << "TSF policy tests passed\n";
  return 0;
}
