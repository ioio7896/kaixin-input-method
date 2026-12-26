#include "background_worker.h"
#include "ime_config.h"
#include "kaixin_tip_ffi.h"
#include "overlapped_io.h"

#include "config_schema.h"

#include <windows.h>
#include <msctf.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cwchar>
#include <cwctype>
#include <limits>
#include <mutex>
#include <string>
#include <thread>
#include <utility>
#include <vector>

void LoadSkinFileFromConfigDir(SrfConfig& config, const std::filesystem::path& configDir);
extern "C" void SrfTip_BackgroundWorkerAddRef();
extern "C" void SrfTip_BackgroundWorkerRelease();

namespace {

static_assert(sizeof(wchar_t) == sizeof(uint16_t), "Windows UTF-16 wchar_t expected");

constexpr wchar_t kConfigFileName[] = L"kaixin.ini";
constexpr wchar_t kLocalConfigSubdir[] = L"kaixin";
constexpr DWORD kConfigWatchFallbackIntervalMs = 30000;
constexpr DWORD kConfigWatchDebounceMs = 80;

struct ConfigCache {
  std::mutex mutex;
  SrfConfig config = {};
  std::filesystem::path path;
  std::filesystem::file_time_type writeTime = {};
  bool hasWriteTime = false;
  uint64_t version = 0;
  bool initialized = false;
};

void AssignUtf16Sink(void* ctx, const uint16_t* data, size_t len) {
  if (!ctx) return;
  auto* out = static_cast<std::wstring*>(ctx);
  if (data && len > 0) {
    out->assign(reinterpret_cast<const wchar_t*>(data), len);
  } else {
    out->clear();
  }
}

struct IniDocHandle {
  std::filesystem::path path;
  KxIniDoc* doc = nullptr;

  IniDocHandle() = default;
  explicit IniDocHandle(const std::filesystem::path& p) : path(p) {
    const std::wstring raw = path.wstring();
    if (!raw.empty()) {
      doc = kx_tip_ini_load(reinterpret_cast<const uint16_t*>(raw.data()), raw.size());
    }
  }
  ~IniDocHandle() {
    if (doc) kx_tip_ini_free(doc);
  }
  IniDocHandle(const IniDocHandle&) = delete;
  IniDocHandle& operator=(const IniDocHandle&) = delete;
};

ConfigCache& GetConfigCache() {
  static ConfigCache cache;
  return cache;
}

std::atomic<uint64_t>& GetConfigVersionAtomic() {
  static std::atomic<uint64_t> version{0};
  return version;
}

std::wstring ToLower(std::wstring value) {
  std::transform(value.begin(), value.end(), value.begin(), towlower);
  return value;
}

std::wstring Trim(const std::wstring& value) {
  const auto first = value.find_first_not_of(L" \t\r\n");
  if (first == std::wstring::npos) return {};
  const auto last = value.find_last_not_of(L" \t\r\n");
  return value.substr(first, last - first + 1);
}

thread_local const IniDocHandle* g_activeIniDocument = nullptr;

struct ActiveIniDocumentScope {
  explicit ActiveIniDocumentScope(const std::filesystem::path& path)
      : owned(path), previous(g_activeIniDocument) {
    g_activeIniDocument = &owned;
  }
  ActiveIniDocumentScope(const std::filesystem::path& path, const std::string& ini)
      : previous(g_activeIniDocument) {
    owned.path = path;
    owned.doc = kx_tip_ini_parse_bytes(reinterpret_cast<const uint8_t*>(ini.data()), ini.size());
    g_activeIniDocument = &owned;
  }
  ~ActiveIniDocumentScope() { g_activeIniDocument = previous; }
  ActiveIniDocumentScope(const ActiveIniDocumentScope&) = delete;
  ActiveIniDocumentScope& operator=(const ActiveIniDocumentScope&) = delete;

  IniDocHandle owned;
  const IniDocHandle* previous = nullptr;
};

bool ActiveIniDocumentMatches(const std::filesystem::path& path) {
  return g_activeIniDocument && g_activeIniDocument->path == path;
}

bool ParseBool(const std::wstring& value, bool fallback) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"1" || lowered == L"true" || lowered == L"yes" || lowered == L"on") return true;
  if (lowered == L"0" || lowered == L"false" || lowered == L"no" || lowered == L"off") return false;
  return fallback;
}

UINT ParseUInt(const std::wstring& value, UINT fallback) {
  const std::wstring trimmed = Trim(value);
  if (trimmed.empty()) return fallback;
  wchar_t* end = nullptr;
  const unsigned long parsed = wcstoul(trimmed.c_str(), &end, 10);
  if (!end || *end != L'\0') return fallback;
  return static_cast<UINT>(parsed);
}

bool TryParseInt(const std::wstring& value, int* output) {
  if (!output) return false;
  const std::wstring trimmed = Trim(value);
  if (trimmed.empty()) return false;
  wchar_t* end = nullptr;
  const long parsed = wcstol(trimmed.c_str(), &end, 10);
  if (!end || *end != L'\0' || parsed < (std::numeric_limits<int>::min)() ||
      parsed > (std::numeric_limits<int>::max)()) {
    return false;
  }
  *output = static_cast<int>(parsed);
  return true;
}

UINT HotkeyVkFromToken(const std::wstring& token) {
  if (token.size() == 1) {
    const wchar_t ch = towupper(token[0]);
    if ((ch >= L'A' && ch <= L'Z') || (ch >= L'0' && ch <= L'9')) return static_cast<UINT>(ch);
  }
  if (token.size() >= 2 && token[0] == L'f') {
    wchar_t* end = nullptr;
    const unsigned long parsed = wcstoul(token.c_str() + 1, &end, 10);
    if (end && *end == L'\0' && parsed >= 1 && parsed <= 24) {
      return VK_F1 + static_cast<UINT>(parsed - 1);
    }
  }
  if (token == L"space") return VK_SPACE;
  if (token == L"tab") return VK_TAB;
  if (token == L"enter" || token == L"return") return VK_RETURN;
  if (token == L"esc" || token == L"escape") return VK_ESCAPE;
  if (token == L"comma" || token == L",") return VK_OEM_COMMA;
  if (token == L"period" || token == L"dot" || token == L".") return VK_OEM_PERIOD;
  if (token == L"slash" || token == L"/") return VK_OEM_2;
  if (token == L"semicolon" || token == L";") return VK_OEM_1;
  if (token == L"quote" || token == L"apostrophe" || token == L"'") return VK_OEM_7;
  if (token == L"minus" || token == L"-") return VK_OEM_MINUS;
  if (token == L"equal" || token == L"equals" || token == L"=") return VK_OEM_PLUS;
  return 0;
}

bool TryParseHotkey(const std::wstring& value, UINT defaultVk, UINT defaultModifiers,
                    SrfHotkeyOptions* out) {
  if (!out) return false;
  const std::wstring lowered = ToLower(Trim(value));
  out->enabled = true;
  out->vk = defaultVk;
  out->modifiers = defaultModifiers;
  if (lowered.empty() || lowered == L"none" || lowered == L"disabled" || lowered == L"off" ||
      lowered == L"\u5173\u95ed") {
    out->enabled = false;
    return true;
  }

  UINT vk = 0;
  UINT modifiers = 0;
  bool sawKey = false;
  std::wstring token;
  std::wstring normalized = lowered;
  std::replace(normalized.begin(), normalized.end(), L'_', L'+');
  std::replace(normalized.begin(), normalized.end(), L'-', L'+');
  normalized.push_back(L'+');

  for (const wchar_t ch : normalized) {
    if (ch != L'+') {
      token.push_back(ch);
      continue;
    }
    token = Trim(token);
    if (token.empty()) continue;
    if (token == L"ctrl" || token == L"control") {
      modifiers |= TF_MOD_CONTROL;
    } else if (token == L"alt") {
      modifiers |= TF_MOD_ALT;
    } else if (token == L"shift") {
      modifiers |= TF_MOD_SHIFT;
    } else {
      if (sawKey) return true;
      vk = HotkeyVkFromToken(token);
      if (vk == 0) return true;
      sawKey = true;
    }
    token.clear();
  }
  if (!sawKey) vk = defaultVk;
  out->vk = vk;
  out->modifiers = modifiers == 0 ? defaultModifiers : modifiers;
  return true;
}

UINT ParseCnEnHotkey(const std::wstring& value, UINT fallback) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"both" || lowered.empty()) return 0;
  if (lowered == L"ctrl_shift" || lowered == L"shift") return 1;
  if (lowered == L"ctrl_space") return 2;
  if (lowered == L"none" || lowered == L"disabled" || lowered == L"off") return 3;
  return fallback;
}

SrfHotkeyScope ParseHotkeyScope(const std::wstring& value, SrfHotkeyScope fallback) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"global") return SrfHotkeyScope::Global;
  if (lowered == L"text_only" || lowered == L"text-only" || lowered == L"text") {
    return SrfHotkeyScope::TextOnly;
  }
  if (lowered == L"disabled_in_game" || lowered == L"disabled-in-game" ||
      lowered == L"game_passthrough" || lowered == L"game-passthrough") {
    return SrfHotkeyScope::DisabledInGame;
  }
  if (lowered == L"per_app" || lowered == L"per-app") return SrfHotkeyScope::PerApp;
  return fallback;
}

std::wstring ReadExplicitIniString(const std::filesystem::path& path, const wchar_t* section,
                                   const wchar_t* key, const wchar_t* fallback = L"") {
  const std::wstring fallbackStr(fallback ? fallback : L"");
  if (!section || !key) return fallbackStr;
  const size_t sectionLen = wcslen(section);
  const size_t keyLen = wcslen(key);
  std::wstring value;
  bool found = false;
  if (ActiveIniDocumentMatches(path)) {
    if (g_activeIniDocument->doc) {
      found = kx_tip_ini_get(g_activeIniDocument->doc, reinterpret_cast<const uint16_t*>(section),
                             sectionLen, reinterpret_cast<const uint16_t*>(key), keyLen,
                             AssignUtf16Sink, &value);
    }
  } else {
    const std::wstring rawPath = path.wstring();
    if (!rawPath.empty()) {
      found = kx_tip_ini_read_value_from_file(
          reinterpret_cast<const uint16_t*>(rawPath.data()), rawPath.size(),
          reinterpret_cast<const uint16_t*>(section), sectionLen,
          reinterpret_cast<const uint16_t*>(key), keyLen, AssignUtf16Sink, &value);
    }
  }
  return found ? value : fallbackStr;
}

std::wstring ReadIniString(const std::filesystem::path& path, const wchar_t* section,
                           const wchar_t* key, const wchar_t* fallback = L"") {
  if (const auto* canonical = SrfConfigSchema::DefaultValue(section, key)) fallback = canonical;
  return ReadExplicitIniString(path, section, key, fallback);
}

std::string ReadStyleValueUtf8(const std::filesystem::path& path, const wchar_t* key) {
  const auto wide = ReadIniString(path, L"style", key);
  if (wide.empty()) return {};
  const auto length = static_cast<int>(wide.size());
  const int bytes =
      WideCharToMultiByte(CP_UTF8, 0, wide.data(), length, nullptr, 0, nullptr, nullptr);
  std::string result(bytes, '\0');
  if (bytes)
    WideCharToMultiByte(CP_UTF8, 0, wide.data(), length, result.data(), bytes, nullptr, nullptr);
  return result;
}

// 候选字体可为绝对路径，需大于默认 ReadIniString 的 512 缓冲。
std::wstring ReadIniStringLong(const std::filesystem::path& path, const wchar_t* section,
                               const wchar_t* key, const wchar_t* fallback = L"") {
  return ReadIniString(path, section, key, fallback);
}

std::vector<std::wstring> ReadIniSectionNames(const std::filesystem::path& path) {
  std::vector<std::wstring> names;
  auto collectSections = [&names](const KxIniDoc* doc) {
    if (!doc) return;
    const size_t count = kx_tip_ini_section_count(doc);
    names.reserve(count);
    for (size_t i = 0; i < count; ++i) {
      std::wstring sectionName;
      if (kx_tip_ini_section_name(doc, i, AssignUtf16Sink, &sectionName)) {
        names.push_back(std::move(sectionName));
      }
    }
  };
  if (ActiveIniDocumentMatches(path)) {
    collectSections(g_activeIniDocument->doc);
  } else {
    IniDocHandle loaded(path);
    collectSections(loaded.doc);
  }
  return names;
}

std::vector<std::wstring> ReadIniList(const std::filesystem::path& path, const wchar_t* section,
                                      const wchar_t* key) {
  const std::wstring raw = ReadIniString(path, section, key);
  std::vector<std::wstring> out;
  size_t start = 0;
  while (start <= raw.size()) {
    const size_t comma = raw.find(L',', start);
    std::wstring token =
        Trim(raw.substr(start, comma == std::wstring::npos ? std::wstring::npos : comma - start));
    if (!token.empty()) out.push_back(token);
    if (comma == std::wstring::npos) break;
    start = comma + 1;
  }
  return out;
}

void AppendDefaultGameProcessPatterns(std::vector<std::wstring>& list) {
  const wchar_t* defaults[] = {
      L"cs2.exe",
      L"dota2.exe",
      L"valorant-win64-shipping.exe",
      L"fortniteclient-win64-shipping.exe",
      L"league of legends.exe",
      L"eldenring.exe",
      L"genshinimpact.exe",
      L"yuanshen.exe",
      L"starrail.exe",
      L"zenlesszonezero.exe",
      L"r5apex.exe",
      L"overwatch.exe",
      L"wow.exe",
      L"ffxiv_dx11.exe",
      L"destiny2.exe",
      L"helldivers2.exe",
      L"cyberpunk2077.exe",
      L"blackmythwukong-win64-shipping.exe",
      L"palworld-win64-shipping.exe",
      L"pubg*.exe",
      L"tarkov.exe",
      L"escapefromtarkov.exe",
      L"rainbowsix.exe",
      L"rainbowsix_vulkan.exe",
      L"gta5.exe",
      L"rdr2.exe",
      L"warframe.x64.exe",
      L"pathofexile*.exe",
      L"diablo iv.exe",
      L"sekiro.exe",
      L"armoredcore6.exe",
      L"monsterhunterworld.exe",
      L"tekken8.exe",
      L"streetfighter6.exe",
      L"*-win64-shipping.exe",
  };
  for (const wchar_t* value : defaults) {
    const bool exists = std::any_of(list.begin(), list.end(), [&](const std::wstring& item) {
      return _wcsicmp(item.c_str(), value) == 0;
    });
    if (!exists) list.push_back(value);
  }
}

std::filesystem::path ModuleDir() {
  HMODULE module = nullptr;
  if (!GetModuleHandleExW(
          GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
          reinterpret_cast<LPCWSTR>(&ResolveSrfConfigPath), &module) ||
      !module) {
    return {};
  }

  wchar_t path[MAX_PATH] = {};
  if (!GetModuleFileNameW(module, path, MAX_PATH)) return {};
  return std::filesystem::path(path).parent_path();
}

std::filesystem::path LocalConfigPath() {
  wchar_t localAppData[MAX_PATH] = {};
  DWORD len = GetEnvironmentVariableW(L"LOCALAPPDATA", localAppData, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) return {};
  return std::filesystem::path(localAppData) / kLocalConfigSubdir / kConfigFileName;
}

std::filesystem::path UnredirectedLocalConfigPath() {
  wchar_t userProfile[MAX_PATH] = {};
  DWORD len = GetEnvironmentVariableW(L"USERPROFILE", userProfile, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) return {};
  return std::filesystem::path(userProfile) / L"AppData" / L"Local" / kLocalConfigSubdir /
         kConfigFileName;
}

std::filesystem::path ModuleConfigPath() {
  return ModuleDir() / kConfigFileName;
}

std::filesystem::path ResolveSrfConfigPathInternal() {
  std::error_code ec;
  const std::filesystem::path local = LocalConfigPath();
  if (!local.empty() && std::filesystem::exists(local, ec) && !ec) return local;

  ec.clear();
  const std::filesystem::path profileLocal = UnredirectedLocalConfigPath();
  if (!profileLocal.empty() && std::filesystem::exists(profileLocal, ec) && !ec) {
    return profileLocal;
  }

  ec.clear();
  const std::filesystem::path module = ModuleConfigPath();
  if (!module.empty() && std::filesystem::exists(module, ec) && !ec) return module;

  return module;
}

// 皮肤文件/目录路径安全策略（避免在 IME 线程上访问不可达网络路径导致卡死）：
// - 拒绝 UNC/网络路径：\\server\share\... 以及 \\?\UNC\...
// - 绝对路径仅允许本地盘符（C:\... 或 \\?\C:\...）
// - 相对路径允许（将由上层解析到本地 roots）
bool IsAllowedLocalSkinPath(const std::filesystem::path& path) {
  if (path.empty()) return false;
  const std::wstring raw = path.wstring();
  if (raw.empty()) return false;
  return kx_tip_is_allowed_local_skin_path(reinterpret_cast<const uint16_t*>(raw.data()),
                                           raw.size());
}

SrfThemeMode ParseTheme(const std::filesystem::path& path) {
  const std::wstring v =
      ToLower(Trim(ReadIniString(path, SrfConfigSchema::section::kStyle,
                                 SrfConfigSchema::key::kTheme, SrfConfigSchema::defaults::kTheme)));
  if (v == L"light") return SrfThemeMode::Light;
  if (v == L"dark") return SrfThemeMode::Dark;
  if (v == L"high_contrast" || v == L"highcontrast" || v == L"hc")
    return SrfThemeMode::HighContrast;
  return SrfThemeMode::Auto;
}

SrfCandidateMaterial ParseCandidateMaterial(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"solid") return SrfCandidateMaterial::Solid;
  if (lowered == L"gradient") return SrfCandidateMaterial::Gradient;
  if (lowered == L"mist" || lowered == L"frosted" || lowered == L"acrylic") {
    return SrfCandidateMaterial::Mist;
  }
  return SrfCandidateMaterial::Auto;
}

SrfCandidateDensity ParseCandidateDensity(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"compact") return SrfCandidateDensity::Compact;
  if (lowered == L"comfortable" || lowered == L"comfort" || lowered == L"spacious") {
    return SrfCandidateDensity::Comfortable;
  }
  return SrfCandidateDensity::Standard;
}

SrfCandidateLayoutVariant ParseCandidateLayoutVariant(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"compact") return SrfCandidateLayoutVariant::Compact;
  if (lowered == L"card" || lowered == L"cards") return SrfCandidateLayoutVariant::Card;
  return SrfCandidateLayoutVariant::Classic;
}

SrfFullscreenPolicy ParseFullscreenPolicy(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"hide_ui" || lowered == L"hide-ui" || lowered == L"hideui" ||
      lowered == L"hide" || lowered == L"1") {
    return SrfFullscreenPolicy::HideUi;
  }
  if (lowered == L"off" || lowered == L"disabled" || lowered == L"disable" || lowered == L"none" ||
      lowered == L"0") {
    return SrfFullscreenPolicy::Off;
  }
  if (lowered == L"ascii" || lowered == L"english" || lowered == L"en" || lowered == L"2") {
    return SrfFullscreenPolicy::Ascii;
  }
  if (lowered == L"show_ui" || lowered == L"show-ui" || lowered == L"showui" ||
      lowered == L"show" || lowered == L"overlay" || lowered == L"candidate" ||
      lowered == L"candidate_ui" || lowered == L"3") {
    return SrfFullscreenPolicy::ShowUi;
  }
  return SrfFullscreenPolicy::Off;
}

SrfCommitTransport ParseCommitTransport(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"auto" || lowered == L"game_auto" || lowered == L"game-auto" ||
      lowered == L"compat_auto" || lowered == L"compat-auto") {
    return SrfCommitTransport::Auto;
  }
  if (lowered == L"clipboard_paste" || lowered == L"clipboard-paste" || lowered == L"clipboard" ||
      lowered == L"paste" || lowered == L"ctrl_v" || lowered == L"ctrl-v" || lowered == L"1") {
    return SrfCommitTransport::ClipboardPaste;
  }
  if (lowered == L"unicode_sendinput" || lowered == L"unicode-sendinput" || lowered == L"unicode" ||
      lowered == L"sendinput" || lowered == L"send_input" || lowered == L"2") {
    return SrfCommitTransport::UnicodeSendInput;
  }
  return SrfCommitTransport::Tsf;
}

bool ParseGameCompactProfile(const std::wstring& value) {
  const std::wstring lowered = ToLower(Trim(value));
  return lowered == L"1" || lowered == L"true" || lowered == L"yes" || lowered == L"on" ||
         lowered == L"game" || lowered == L"compact" || lowered == L"game_compact" ||
         lowered == L"game-compact";
}

bool TryParseOverlayAnchor(const std::wstring& value, SrfOverlayAnchor* output) {
  if (!output) return false;
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered.empty()) return false;
  if (lowered == L"auto" || lowered == L"default") {
    *output = SrfOverlayAnchor::Auto;
  } else if (lowered == L"caret" || lowered == L"cursor") {
    *output = SrfOverlayAnchor::Caret;
  } else if (lowered == L"top_left" || lowered == L"top-left") {
    *output = SrfOverlayAnchor::TopLeft;
  } else if (lowered == L"top_center" || lowered == L"top-center") {
    *output = SrfOverlayAnchor::TopCenter;
  } else if (lowered == L"top_right" || lowered == L"top-right") {
    *output = SrfOverlayAnchor::TopRight;
  } else if (lowered == L"bottom_left" || lowered == L"bottom-left") {
    *output = SrfOverlayAnchor::BottomLeft;
  } else if (lowered == L"bottom_center" || lowered == L"bottom-center") {
    *output = SrfOverlayAnchor::BottomCenter;
  } else if (lowered == L"bottom_right" || lowered == L"bottom-right") {
    *output = SrfOverlayAnchor::BottomRight;
  } else {
    return false;
  }
  return true;
}

bool TryParseOverlayBackend(const std::wstring& value, SrfOverlayBackend* output) {
  if (!output) return false;
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered.empty()) return false;
  if (lowered == L"auto" || lowered == L"default") {
    *output = SrfOverlayBackend::Auto;
  } else if (lowered == L"in_process" || lowered == L"in-process" || lowered == L"local" ||
             lowered == L"tip") {
    *output = SrfOverlayBackend::InProcess;
  } else if (lowered == L"external" || lowered == L"out_of_process" ||
             lowered == L"out-of-process" || lowered == L"helper") {
    *output = SrfOverlayBackend::External;
  } else {
    return false;
  }
  return true;
}

bool TryNormalizeOverlayMonitor(const std::wstring& value, std::wstring* output) {
  if (!output) return false;
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered.empty()) return false;
  if (lowered == L"auto" || lowered == L"primary") {
    *output = lowered;
    return true;
  }
  int index = -1;
  if (!TryParseInt(lowered, &index) || index < 0 || index > 31) return false;
  *output = std::to_wstring(index);
  return true;
}

std::wstring ParseLearningSensitivity(const std::wstring& value, const std::wstring& fallback) {
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered == L"conservative" || lowered == L"standard" || lowered == L"aggressive") {
    return lowered;
  }
  return fallback;
}

bool TryParseFocusPolicy(const std::wstring& value, SrfFocusPolicy* out) {
  if (!out) return false;
  const std::wstring lowered = ToLower(Trim(value));
  if (lowered.empty()) return false;
  if (lowered == L"normal" || lowered == L"default" || lowered == L"global" || lowered == L"off" ||
      lowered == L"0") {
    *out = SrfFocusPolicy::Normal;
    return true;
  }
  if (lowered == L"strict" || lowered == L"stable" || lowered == L"safe" ||
      lowered == L"focus_strict") {
    *out = SrfFocusPolicy::Strict;
    return true;
  }
  if (lowered == L"window" || lowered == L"window_only" || lowered == L"window-only" ||
      lowered == L"context_window" || lowered == L"focus_window") {
    *out = SrfFocusPolicy::Window;
    return true;
  }
  return false;
}

void LoadStyle(const std::filesystem::path& path, SrfConfig& config) {
  config.style.inlinePreedit = ParseBool(
      ReadIniString(path, L"style", L"inline_preedit", config.style.inlinePreedit ? L"1" : L"0"),
      config.style.inlinePreedit);
  config.style.enhancedPosition =
      ParseBool(ReadIniString(path, L"style", L"enhanced_position",
                              config.style.enhancedPosition ? L"1" : L"0"),
                config.style.enhancedPosition);
  config.style.pagingOnScroll = ParseBool(
      ReadIniString(path, L"style", L"paging_on_scroll", config.style.pagingOnScroll ? L"1" : L"0"),
      config.style.pagingOnScroll);
  config.style.candidateAbbreviateLength =
      ParseUInt(ReadIniString(path, L"style", L"candidate_abbreviate_length", L"64"),
                config.style.candidateAbbreviateLength);
  config.style.candidateFontSize =
      std::clamp(ParseUInt(ReadIniString(path, L"style", L"candidate_font_size", L"16"),
                           config.style.candidateFontSize),
                 14u, 28u);
  config.style.candidateOpacity =
      std::clamp(ParseUInt(ReadIniString(path, L"style", L"candidate_opacity", L"100"),
                           config.style.candidateOpacity),
                 90u, 100u);
  config.style.candidateReduceMotion =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kStyle,
                              SrfConfigSchema::key::kCandidateReduceMotion,
                              config.style.candidateReduceMotion ? L"1" : L"0"),
                config.style.candidateReduceMotion);
  config.style.candidateFontFile =
      Trim(ReadIniStringLong(path, L"style", L"candidate_font_file", L"Microsoft YaHei"));
  if (config.style.candidateFontFile.empty()) {
    config.style.candidateFontFile = L"Microsoft YaHei";
  }
  config.style.candidateFontWeight = std::clamp(
      static_cast<int>(ParseUInt(ReadIniString(path, L"style", L"candidate_font_weight", L"500"),
                                 static_cast<UINT>(std::max(1, config.style.candidateFontWeight)))),
      300, 700);
  config.style.candidateSelectedFontWeight =
      std::clamp(static_cast<int>(ParseUInt(
                     ReadIniString(path, L"style", L"candidate_selected_font_weight", L"600"),
                     static_cast<UINT>(std::max(1, config.style.candidateSelectedFontWeight)))),
                 400, 800);
  config.style.candidateLabelFontWeight =
      std::clamp(static_cast<int>(ParseUInt(
                     ReadIniString(path, L"style", L"candidate_label_font_weight", L"600"),
                     static_cast<UINT>(std::max(1, config.style.candidateLabelFontWeight)))),
                 400, 800);
  config.style.candidateChipFontWeight =
      std::clamp(static_cast<int>(ParseUInt(
                     ReadIniString(path, L"style", L"candidate_chip_font_weight", L"500"),
                     static_cast<UINT>(std::max(1, config.style.candidateChipFontWeight)))),
                 350, 700);
  config.style.candidateSkinFile = Trim(ReadIniStringLong(
      path, SrfConfigSchema::section::kStyle, SrfConfigSchema::key::kCandidateSkinFile,
      SrfConfigSchema::defaults::kCandidateSkinFile));
  const auto horizontal = ReadStyleValueUtf8(path, L"candidate_horizontal");
  const auto pageSize = ReadStyleValueUtf8(path, L"candidate_page_size");
  config.style.candidateHorizontal = srf_candidate_horizontal(
      reinterpret_cast<const uint8_t*>(horizontal.data()), horizontal.size());
  config.style.candidatePageSize = static_cast<UINT>(
      srf_candidate_page_size(reinterpret_cast<const uint8_t*>(pageSize.data()), pageSize.size()));
  config.style.candidateHorizontalCount =
      std::clamp(ParseUInt(ReadIniString(path, L"style", L"candidate_horizontal_count", L"5"),
                           config.style.candidateHorizontalCount),
                 3u, 9u);
  config.style.candidateHorizontalCompact =
      ParseBool(ReadIniString(path, L"style", L"candidate_horizontal_compact",
                              config.style.candidateHorizontalCompact ? L"1" : L"0"),
                config.style.candidateHorizontalCompact);
  config.style.showCandidateReading =
      ParseBool(ReadIniString(path, L"style", L"show_candidate_reading", L"0"),
                config.style.showCandidateReading);
  config.style.showCandidateScore =
      ParseBool(ReadIniString(path, L"style", L"show_candidate_score", L"0"),
                config.style.showCandidateScore);
  config.style.showCorrectedReading =
      ParseBool(ReadIniString(path, L"style", L"show_corrected_reading", L"0"), false);
  config.style.rememberCorrection =
      ParseBool(ReadIniString(path, L"correction", L"remember", L"1"), true);
  config.style.highlightTypoCandidates =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kStyle,
                              SrfConfigSchema::key::kHighlightTypoCandidates, L"1"),
                config.style.highlightTypoCandidates);
  config.style.showCandidateSource =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kStyle,
                              SrfConfigSchema::key::kShowCandidateSource, L"0"),
                config.style.showCandidateSource);
  config.style.showModeInCandidateHeader =
      ParseBool(ReadIniString(path, L"style", L"show_mode_in_candidate_header", L"0"),
                config.style.showModeInCandidateHeader);
  config.style.candidateTopmost =
      ParseBool(ReadIniString(path, L"style", L"candidate_topmost",
                              config.style.candidateTopmost ? L"1" : L"0"),
                config.style.candidateTopmost);
  config.style.themeMode = ParseTheme(path);
  config.style.candidateMaterial = ParseCandidateMaterial(ReadIniString(
      path, SrfConfigSchema::section::kStyle, SrfConfigSchema::key::kCandidateMaterial,
      SrfConfigSchema::defaults::kCandidateMaterial));
  config.style.candidateDensity = ParseCandidateDensity(
      ReadIniString(path, SrfConfigSchema::section::kStyle, SrfConfigSchema::key::kCandidateDensity,
                    SrfConfigSchema::defaults::kCandidateDensity));
  const std::wstring verticalLayout =
      Trim(ReadIniString(path, SrfConfigSchema::section::kStyle,
                         SrfConfigSchema::key::kCandidateVerticalLayoutVariant, L""));
  const std::wstring horizontalLayout =
      Trim(ReadIniString(path, SrfConfigSchema::section::kStyle,
                         SrfConfigSchema::key::kCandidateHorizontalLayoutVariant, L""));
  const bool hasExplicitLayout = !verticalLayout.empty() || !horizontalLayout.empty();
  const SrfCandidateLayoutVariant explicitVerticalLayout = ParseCandidateLayoutVariant(
      verticalLayout.empty() ? SrfConfigSchema::defaults::kCandidateLayoutVariant : verticalLayout);
  const SrfCandidateLayoutVariant explicitHorizontalLayout = ParseCandidateLayoutVariant(
      horizontalLayout.empty() ? SrfConfigSchema::defaults::kCandidateHorizontalLayoutVariant
                               : horizontalLayout);
  config.style.candidateLayoutVariant =
      config.style.candidateHorizontal ? explicitHorizontalLayout : explicitVerticalLayout;
  const UINT configuredFontSize = config.style.candidateFontSize;
  const std::wstring configuredFontFile = config.style.candidateFontFile;
  const auto configuredMaterial = config.style.candidateMaterial;
  LoadSkinFileFromConfigDir(config, path.parent_path());
  if (configuredMaterial != SrfCandidateMaterial::Auto) {
    config.style.candidateMaterial = configuredMaterial;
    config.style.skinWindowBgTo = CLR_INVALID;
    config.style.skinHeaderBgTo = CLR_INVALID;
  }
  const UINT radius = std::min(
      ParseUInt(ReadIniString(path, L"style", L"candidate_corner_radius", L"0"), 0u), 20u);
  if (radius != 0) config.style.skinCornerRadius = static_cast<int>(radius);
  if (!ParseBool(ReadIniString(path, L"style", L"candidate_shadow", L"1"), true)) {
    config.style.skinShadowEnabled = false;
  }
  // Candidate font controls are explicit user preferences; skins must not
  // override values saved by settings.
  config.style.candidateFontSize = configuredFontSize;
  config.style.candidateFontFile = configuredFontFile;
  if (hasExplicitLayout) {
    config.style.candidateLayoutVariant =
        config.style.candidateHorizontal ? explicitHorizontalLayout : explicitVerticalLayout;
  }
}

void LoadEngine(const std::filesystem::path& path, SrfConfig& config) {
  config.engine.jianpin =
      ParseBool(ReadIniString(path, L"engine", L"jianpin", config.engine.jianpin ? L"1" : L"0"),
                config.engine.jianpin);
  config.engine.mixedPinyin = ParseBool(
      ReadIniString(path, L"engine", L"mixed_pinyin", config.engine.mixedPinyin ? L"1" : L"0"),
      config.engine.mixedPinyin);
  config.engine.mixedPinyinAggressive =
      ParseBool(ReadIniString(path, L"engine", L"mixed_pinyin_aggressive",
                              config.engine.mixedPinyinAggressive ? L"1" : L"0"),
                config.engine.mixedPinyinAggressive);
  config.engine.learningSensitivity =
      ParseLearningSensitivity(ReadIniString(path, L"engine", L"learning_sensitivity",
                                             config.engine.learningSensitivity.c_str()),
                               config.engine.learningSensitivity);
  config.engine.vAssist =
      ParseBool(ReadIniString(path, L"engine", L"v_assist", config.engine.vAssist ? L"1" : L"0"),
                config.engine.vAssist);
  config.engine.uMode =
      ParseBool(ReadIniString(path, L"engine", L"u_mode", config.engine.uMode ? L"1" : L"0"),
                config.engine.uMode);
  config.engine.retryOnFailure =
      ParseBool(ReadIniString(path, L"engine", L"retry_on_failure",
                              config.engine.retryOnFailure ? L"1" : L"0"),
                config.engine.retryOnFailure);
  config.engine.showStatusNotifications =
      ParseBool(ReadIniString(path, L"engine", L"show_status_notifications",
                              config.engine.showStatusNotifications ? L"1" : L"0"),
                config.engine.showStatusNotifications);
}

void LoadInput(const std::filesystem::path& path, SrfConfig& config) {
  config.input.defaultAscii =
      ParseBool(ReadIniString(path, L"input", L"default_ascii", L"0"), config.input.defaultAscii);
  config.input.defaultFullShape = ParseBool(
      ReadIniString(path, L"input", L"default_full_shape", L"0"), config.input.defaultFullShape);
  config.input.defaultChinesePunct =
      ParseBool(ReadIniString(path, L"input", L"default_chinese_punct", L"1"),
                config.input.defaultChinesePunct);
  config.input.defaultFuzzyPinyin =
      ParseBool(ReadIniString(path, L"input", L"default_fuzzy_pinyin", L"0"),
                config.input.defaultFuzzyPinyin);
  config.input.defaultDoublePinyin =
      ParseBool(ReadIniString(path, L"input", L"default_double_pinyin", L"0"),
                config.input.defaultDoublePinyin);
  const auto doubleSchema = ReadIniString(path, L"input", L"double_pinyin_schema", L"builtin");
  config.input.doubleDisplay = ReadIniString(path, L"input", L"double_pinyin_display", L"both");
  config.input.doubleSemicolon = doubleSchema == L"microsoft" || doubleSchema == L"sogou" ||
      doubleSchema == L"ziguang" || (doubleSchema == L"custom" &&
      ReadIniString(path, L"input", L"double_pinyin_custom", L"").find(L"=;") != std::wstring::npos);
  if (doubleSchema == L"xiaohe") config.input.doubleScheme = L"小鹤双拼";
  else if (doubleSchema == L"ziranma") config.input.doubleScheme = L"自然码";
  else if (doubleSchema == L"microsoft") config.input.doubleScheme = L"微软双拼";
  else if (doubleSchema == L"sogou") config.input.doubleScheme = L"搜狗双拼";
  else if (doubleSchema == L"abc") config.input.doubleScheme = L"智能 ABC";
  else if (doubleSchema == L"jiajia") config.input.doubleScheme = L"拼音加加";
  else if (doubleSchema == L"ziguang") config.input.doubleScheme = L"紫光双拼";
  else if (doubleSchema == L"gb2017") config.input.doubleScheme = L"国标双拼";
  else if (doubleSchema == L"custom") config.input.doubleScheme = L"自定义双拼";
  config.input.curlyPunct =
      ParseBool(ReadIniString(path, L"input", L"curly_punct", L"1"), config.input.curlyPunct);
  config.input.autoPairPunct = ParseBool(ReadIniString(path, L"input", L"auto_pair_punct", L"1"),
                                         config.input.autoPairPunct);
  config.input.numberFullwidth = ParseBool(ReadIniString(path, L"input", L"number_fullwidth", L"0"),
                                           config.input.numberFullwidth);
  config.input.chineseHalfwidth = ParseBool(
      ReadIniString(path, L"input", L"chinese_halfwidth", L"0"), config.input.chineseHalfwidth);
  config.input.symbolFullwidth = ParseBool(ReadIniString(path, L"input", L"symbol_fullwidth", L"0"),
                                           config.input.symbolFullwidth);
  config.input.shiftSymbolTemporaryAscii =
      ParseBool(ReadIniString(path, L"input", L"shift_symbol_temporary_ascii", L"0"),
                config.input.shiftSymbolTemporaryAscii);
  config.input.dateAutoFormat = ParseBool(ReadIniString(path, L"input", L"date_auto_format", L"1"),
                                          config.input.dateAutoFormat);
  config.input.englishWordInput = ParseBool(
      ReadIniString(path, L"input", L"english_word_input", L"0"), config.input.englishWordInput);
  config.input.symbolToolbox =
      ParseBool(ReadIniString(path, L"input", L"symbol_toolbox", L"1"), config.input.symbolToolbox);
  config.input.emojiInput =
      ParseBool(ReadIniString(path, L"input", L"emoji_input", L"1"), config.input.emojiInput);
  config.input.traditionalOutput = ParseBool(
      ReadIniString(path, L"input", L"traditional_output", L"0"), config.input.traditionalOutput);
  config.input.cnEnHotkey = ParseCnEnHotkey(ReadIniString(path, L"input", L"cn_en_hotkey", L"none"),
                                            config.input.cnEnHotkey);
  config.input.fullShapeHotkeyEnabled =
      ParseBool(ReadIniString(path, L"input", L"full_shape_hotkey", L"0"),
                config.input.fullShapeHotkeyEnabled);
  config.input.punctHotkeyEnabled = ParseBool(ReadIniString(path, L"input", L"punct_hotkey", L"0"),
                                              config.input.punctHotkeyEnabled);
  config.input.fuzzyHotkeyEnabled = ParseBool(ReadIniString(path, L"input", L"fuzzy_hotkey", L"0"),
                                              config.input.fuzzyHotkeyEnabled);
  config.input.doubleHotkeyEnabled =
      ParseBool(ReadIniString(path, L"input", L"double_pinyin_hotkey", L"0"),
                config.input.doubleHotkeyEnabled);
  config.input.shiftTapHotkeyEnabled = ParseBool(
      ReadIniString(path, L"input", L"shift_tap_hotkey", L"1"), config.input.shiftTapHotkeyEnabled);
  config.input.hotkeyScope = ParseHotkeyScope(
      ReadIniString(path, L"input", SrfConfigSchema::key::kHotkeyScope, L"disabled_in_game"),
      config.input.hotkeyScope);
  config.input.candidateNumberSelect =
      ParseBool(ReadIniString(path, L"input", L"candidate_number_select", L"1"),
                config.input.candidateNumberSelect);
  config.input.candidateLeftClick =
      ParseBool(ReadIniString(path, L"input", L"candidate_left_click", L"1"),
                config.input.candidateLeftClick);
  config.input.candidateRightClick =
      ParseBool(ReadIniString(path, L"input", L"candidate_right_click", L"1"),
                config.input.candidateRightClick);
  config.style.candidateLeftClick = config.input.candidateLeftClick;
  config.style.candidateRightClick = config.input.candidateRightClick;
  config.input.pageMinusEqual = ParseBool(ReadIniString(path, L"input", L"page_minus_equal", L"1"),
                                          config.input.pageMinusEqual);
  config.input.pageCommaPeriod = ParseBool(
      ReadIniString(path, L"input", L"page_comma_period", L"1"), config.input.pageCommaPeriod);
  config.input.pagePgUpDown =
      ParseBool(ReadIniString(path, L"input", L"page_pgup_pgdn", L"1"), config.input.pagePgUpDown);

  SrfHotkeyOptions traditionalHotkey = config.input.traditionalHotkey;
  if (TryParseHotkey(ReadIniString(path, L"input", L"traditional_hotkey", L"off"), 'F',
                     TF_MOD_CONTROL | TF_MOD_SHIFT | TF_MOD_ALT, &traditionalHotkey)) {
    config.input.traditionalHotkey = traditionalHotkey;
  }
  SrfHotkeyOptions gameModeHotkey = config.input.gameModeHotkey;
  if (TryParseHotkey(ReadIniString(path, L"input", L"game_mode_hotkey", L"Ctrl+Shift+Alt+G"), 'G',
                     TF_MOD_CONTROL | TF_MOD_SHIFT | TF_MOD_ALT, &gameModeHotkey)) {
    config.input.gameModeHotkey = gameModeHotkey;
  }
  SrfHotkeyOptions temporaryAsciiHotkey = config.input.temporaryAsciiHotkey;
  if (TryParseHotkey(ReadIniString(path, L"input", L"temporary_ascii_hotkey", L"off"), VK_SPACE,
                     TF_MOD_CONTROL | TF_MOD_SHIFT, &temporaryAsciiHotkey)) {
    config.input.temporaryAsciiHotkey = temporaryAsciiHotkey;
  }
}

void LoadClipboard(const std::filesystem::path& path, SrfConfig& config) {
  config.clipboard.backgroundEnabled =
      ParseBool(ReadIniString(path, L"clipboard", L"background_enabled", L"0"),
                config.clipboard.backgroundEnabled);
  config.clipboard.maxHistoryItems =
      std::clamp(ParseUInt(ReadIniString(path, L"clipboard", L"max_history_items", L"60"),
                           config.clipboard.maxHistoryItems),
                 0u, 300u);
  config.clipboard.maxPinnedItems =
      std::clamp(ParseUInt(ReadIniString(path, L"clipboard", L"max_pinned_items", L"24"),
                           config.clipboard.maxPinnedItems),
                 0u, 100u);
  config.clipboard.maxTextUtf16Units =
      std::clamp(ParseUInt(ReadIniString(path, L"clipboard", L"max_text_utf16_units", L"1000000"),
                           config.clipboard.maxTextUtf16Units),
                 20u, 1000000u);
}

void LoadPrivacy(const std::filesystem::path& path, SrfConfig& config) {
  config.privacy.enabled = ParseBool(ReadIniString(path, SrfConfigSchema::section::kPrivacy,
                                                   SrfConfigSchema::key::kPrivacyEnabled, L"0"),
                                     config.privacy.enabled);
  config.privacy.neverLearnProcessList = ReadIniList(path, SrfConfigSchema::section::kPrivacy,
                                                     SrfConfigSchema::key::kNeverLearnProcesses);
  config.privacy.neverClipboardProcessList = ReadIniList(
      path, SrfConfigSchema::section::kPrivacy, SrfConfigSchema::key::kNeverClipboardProcesses);
  config.privacy.neverCandidateProcessList = ReadIniList(
      path, SrfConfigSchema::section::kPrivacy, SrfConfigSchema::key::kNeverCandidateProcesses);
}

void LoadScreenshot(const std::filesystem::path& path, SrfConfig& config) {
  config.screenshot.hotkey.enabled = false;
  config.screenshot.hotkey.vk = 'A';
  config.screenshot.hotkey.modifiers = TF_MOD_CONTROL | TF_MOD_SHIFT | TF_MOD_ALT;

  SrfHotkeyOptions parsed = config.screenshot.hotkey;
  if (TryParseHotkey(ReadIniString(path, L"screenshot", L"hotkey", L"off"), 'A',
                     TF_MOD_CONTROL | TF_MOD_SHIFT | TF_MOD_ALT, &parsed)) {
    config.screenshot.hotkey = parsed;
  }

  config.screenshot.saveDir = Trim(ReadIniStringLong(path, L"screenshot", L"save_dir", L""));
  std::wstring format = ToLower(Trim(ReadIniString(path, L"screenshot", L"format", L"png")));
  if (format != L"jpg" && format != L"jpeg" && format != L"bmp") format = L"png";
  if (format == L"jpeg") format = L"jpg";
  config.screenshot.format = std::move(format);
}

SrfGameInputMode ParseGameInputMode(const std::wstring& value) {
  const auto mode = ToLower(Trim(value));
  if (mode == L"passthrough") return SrfGameInputMode::Passthrough;
  if (mode == L"chinese") return SrfGameInputMode::Chinese;
  if (mode == L"auto_text") return SrfGameInputMode::AutoText;
  return SrfGameInputMode::Manual;
}

SrfGameShiftMode ParseGameShiftMode(const std::wstring& value, SrfGameShiftMode fallback) {
  const auto mode = ToLower(Trim(value));
  if (mode == L"manual") return SrfGameShiftMode::Manual;
  if (mode == L"off") return SrfGameShiftMode::Off;
  if (mode == L"chat") return SrfGameShiftMode::Chat;
  return fallback;
}

void LoadCompatibility(const std::filesystem::path& path, SrfConfig& config) {
  const auto enter =
      ToLower(Trim(ReadIniString(path, L"compatibility", L"game_enter_behavior", L"auto")));
  config.compatibility.gameEnterBehavior = enter == L"stay"    ? SrfGameEnterBehavior::Stay
                                           : enter == L"close" ? SrfGameEnterBehavior::Close
                                                               : SrfGameEnterBehavior::Auto;
  config.compatibility.gameEnterSelectCandidate =
      ParseBool(ReadIniString(path, L"compatibility", L"game_enter_select_candidate", L"1"), true);
  config.compatibility.gameAutoUia =
      ParseBool(ReadIniString(path, L"compatibility", L"game_auto_uia", L"1"), true);
  config.compatibility.gameStatusIndicator =
      ParseBool(ReadIniString(path, L"compatibility", L"game_status_indicator", L"0"), false);
  config.compatibility.gameBlockImeHotkeys =
      ParseBool(ReadIniString(path, L"compatibility", L"game_block_ime_hotkeys", L"1"), true);
  config.compatibility.gameBlockToolHotkeys =
      ParseBool(ReadIniString(path, L"compatibility", L"game_block_tool_hotkeys", L"1"), true);
  const bool legacyShift =
      ParseBool(ReadIniString(path, L"compatibility", L"game_shift_toggle", L"0"), false);
  config.compatibility.gameLeftShift = ParseGameShiftMode(
      ReadIniString(path, L"compatibility", L"game_left_shift"), SrfGameShiftMode::Chat);
  // A schema default must not mask the legacy toggle in an older INI.
  config.compatibility.gameRightShift = ParseGameShiftMode(
      ReadExplicitIniString(path, L"compatibility", L"game_right_shift"),
      legacyShift ? SrfGameShiftMode::Manual : SrfGameShiftMode::Chat);
  int statusSetting = 0;
  if (TryParseInt(ReadIniString(path, L"compatibility", L"game_status_duration_ms", L"1600"),
                  &statusSetting))
    config.compatibility.gameStatusDurationMs =
        static_cast<UINT>(std::clamp(statusSetting, 500, 5000));
  if (TryParseInt(ReadIniString(path, L"compatibility", L"game_status_scale_percent", L"100"),
                  &statusSetting))
    config.compatibility.gameStatusScalePercent =
        static_cast<UINT>(std::clamp(statusSetting, 70, 200));
  config.compatibility.gameInputMode =
      ParseGameInputMode(ReadIniString(path, L"compatibility", L"game_input_mode", L"auto_text"));
  config.compatibility.fullscreenDetection =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kCompatibility,
                              SrfConfigSchema::key::kFullscreenDetection, L"1"),
                config.compatibility.fullscreenDetection);
  config.compatibility.fullscreenPolicy = ParseFullscreenPolicy(ReadIniString(
      path, SrfConfigSchema::section::kCompatibility, SrfConfigSchema::key::kFullscreenPolicy,
      SrfConfigSchema::defaults::kFullscreenPolicy));
  config.compatibility.commitTransport = ParseCommitTransport(ReadIniString(
      path, SrfConfigSchema::section::kCompatibility, SrfConfigSchema::key::kCommitTransport,
      SrfConfigSchema::defaults::kCommitTransport));
  config.compatibility.builtinGameList =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kCompatibility,
                              SrfConfigSchema::key::kBuiltinGameList, L"1"),
                config.compatibility.builtinGameList);
  config.compatibility.autoSuggestAppOptions =
      ParseBool(ReadIniString(path, SrfConfigSchema::section::kCompatibility,
                              SrfConfigSchema::key::kAutoSuggestAppOptions, L"1"),
                config.compatibility.autoSuggestAppOptions);
  config.compatibility.gameProcessList = ReadIniList(path, SrfConfigSchema::section::kCompatibility,
                                                     SrfConfigSchema::key::kGameProcesses);
  if (config.compatibility.builtinGameList) {
    AppendDefaultGameProcessPatterns(config.compatibility.gameProcessList);
  }
}

void LoadGeneral(const std::filesystem::path& path, SrfConfig& config) {
  config.rememberAppMode = ParseBool(ReadIniString(path, L"general", L"remember_app_mode", L"0"), false);
  config.undoCandidate = ParseBool(ReadIniString(path, L"input", L"undo_candidate", L"1"), true);
  config.globalAscii =
      ParseBool(ReadIniString(path, L"general", L"global_ascii", config.globalAscii ? L"1" : L"0"),
                config.globalAscii);

  const std::wstring showValue = ReadIniString(path, L"general", L"show_notifications", L"true");
  const std::wstring lowered = ToLower(Trim(showValue));
  if (lowered == L"true" || lowered == L"1" || lowered == L"yes" || lowered == L"on") {
    config.showNotifications = true;
    config.notificationKinds.clear();
  } else if (lowered == L"false" || lowered == L"0" || lowered == L"no" || lowered == L"off") {
    config.showNotifications = false;
    config.notificationKinds.clear();
  } else {
    config.showNotifications = true;
    config.notificationKinds = ReadIniList(path, L"general", L"show_notifications");
  }

  config.showNotificationsTimeMs =
      ParseUInt(ReadIniString(path, L"general", L"show_notifications_time", L"1200"),
                config.showNotificationsTimeMs);
}

void LoadAppOptions(const std::filesystem::path& path, SrfConfig& config) {
  const std::vector<std::wstring> sections = ReadIniSectionNames(path);
  for (const auto& section : sections) {
    const std::wstring lowered = ToLower(section);
    if (lowered.starts_with(L"app:") && section.size() > 4) {
      const std::wstring appName = section.substr(4);
      if (!ParseBool(ReadIniString(path, section.c_str(), L"enabled", L"1"), true)) {
        continue;
      }
      SrfAppOptions options = {};

      const std::wstring appPolicy = ToLower(Trim(ReadIniString(path, section.c_str(), L"policy")));
      if (appPolicy == L"show_ui" || appPolicy == L"show-ui" || appPolicy == L"showui" ||
          appPolicy == L"show" || appPolicy == L"overlay" || appPolicy == L"candidate" ||
          appPolicy == L"candidate_ui") {
        options.hasAsciiMode = true;
        options.asciiMode = false;
        options.hasHideUi = true;
        options.hideUi = false;
        options.hasCandidateTopmost = true;
        options.candidateTopmost = true;
      } else if (appPolicy == L"ascii" || appPolicy == L"ascii_mode" || appPolicy == L"english" ||
                 appPolicy == L"en") {
        options.hasAsciiMode = true;
        options.asciiMode = true;
      } else if (appPolicy == L"hide" || appPolicy == L"hide_ui" || appPolicy == L"hide-ui" ||
                 appPolicy == L"hideui") {
        options.hasHideUi = true;
        options.hideUi = true;
      } else if (appPolicy == L"topmost_off" || appPolicy == L"candidate_topmost_off") {
        options.hasCandidateTopmost = true;
        options.candidateTopmost = false;
      }

      const auto gameInputMode = ReadIniString(path, section.c_str(), L"game_input_mode");
      const auto enter =
          ToLower(Trim(ReadIniString(path, section.c_str(), L"game_enter_behavior")));
      if (enter == L"auto" || enter == L"close" || enter == L"stay") {
        options.hasGameEnterBehavior = true;
        options.gameEnterBehavior = enter == L"stay"    ? SrfGameEnterBehavior::Stay
                                    : enter == L"close" ? SrfGameEnterBehavior::Close
                                                        : SrfGameEnterBehavior::Auto;
      }
      const auto selectCandidate =
          ToLower(Trim(ReadIniString(path, section.c_str(), L"game_enter_select_candidate")));
      if (!selectCandidate.empty() && selectCandidate != L"inherit") {
        options.hasGameEnterSelectCandidate = true;
        options.gameEnterSelectCandidate = ParseBool(selectCandidate, true);
      }
      const auto uia = ToLower(Trim(ReadIniString(path, section.c_str(), L"game_auto_uia")));
      if (!uia.empty() && uia != L"inherit") {
        options.hasGameAutoUia = true;
        options.gameAutoUia = ParseBool(uia, true);
      }
      const auto indicator =
          ToLower(Trim(ReadIniString(path, section.c_str(), L"game_status_indicator")));
      if (!indicator.empty() && indicator != L"inherit") {
        options.hasGameStatusIndicator = true;
        options.gameStatusIndicator = ParseBool(indicator, true);
      }
      const auto shiftToggle =
          ToLower(Trim(ReadIniString(path, section.c_str(), L"game_shift_toggle")));
      const auto legacyRight = shiftToggle.empty() || shiftToggle == L"inherit"
                                   ? SrfGameShiftMode::Inherit
                                   : (ParseBool(shiftToggle, false) ? SrfGameShiftMode::Manual
                                                                    : SrfGameShiftMode::Chat);
      options.gameLeftShift = ParseGameShiftMode(
          ReadIniString(path, section.c_str(), L"game_left_shift"), SrfGameShiftMode::Inherit);
      options.gameRightShift = ParseGameShiftMode(
          ReadIniString(path, section.c_str(), L"game_right_shift"), legacyRight);
      (void)TryParseHotkey(ReadIniString(path, section.c_str(), L"game_chat_open_key", L"off"), 'T',
                           0, &options.gameChatOpenKey);
      (void)TryParseHotkey(ReadIniString(path, section.c_str(), L"game_chat_close_key", L"Escape"),
                           VK_ESCAPE, 0, &options.gameChatCloseKey);
      options.overlayForceUi =
          ParseBool(ReadIniString(path, section.c_str(), L"overlay_force_ui", L"0"), false);
      if (!Trim(gameInputMode).empty() && ToLower(Trim(gameInputMode)) != L"inherit") {
        options.hasGameInputMode = true;
        options.gameInputMode = ParseGameInputMode(gameInputMode);
      }
      const std::wstring asciiMode = ReadIniString(path, section.c_str(), L"ascii_mode");
      if (!Trim(asciiMode).empty()) {
        options.hasAsciiMode = true;
        options.asciiMode = ParseBool(asciiMode, false);
      }

      const std::wstring hideUi = ReadIniString(path, section.c_str(), L"hide_ui");
      if (!Trim(hideUi).empty()) {
        options.hasHideUi = true;
        options.hideUi = ParseBool(hideUi, false);
      }

      const std::wstring hotkeyScope =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kHotkeyScope);
      if (!Trim(hotkeyScope).empty()) {
        options.hasHotkeyScope = true;
        options.hotkeyScope = ParseHotkeyScope(hotkeyScope, options.hotkeyScope);
      }

      const std::wstring inlinePreedit = ReadIniString(path, section.c_str(), L"inline_preedit");
      if (!Trim(inlinePreedit).empty()) {
        options.hasInlinePreedit = true;
        options.inlinePreedit = ParseBool(inlinePreedit, true);
      }

      const std::wstring enhancedPosition =
          ReadIniString(path, section.c_str(), L"enhanced_position");
      if (!Trim(enhancedPosition).empty()) {
        options.hasEnhancedPosition = true;
        options.enhancedPosition = ParseBool(enhancedPosition, true);
      }

      const std::wstring candidateTopmost =
          ReadIniString(path, section.c_str(), L"candidate_topmost");
      if (!Trim(candidateTopmost).empty()) {
        options.hasCandidateTopmost = true;
        options.candidateTopmost = ParseBool(candidateTopmost, true);
      }

      const std::wstring commitTransport =
          ReadIniString(path, section.c_str(), L"commit_transport");
      if (!Trim(commitTransport).empty()) {
        options.hasCommitTransport = true;
        options.commitTransport = ParseCommitTransport(commitTransport);
      }

      const std::wstring gameProfile =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kGameProfile);
      const std::wstring candidateProfile =
          ReadIniString(path, section.c_str(), L"candidate_profile");
      const std::wstring genericProfile = ReadIniString(path, section.c_str(), L"profile");
      const std::wstring profile =
          !gameProfile.empty() ? gameProfile
                               : (!candidateProfile.empty() ? candidateProfile : genericProfile);
      if (!Trim(profile).empty()) {
        options.hasGameProfile = true;
        options.gameCompactProfile = ParseGameCompactProfile(profile);
      }

      SrfOverlayAnchor overlayAnchor = SrfOverlayAnchor::Auto;
      const std::wstring overlayAnchorValue =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayAnchor);
      if (TryParseOverlayAnchor(overlayAnchorValue, &overlayAnchor)) {
        options.hasOverlayAnchor = true;
        options.overlayAnchor = overlayAnchor;
      }

      int overlayOffset = 0;
      const std::wstring overlayOffsetX =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayOffsetX);
      if (TryParseInt(overlayOffsetX, &overlayOffset)) {
        options.hasOverlayOffsetX = true;
        options.overlayOffsetX = std::clamp(overlayOffset, -4000, 4000);
      }
      const std::wstring overlayOffsetY =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayOffsetY);
      if (TryParseInt(overlayOffsetY, &overlayOffset)) {
        options.hasOverlayOffsetY = true;
        options.overlayOffsetY = std::clamp(overlayOffset, -4000, 4000);
      }

      const std::wstring overlayScale =
          ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayScale);
      if (!Trim(overlayScale).empty()) {
        options.hasOverlayScale = true;
        options.overlayScalePercent = std::clamp(ParseUInt(overlayScale, 100), 50u, 200u);
      }

      std::wstring overlayMonitor;
      if (TryNormalizeOverlayMonitor(
              ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayMonitor),
              &overlayMonitor)) {
        options.hasOverlayMonitor = true;
        options.overlayMonitor = std::move(overlayMonitor);
      }

      SrfOverlayBackend overlayBackend = SrfOverlayBackend::Auto;
      if (TryParseOverlayBackend(
              ReadIniString(path, section.c_str(), SrfConfigSchema::key::kOverlayBackend),
              &overlayBackend)) {
        options.hasOverlayBackend = true;
        options.overlayBackend = overlayBackend;
      }

      SrfFocusPolicy focusPolicy = SrfFocusPolicy::Normal;
      const std::wstring explicitFocusPolicy =
          ReadIniString(path, section.c_str(), L"focus_policy");
      if (TryParseFocusPolicy(explicitFocusPolicy, &focusPolicy)) {
        options.hasFocusPolicy = true;
        options.focusPolicy = focusPolicy;
      } else {
        if (TryParseFocusPolicy(appPolicy, &focusPolicy)) {
          options.hasFocusPolicy = true;
          options.focusPolicy = focusPolicy;
        }
      }

      config.appOptions[appName] = options;
    }
  }
}

SrfConfig LoadSrfConfigFromPathInternal(const std::filesystem::path& path) {
  SrfConfig config = {};
  std::error_code ec;
  if (path.empty() || !std::filesystem::exists(path, ec) || ec) {
    // The first composition can precede creation of the user's INI file.
    config.style.candidateSkinFile = SrfConfigSchema::defaults::kCandidateSkinFile;
    LoadSkinFileFromConfigDir(config, path.parent_path());
    return config;
  }

  ActiveIniDocumentScope activeIni(path);
  LoadGeneral(path, config);
  LoadStyle(path, config);
  LoadEngine(path, config);
  LoadInput(path, config);
  LoadClipboard(path, config);
  LoadPrivacy(path, config);
  LoadScreenshot(path, config);
  LoadCompatibility(path, config);
  LoadAppOptions(path, config);
  return config;
}

void RefreshConfigCache() {
  const std::filesystem::path path = ResolveSrfConfigPathInternal();
  std::error_code ec;
  const bool exists = !path.empty() && std::filesystem::exists(path, ec);
  bool hasWriteTime = false;
  std::filesystem::file_time_type writeTime = {};
  if (exists && !ec) {
    writeTime = std::filesystem::last_write_time(path, ec);
    hasWriteTime = !ec;
  }

  {
    ConfigCache& cache = GetConfigCache();
    std::lock_guard<std::mutex> lock(cache.mutex);
    if (cache.initialized && path == cache.path && hasWriteTime == cache.hasWriteTime &&
        (!hasWriteTime || writeTime == cache.writeTime)) {
      return;
    }
  }

  SrfConfig config = LoadSrfConfigFromPathInternal(path);

  ConfigCache& cache = GetConfigCache();
  std::lock_guard<std::mutex> lock(cache.mutex);
  const bool changed = !cache.initialized || path != cache.path ||
                       hasWriteTime != cache.hasWriteTime ||
                       (!hasWriteTime || writeTime != cache.writeTime);
  cache.config = std::move(config);
  cache.path = path;
  cache.writeTime = writeTime;
  cache.hasWriteTime = hasWriteTime;
  cache.initialized = true;
  if (changed) {
    ++cache.version;
    GetConfigVersionAtomic().store(cache.version, std::memory_order_release);
  }
}

std::filesystem::path CurrentConfigWatchDirectory() {
  const std::filesystem::path path = ResolveSrfConfigPathInternal();
  if (path.empty()) return {};
  std::error_code ec;
  std::filesystem::path dir = path.parent_path();
  if (dir.empty() || !std::filesystem::exists(dir, ec) || ec) return {};
  return dir;
}

bool WaitForConfigDirectoryChange(const std::filesystem::path& dir) {
  if (dir.empty()) return false;
  HANDLE directory = CreateFileW(
      dir.c_str(), FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
      nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, nullptr);
  if (directory == INVALID_HANDLE_VALUE) return false;

  auto operation = SrfOverlappedIo::Create(directory, 4096);
  CloseHandle(directory);
  if (!operation) return false;
  const BOOL started =
      ReadDirectoryChangesW(operation->handle, operation->buffer.data(),
                            static_cast<DWORD>(operation->buffer.size()), FALSE,
                            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE |
                                FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_CREATION,
                            nullptr, &operation->overlapped, nullptr);
  if (!started) {
    return false;
  }
  operation->pending = true;

  DWORD transferred = 0;
  const bool changed = operation->Await(kConfigWatchFallbackIntervalMs, &transferred);
  if (!changed && GetLastError() == ERROR_TIMEOUT) {
    return true;
  }
  if (changed) Sleep(kConfigWatchDebounceMs);
  return changed;
}

void ConfigWatcherLoop() {
  while (true) {
    RefreshConfigCache();
    if (!WaitForConfigDirectoryChange(CurrentConfigWatchDirectory())) {
      Sleep(kConfigWatchFallbackIntervalMs);
    }
  }
}

void EnsureConfigWatcherStarted() {
  static std::once_flag once;
  std::call_once(once, []() {
    RefreshConfigCache();
    StartDetachedBackgroundWorker(ConfigWatcherLoop);
  });
}

}  // namespace

bool LoadCandidatePreviewStyle(const std::string& ini, SrfUIStyle* style) {
  if (!style || ini.empty() || ini.size() > 65536) return false;
  const auto path = ResolveSrfConfigPath();
  ActiveIniDocumentScope preview(path, ini);
  if (!preview.owned.doc) return false;
  SrfConfig config = {};
  LoadStyle(path, config);
  *style = config.style;
  return true;
}

SrfConfig LoadSrfConfigFromPath(const std::filesystem::path& path) {
  return LoadSrfConfigFromPathInternal(path);
}

// Skin loading lives outside the anonymous namespace so candidate_window_tests.cpp
// can link LoadSkinFileFromConfigDir directly.
void LoadSkinFileFromConfigDir(SrfConfig& config, const std::filesystem::path& configDir) {
  // Reset skin fields
  SrfUIStyle& st = config.style;
  st.skinLoaded = false;
  st.skinWindowBg = CLR_INVALID;
  st.skinWindowBgTo = CLR_INVALID;
  st.skinHeaderBg = CLR_INVALID;
  st.skinHeaderBgTo = CLR_INVALID;
  st.skinBorder = CLR_INVALID;
  st.skinDivider = CLR_INVALID;
  st.skinText = CLR_INVALID;
  st.skinMutedText = CLR_INVALID;
  st.skinBadgeBg = CLR_INVALID;
  st.skinBadgeBorder = CLR_INVALID;
  st.skinBadgeText = CLR_INVALID;
  st.skinHoverBg = CLR_INVALID;
  st.skinHoverText = CLR_INVALID;
  st.skinHoverBorder = CLR_INVALID;
  st.skinItemBg = CLR_INVALID;
  st.skinItemBorder = CLR_INVALID;
  st.skinSelectedBg = CLR_INVALID;
  st.skinSelectedBorder = CLR_INVALID;
  st.skinPressedBg = CLR_INVALID;
  st.skinPressedBorder = CLR_INVALID;
  st.skinSelectedText = CLR_INVALID;
  st.skinSelectedMutedText = CLR_INVALID;
  st.skinChipBg = CLR_INVALID;
  st.skinChipBorder = CLR_INVALID;
  st.skinChipText = CLR_INVALID;
  st.skinChipActiveBg = CLR_INVALID;
  st.skinChipActiveBorder = CLR_INVALID;
  st.skinChipActiveText = CLR_INVALID;
  st.skinSelectedOutline = CLR_INVALID;
  st.skinSelectedAccentWidth = -1;
  st.skinSelectedRingOpacity = -1.0f;
  st.skinSelectedIndicator.clear();
  st.skinBorderOpacity = 1.0f;
  st.skinDividerOpacity = 1.0f;
  st.skinShadowOpacity = 0.0f;
  st.skinShadowSize = 0;
  st.skinShadowEnabled = true;
  st.skinAnimationsEnabled = true;
  st.skinShowAnimationMs = -1;
  st.skinSelectionAnimationMs = -1;
  st.skinHoverAnimationMs = -1;
  st.skinPressAnimationMs = -1;
  st.skinPageAnimationMs = -1;
  st.skinFontWeight = -1;
  st.skinSelectedFontWeight = -1;
  st.skinLabelFontWeight = -1;
  st.skinChipFontWeight = -1;
  st.skinCornerRadius = -1;
  st.skinHeaderCornerRadius = -1;
  st.skinRowCornerRadius = -1;
  st.skinBadgeCornerRadius = -1;
  st.skinOuterPadX = -1;
  st.skinOuterPadY = -1;
  st.skinHeaderPadX = -1;
  st.skinHeaderPadY = -1;
  st.skinHeaderGap = -1;
  st.skinItemGap = -1;
  st.skinItemPadX = -1;
  st.skinItemPadY = -1;
  st.skinLabelWidth = -1;
  st.skinLabelGap = -1;
  st.skinCommentGap = -1;
  st.skinMinWidth = -1;
  st.skinPreferredWidth = -1;
  st.skinMaxWidth = -1;
  st.skinMinHorizontalCardWidth = -1;
  st.skinMaxHorizontalCardWidth = -1;

  const std::wstring trimmedSkin = Trim(st.candidateSkinFile);
  if (trimmedSkin.empty()) return;

  const std::filesystem::path skinPath(trimmedSkin);
  if (skinPath.is_absolute() && !IsAllowedLocalSkinPath(skinPath)) {
    return;
  }

  const std::wstring configDirStr = configDir.wstring();
  const std::wstring moduleDirStr = ModuleDir().wstring();
  KxSkinData skin = {};
  if (!kx_tip_load_skin(reinterpret_cast<const uint16_t*>(trimmedSkin.data()), trimmedSkin.size(),
                        reinterpret_cast<const uint16_t*>(configDirStr.data()), configDirStr.size(),
                        reinterpret_cast<const uint16_t*>(moduleDirStr.data()), moduleDirStr.size(),
                        &skin)) {
    return;
  }

  switch (skin.material) {
    case 0:
      st.candidateMaterial = SrfCandidateMaterial::Auto;
      break;
    case 1:
      st.candidateMaterial = SrfCandidateMaterial::Solid;
      break;
    case 2:
      st.candidateMaterial = SrfCandidateMaterial::Gradient;
      break;
    case 3:
      st.candidateMaterial = SrfCandidateMaterial::Mist;
      break;
    default:
      break;
  }
  switch (skin.layout) {
    case 0:
      st.candidateLayoutVariant = SrfCandidateLayoutVariant::Classic;
      break;
    case 1:
      st.candidateLayoutVariant = SrfCandidateLayoutVariant::Compact;
      break;
    case 2:
      st.candidateLayoutVariant = SrfCandidateLayoutVariant::Card;
      break;
    default:
      break;
  }
  if (skin.font_size > 0) {
    st.candidateFontSize = std::clamp(static_cast<UINT>(skin.font_size), 14u, 28u);
  }
  if (skin.font_file_len > 0) {
    constexpr size_t kMaxFontFileUnits = sizeof(skin.font_file) / sizeof(skin.font_file[0]);
    const size_t fontLen = (std::min)(static_cast<size_t>(skin.font_file_len), kMaxFontFileUnits);
    st.candidateFontFile.assign(reinterpret_cast<const wchar_t*>(skin.font_file), fontLen);
  }

  auto copyColor = [](uint32_t value, COLORREF& dst) {
    if (value != CLR_INVALID) dst = static_cast<COLORREF>(value);
  };
  copyColor(skin.window_bg, st.skinWindowBg);
  copyColor(skin.window_bg_to, st.skinWindowBgTo);
  copyColor(skin.header_bg, st.skinHeaderBg);
  copyColor(skin.header_bg_to, st.skinHeaderBgTo);
  copyColor(skin.border, st.skinBorder);
  copyColor(skin.divider, st.skinDivider);
  copyColor(skin.text, st.skinText);
  copyColor(skin.muted_text, st.skinMutedText);
  copyColor(skin.badge_bg, st.skinBadgeBg);
  copyColor(skin.badge_border, st.skinBadgeBorder);
  copyColor(skin.badge_text, st.skinBadgeText);
  copyColor(skin.hover_bg, st.skinHoverBg);
  copyColor(skin.hover_text, st.skinHoverText);
  copyColor(skin.hover_border, st.skinHoverBorder);
  copyColor(skin.item_bg, st.skinItemBg);
  copyColor(skin.item_border, st.skinItemBorder);
  copyColor(skin.selected_bg, st.skinSelectedBg);
  copyColor(skin.selected_border, st.skinSelectedBorder);
  copyColor(skin.pressed_bg, st.skinPressedBg);
  copyColor(skin.pressed_border, st.skinPressedBorder);
  copyColor(skin.selected_text, st.skinSelectedText);
  copyColor(skin.selected_muted_text, st.skinSelectedMutedText);
  copyColor(skin.chip_bg, st.skinChipBg);
  copyColor(skin.chip_border, st.skinChipBorder);
  copyColor(skin.chip_text, st.skinChipText);
  copyColor(skin.chip_active_bg, st.skinChipActiveBg);
  copyColor(skin.chip_active_border, st.skinChipActiveBorder);
  copyColor(skin.chip_active_text, st.skinChipActiveText);
  copyColor(skin.selected_outline, st.skinSelectedOutline);

  if (skin.selected_accent_width >= 0) {
    st.skinSelectedAccentWidth = std::clamp(static_cast<int>(skin.selected_accent_width), 0, 8);
  }
  if (skin.has_selected_ring_opacity) {
    st.skinSelectedRingOpacity = skin.selected_ring_opacity;
    if (st.skinSelectedRingOpacity >= 0.0f) {
      st.skinSelectedRingOpacity = std::clamp(st.skinSelectedRingOpacity, 0.0f, 1.0f);
    }
  }
  switch (skin.selected_indicator) {
    case 0:
      st.skinSelectedIndicator = L"left_bar";
      break;
    case 1:
      st.skinSelectedIndicator = L"bottom_bar";
      break;
    case 2:
      st.skinSelectedIndicator = L"outline";
      break;
    case 3:
      st.skinSelectedIndicator = L"none";
      break;
    default:
      break;
  }

  if (skin.has_border_opacity) st.skinBorderOpacity = skin.border_opacity;
  if (skin.has_divider_opacity) st.skinDividerOpacity = skin.divider_opacity;
  if (skin.has_shadow_opacity) {
    st.skinShadowOpacity = std::clamp(skin.shadow_opacity, 0.0f, 1.0f);
  }
  if (skin.shadow_size >= 0) {
    st.skinShadowSize = std::clamp(static_cast<int>(skin.shadow_size), 0, 24);
  }
  if (skin.shadow_enabled >= 0) st.skinShadowEnabled = (skin.shadow_enabled != 0);
  if (skin.animations_enabled >= 0) st.skinAnimationsEnabled = (skin.animations_enabled != 0);

  auto copyAnimMs = [](int32_t value, int& dst) {
    if (value >= 0) dst = std::clamp(static_cast<int>(value), 0, 240);
  };
  copyAnimMs(skin.show_animation_ms, st.skinShowAnimationMs);
  copyAnimMs(skin.selection_animation_ms, st.skinSelectionAnimationMs);
  copyAnimMs(skin.hover_animation_ms, st.skinHoverAnimationMs);
  copyAnimMs(skin.press_animation_ms, st.skinPressAnimationMs);
  copyAnimMs(skin.page_animation_ms, st.skinPageAnimationMs);

  if (skin.font_weight >= 0)
    st.skinFontWeight = std::clamp(static_cast<int>(skin.font_weight), 300, 700);
  if (skin.selected_font_weight >= 0) {
    st.skinSelectedFontWeight = std::clamp(static_cast<int>(skin.selected_font_weight), 400, 800);
  }
  if (skin.label_font_weight >= 0) {
    st.skinLabelFontWeight = std::clamp(static_cast<int>(skin.label_font_weight), 400, 800);
  }
  if (skin.chip_font_weight >= 0) {
    st.skinChipFontWeight = std::clamp(static_cast<int>(skin.chip_font_weight), 350, 700);
  }

  auto copyInt = [](int32_t value, int& dst) {
    if (value >= 0) dst = static_cast<int>(value);
  };
  copyInt(skin.corner_radius, st.skinCornerRadius);
  copyInt(skin.header_corner_radius, st.skinHeaderCornerRadius);
  copyInt(skin.row_corner_radius, st.skinRowCornerRadius);
  copyInt(skin.badge_corner_radius, st.skinBadgeCornerRadius);
  copyInt(skin.outer_pad_x, st.skinOuterPadX);
  copyInt(skin.outer_pad_y, st.skinOuterPadY);
  copyInt(skin.header_pad_x, st.skinHeaderPadX);
  copyInt(skin.header_pad_y, st.skinHeaderPadY);
  copyInt(skin.header_gap, st.skinHeaderGap);
  copyInt(skin.item_gap, st.skinItemGap);
  copyInt(skin.item_pad_x, st.skinItemPadX);
  copyInt(skin.item_pad_y, st.skinItemPadY);
  copyInt(skin.label_width, st.skinLabelWidth);
  copyInt(skin.label_gap, st.skinLabelGap);
  copyInt(skin.comment_gap, st.skinCommentGap);
  copyInt(skin.min_width, st.skinMinWidth);
  copyInt(skin.preferred_width, st.skinPreferredWidth);
  copyInt(skin.max_width, st.skinMaxWidth);
  copyInt(skin.min_horizontal_card_width, st.skinMinHorizontalCardWidth);
  copyInt(skin.max_horizontal_card_width, st.skinMaxHorizontalCardWidth);

  st.skinLoaded = true;
}

void LoadSkinFile(SrfConfig& config) {
  LoadSkinFileFromConfigDir(config, ResolveSrfConfigPath().parent_path());
}

std::filesystem::path ResolveSrfConfigPath() {
  EnsureConfigWatcherStarted();
  ConfigCache& cache = GetConfigCache();
  std::lock_guard<std::mutex> lock(cache.mutex);
  return cache.path;
}

SrfConfig LoadSrfConfig() {
  EnsureConfigWatcherStarted();
  ConfigCache& cache = GetConfigCache();
  std::lock_guard<std::mutex> lock(cache.mutex);
  return cache.config;
}

uint64_t GetSrfConfigVersion() {
  EnsureConfigWatcherStarted();
  return GetConfigVersionAtomic().load(std::memory_order_acquire);
}
