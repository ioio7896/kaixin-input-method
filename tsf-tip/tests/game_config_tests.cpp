#include <windows.h>
#include <cstdlib>
#include <cwchar>
#include <iostream>
#include <string>
#include "game_field_registry.h"
#include "game_rules.generated.h"
#include "ime_config.h"

extern "C" void SrfTip_BackgroundWorkerAddRef() {
}
extern "C" void SrfTip_BackgroundWorkerRelease() {
}

static bool TestFieldRegistry() {
  // Use a newly-created volatile key outside the actual game settings tree.
  const auto path = L"Software\\KaixinFieldTest_" + std::to_wstring(GetCurrentProcessId()) + L"_" +
                    std::to_wstring(GetTickCount64());
  HKEY key = nullptr;
  DWORD disposition = 0;
  const auto status =
      RegCreateKeyExW(HKEY_CURRENT_USER, path.c_str(), 0, nullptr, REG_OPTION_VOLATILE,
                      KEY_SET_VALUE, nullptr, &key, &disposition);
  if (status != ERROR_SUCCESS) return false;
  if (disposition != REG_CREATED_NEW_KEY) {
    RegCloseKey(key);
    return false;
  }
  constexpr std::uint64_t chat = 0x100000001ULL, search = 0x200000001ULL, legacy = 42;
  bool ok = RegSetValueExW(key, L"FieldSignature", 0, REG_QWORD,
                           reinterpret_cast<const BYTE*>(&legacy), sizeof(legacy)) == ERROR_SUCCESS;
  RegCloseKey(key);
  // Every read below reopens the key through the same path used on a fresh TIP activation.
  ok = ok && SrfReadGameFieldProfile(path, legacy) == 1 &&
       SrfReadGameFieldProfile(path, chat) == 0 && SrfWriteGameFieldProfile(path, chat, 1) &&
       SrfWriteGameFieldProfile(path, search, 0x22) && SrfReadGameFieldProfile(path, chat) == 1 &&
       SrfReadGameFieldProfile(path, search) == 0x22;
  ok = ok && SrfWriteGameFieldProfile(path, chat, 0x13) &&
       SrfReadGameFieldProfile(path, chat) == 0x13 &&
       SrfReadGameFieldProfile(path, search) == 0x22 && SrfReadGameFieldProfile(path, legacy) == 1;
  ok = ok && SrfWriteGameFieldProfile(path, legacy, 0x24) &&
       SrfReadGameFieldProfile(path, legacy) == 0x24 && SrfReadGameFieldProfile(path, chat) == 0x13;
  return RegDeleteKeyW(HKEY_CURRENT_USER, path.c_str()) == ERROR_SUCCESS && ok;
}

static bool TestBuiltinGameRules() {
  auto hasProcess = [](const wchar_t* expected) {
    for (const auto* entry : SrfGameRules::BUILTIN_GAME_PROCESSES) {
      if (_wcsicmp(entry, expected) == 0) return true;
    }
    return false;
  };
  auto hasClass = [](const wchar_t* expected) {
    for (const auto* entry : SrfGameRules::BUILTIN_GAME_CLASSES) {
      if (_wcsicmp(entry, expected) == 0) return true;
    }
    return false;
  };

  if (hasProcess(L"bf*.exe") || hasProcess(L"fc*.exe") || hasProcess(L"poe*.exe")) return false;
  for (const wchar_t* expected : {L"bf1.exe", L"bf4.exe", L"bfv.exe", L"bf2042.exe", L"fc24.exe",
                                  L"fc25.exe", L"fc26.exe", L"pathofexile*.exe", L"eafc*.exe"}) {
    if (!hasProcess(expected)) return false;
  }
  if (hasClass(L"GLFW30") || hasClass(L"SDL_app")) return false;
  for (const wchar_t* expected :
       {L"UnityWndClass", L"UnrealWindow", L"Valve001", L"LaunchUnrealUWindowsClient"}) {
    if (!hasClass(expected)) return false;
  }
  return true;
}

int main() {
  if (!TestBuiltinGameRules()) {
    std::cerr << "Builtin game rules verification failed\n";
    return 1;
  }
  if (!TestFieldRegistry()) {
    std::cerr << "Game input field registry round trip failed\n";
    return 1;
  }
  wchar_t directory[MAX_PATH] = {}, file[MAX_PATH] = {};
  if (!GetTempPathW(MAX_PATH, directory) || !GetTempFileNameW(directory, L"kxg", 0, file)) return 1;
  const char* modes[] = {"manual", "passthrough", "chinese", "auto_text"};
  const SrfGameInputMode expected[] = {SrfGameInputMode::Manual, SrfGameInputMode::Passthrough,
                                       SrfGameInputMode::Chinese, SrfGameInputMode::AutoText};
  const char* rightKeys[] = {"", "game_right_shift=chat\r\n", "game_right_shift=off\r\n",
                             "game_right_shift=manual\r\n"};
  const SrfGameShiftMode rightModes[] = {SrfGameShiftMode::Manual, SrfGameShiftMode::Chat,
                                         SrfGameShiftMode::Off, SrfGameShiftMode::Manual};
  SrfUIStyle preview = {};
  bool ok = LoadCandidatePreviewStyle(
      "[style]\ncandidate_horizontal=1\ncandidate_horizontal_count=8\ncandidate_page_size=7\n"
      "candidate_font_size=21\nshow_corrected_reading=1\n[correction]\nremember=0\n", &preview) &&
      preview.candidateHorizontal && preview.candidateHorizontalCount == 8 &&
      preview.candidatePageSize == 7 && preview.candidateFontSize == 21 &&
      preview.showCorrectedReading && !preview.rememberCorrection &&
      !LoadCandidatePreviewStyle("", &preview);

  for (int i = 0; i < 4; ++i) {
    const std::string ini =
        std::string(
            "[compatibility]\r\ngame_status_duration_ms=2400\r\ngame_status_scale_percent="
            "150\r\ngame_shift_toggle=1\r\ngame_input_mode=") +
        modes[i] + "\r\n" + rightKeys[i] + "[input]\r\nchinese_halfwidth=" + (i % 2 ? "1" : "0") +
        "\r\n[app:mygame.exe]\r\ngame_profile=compact\r\ngame_input_mode=" + modes[i] +
        "\r\ncommit_transport=clipboard_paste\r\noverlay_anchor=bottom_left\r\n"
        "game_enter_behavior=stay\r\ngame_auto_uia=0\r\ngame_status_indicator=0\r\n"
        "game_shift_toggle=0\r\ngame_enter_select_candidate=0\r\n"
        "game_chat_open_key=Enter\r\ngame_chat_close_key=Escape\r\noverlay_force_ui=1\r\n";
    HANDLE handle =
        CreateFileW(file, GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    DWORD written = 0;
    if (handle == INVALID_HANDLE_VALUE) {
      ok = false;
      break;
    }
    const bool saved =
        WriteFile(handle, ini.data(), static_cast<DWORD>(ini.size()), &written, nullptr) &&
        written == ini.size();
    CloseHandle(handle);
    if (!saved) {
      ok = false;
      break;
    }
    const auto config = LoadSrfConfigFromPath(file);
    const auto* app = FindAppOptions(config, L"mygame.exe");
    ok = ok && config.input.chineseHalfwidth == (i % 2 != 0) &&
         config.compatibility.gameInputMode == expected[i] && app && app->hasGameInputMode &&
         app->gameInputMode == expected[i] && app->hasCommitTransport &&
         app->commitTransport == SrfCommitTransport::ClipboardPaste &&
         app->overlayAnchor == SrfOverlayAnchor::BottomLeft && config.input.gameModeHotkey.enabled;
    ok = ok && app && app->hasGameEnterSelectCandidate && !app->gameEnterSelectCandidate &&
         config.compatibility.gameEnterSelectCandidate && app->hasGameEnterBehavior &&
         app->gameEnterBehavior == SrfGameEnterBehavior::Stay && app->hasGameAutoUia &&
         !app->gameAutoUia && app->hasGameStatusIndicator && !app->gameStatusIndicator &&
         app->gameRightShift == SrfGameShiftMode::Chat && app->gameChatOpenKey.enabled &&
         app->gameChatOpenKey.vk == VK_RETURN && app->gameChatOpenKey.modifiers == 0 &&
         app->gameChatCloseKey.enabled && app->gameChatCloseKey.vk == VK_ESCAPE &&
         app->overlayForceUi && config.compatibility.gameAutoUia &&
         !config.compatibility.gameStatusIndicator &&
         config.compatibility.gameRightShift == rightModes[i] &&
         config.compatibility.gameStatusDurationMs == 2400 &&
         config.compatibility.gameStatusScalePercent == 150 &&
         config.compatibility.gameEnterBehavior == SrfGameEnterBehavior::Auto;
  }
  HANDLE empty =
      CreateFileW(file, GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (empty == INVALID_HANDLE_VALUE)
    ok = false;
  else {
    CloseHandle(empty);
    const auto defaults = LoadSrfConfigFromPath(file);
    ok = ok && defaults.compatibility.gameInputMode == SrfGameInputMode::AutoText &&
         defaults.compatibility.gameRightShift == SrfGameShiftMode::Chat;
  }
  DeleteFileW(file);
  if (!ok) {
    std::cerr << "Game configuration test failed\n";
    return 1;
  }
  std::cout << "Game configuration tests passed\n";
  return 0;
}
