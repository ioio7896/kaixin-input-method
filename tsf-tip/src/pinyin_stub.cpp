#include "background_worker.h"
#include "kaixin_tip_ffi.h"
#include "pinyin_stub.h"

#include <windows.h>

#include "candidate_limits.h"
#include "engine_recovery_policy.h"
#include "overlapped_io.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <cstdio>
#include <cwctype>
#include <deque>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <map>
#include <mutex>
#include <string>
#include <thread>
#include <utility>
#include <vector>

extern "C" void SrfTip_BackgroundWorkerAddRef();
extern "C" void SrfTip_BackgroundWorkerRelease();

#ifndef SRF_APP_VERSION
#define SRF_APP_VERSION "dev"
#endif

#ifndef SRF_GIT_COMMIT
#define SRF_GIT_COMMIT "unknown"
#endif

#ifndef SRF_GIT_DIRTY
#define SRF_GIT_DIRTY 0
#endif

namespace {

static_assert(sizeof(wchar_t) == sizeof(uint16_t), "Windows UTF-16 wchar_t expected");

const uint16_t* AsUtf16Ptr(const wchar_t* s) {
  return reinterpret_cast<const uint16_t*>(s);
}

const uint8_t* SafeBytesPtr(const std::vector<BYTE>& bytes) {
  static constexpr uint8_t kEmpty = 0;
  return bytes.empty() ? &kEmpty : bytes.data();
}

std::wstring WideFromSlice(const KxUtf16Slice& slice) {
  if (!slice.data || slice.len == 0) return {};
  return std::wstring(reinterpret_cast<const wchar_t*>(slice.data), slice.len);
}

void AssignUtf16Sink(void* ctx, const uint16_t* data, size_t len) {
  if (!ctx) return;
  auto* out = static_cast<std::wstring*>(ctx);
  if (data && len > 0) {
    out->assign(reinterpret_cast<const wchar_t*>(data), len);
  } else {
    out->clear();
  }
}

void AppendUtf16ListSink(void* ctx, const uint16_t* data, size_t len) {
  if (!ctx || !data || len == 0) return;
  auto* out = static_cast<std::vector<std::wstring>*>(ctx);
  out->emplace_back(reinterpret_cast<const wchar_t*>(data), len);
}

void AssignBytesSink(void* ctx, const uint8_t* data, size_t len) {
  if (!ctx) return;
  auto* out = static_cast<std::vector<BYTE>*>(ctx);
  if (data && len > 0) {
    out->assign(data, data + len);
  } else {
    out->clear();
  }
}

void SecureZeroVector(std::vector<BYTE>& bytes) {
  if (!bytes.empty()) SecureZeroMemory(bytes.data(), bytes.size());
}

struct ScopedSecureZero {
  std::vector<BYTE>& bytes;
  ~ScopedSecureZero() { SecureZeroVector(bytes); }
};

struct CandidateRowCollectContext {
  std::vector<std::wstring>* candidates = nullptr;
  std::vector<CandidateMetaParts>* metaScores = nullptr;
};

void CollectCandidateRowSink(void* ctx, const KxCandidateRowView* row) {
  if (!ctx || !row) return;
  auto* out = static_cast<CandidateRowCollectContext*>(ctx);
  if (out->candidates) {
    out->candidates->push_back(WideFromSlice(row->text));
  }
  if (out->metaScores) {
    CandidateMetaParts meta;
    meta.display = WideFromSlice(row->display);
    meta.annotation = WideFromSlice(row->annotation);
    meta.score = WideFromSlice(row->score);
    meta.correctedReading = WideFromSlice(row->corrected_reading);
    if (meta.correctedReading.rfind(L"sp:", 0) == 0) {
      // The v6 reading slot carries the raw key count, feedback scope and
      // canonical reading for double-pinyin candidates (including mixed ones).
      const auto& value = meta.correctedReading;
      const auto countEnd = value.find(L':', 3);
      if (countEnd != std::wstring::npos) {
        const auto keyEnd = value.find(L':', countEnd + 1);
        if (keyEnd != std::wstring::npos && keyEnd + 1 < value.size()) {
          meta.doubleConsumed = wcstoul(value.c_str() + 3, nullptr, 10);
          const auto widths = value.find(L',', 3);
          if (widths < countEnd) meta.doubleWidths = value.substr(widths + 1, countEnd - widths - 1);
          meta.doubleFeedback = value.substr(countEnd + 1, keyEnd - countEnd - 1);
          meta.doubleReading = value.substr(keyEnd + 1);
        }
      }
      meta.correctedReading.clear();
    }
    meta.userSourceLabel = WideFromSlice(row->user_source_label);
    meta.clipboardId = WideFromSlice(row->clipboard_id);
    meta.clipboardSource = WideFromSlice(row->clipboard_source);
    meta.clipboardTime = WideFromSlice(row->clipboard_time);
    meta.clipboardType = WideFromSlice(row->clipboard_type);
    meta.clipboardFilter = WideFromSlice(row->clipboard_filter);
    meta.clipboardPage = static_cast<unsigned>(row->clipboard_page);
    meta.clipboardPages = static_cast<unsigned>(row->clipboard_pages);
    const uint32_t flags = row->meta_flags;
    meta.noLearn = (flags & KX_META_NO_LEARN) != 0;
    meta.clipboardQuick = (flags & KX_META_CLIPBOARD_QUICK) != 0;
    meta.partialResult = (flags & KX_META_PARTIAL_RESULT) != 0;
    meta.correctionCandidate = (flags & KX_META_CORRECTION) != 0;
    meta.pinnedExactInput = (flags & KX_META_PINNED_EXACT) != 0;
    meta.extCandidate = (flags & KX_META_EXT_CANDIDATE) != 0;
    meta.forceVerticalLayout = (flags & KX_META_FORCE_VERTICAL) != 0;
    meta.clipboardPinned = (flags & KX_META_CLIPBOARD_PINNED) != 0;
    meta.prefixPlaceholder = (flags & KX_META_PREFIX_PLACEHOLDER) != 0;
    meta.userCandidate = (flags & KX_META_USER_CANDIDATE) != 0;
    out->metaScores->push_back(std::move(meta));
  }
}

struct DecodedHealthInfo {
  uint32_t protoVer = 0;
  uint32_t loaded = 0;
  uint32_t fullInFlight = 0;
  std::wstring buildId;
  std::wstring helperExe;
  std::wstring installRoot;
  std::wstring loadedLexicon;
  std::wstring pipeName;
  std::wstring mutexName;
  std::wstring lexiconState;
  std::wstring targetLexicon;
  std::wstring modelHash;
  std::wstring cacheSignature;
};

void AssignHealthSink(void* ctx, const KxHealthView* view) {
  if (!ctx || !view) return;
  auto* out = static_cast<DecodedHealthInfo*>(ctx);
  out->protoVer = view->proto_ver;
  out->loaded = view->loaded;
  out->fullInFlight = view->full_in_flight;
  out->buildId = WideFromSlice(view->build_id);
  out->helperExe = WideFromSlice(view->helper_exe);
  out->installRoot = WideFromSlice(view->install_root);
  out->loadedLexicon = WideFromSlice(view->loaded_lexicon);
  out->pipeName = WideFromSlice(view->pipe_name);
  out->mutexName = WideFromSlice(view->mutex_name);
  out->lexiconState = WideFromSlice(view->lexicon_state);
  out->targetLexicon = WideFromSlice(view->target_lexicon);
  out->modelHash = WideFromSlice(view->model_hash);
  out->cacheSignature = WideFromSlice(view->cache_signature);
}

struct SyllableCopyContext {
  uint32_t* out = nullptr;
  size_t cap = 0;
  size_t written = 0;
};

void CopySyllableBoundsSink(void* ctx, const uint32_t* data, size_t len) {
  if (!ctx) return;
  auto* target = static_cast<SyllableCopyContext*>(ctx);
  if (!target->out || target->cap == 0 || !data || len == 0) {
    target->written = 0;
    return;
  }
  const size_t copyCount = (std::min)(target->cap, len);
  std::copy_n(data, copyCount, target->out);
  target->written = copyCount;
}

constexpr size_t kLookupRowMaxBytes =
    4 + 4 + 2 * 4 + 9 * (2 + srf_engine_contract::ROW_MAX_FIELD_UNITS * sizeof(uint16_t));
constexpr uint16_t kEnginePipeVersion = SRF_ENGINE_PROTOCOL_VERSION;
constexpr DWORD kEnginePipeRetrySleepMs = 60;
// Init runs from warmup/retry workers, but the code still lives inside host
// processes. Keep it short so a broken helper or stale registration cannot
// make apps such as WPS look hung to Windows.
constexpr DWORD kEnginePipeInitTimeoutMs = 1800;
// Lookup runs on the typing path, so we still want a bounded wait. In practice
// the Rust helper can exceed 1 s on cold disks, under AV scanning, or while
// another client thread is finishing a heavier lookup. Keep the first wait
// reasonably short, but allow a more forgiving retry window before we tear
// down the bridge and leave the user with no candidates.
constexpr DWORD kEnginePipeLookupTimeoutMs = 120;
constexpr DWORD kEnginePipeLookupRetryTimeoutMs = 650;
constexpr DWORD kEnginePipeLearnTimeoutMs = 750;
constexpr DWORD kEnginePipeLearnStatusTimeoutMs = 250;
constexpr DWORD kLearnCompletionPollIntervalMs = 10;
constexpr DWORD kLearnCompletionWaitMs = 30000;
constexpr DWORD kAsyncLearnReadyWaitMs = 1800;
constexpr DWORD kEnginePipeHealthTimeoutMs = 500;
constexpr DWORD kEnginePipeClipboardTimeoutMs = 750;
constexpr DWORD kEnginePipeSyllableTimeoutMs = 50;
constexpr DWORD kEnginePipeShutdownTimeoutMs = 250;
constexpr DWORD kEnginePipeCancelTimeoutMs = 35;
constexpr DWORD kEnginePipeStartupReadyTimeoutMs = 1200;
constexpr auto kRetryBackoffMs = kSrfRecoveryBackoffMs;
constexpr DWORD kEngineWatchdogIntervalMs = 2 * 1000;
constexpr DWORD kEngineRecoveryCooldownMs = 60 * 1000;
constexpr DWORD kInstallMaintenanceMaxAgeMs = 30 * 60 * 1000;
constexpr DWORD kFailedStateWarmupCooldownMs = 1500;
constexpr unsigned kLookupTimeoutRestartThreshold = 3;
constexpr DWORD kLookupTimeoutRestartCooldownMs = 10000;
constexpr ULONGLONG kLookupRestartWindowMs = 5 * 60 * 1000;
constexpr size_t kLookupRestartWindowLimit = 3;
constexpr SIZE_T kEngineHelperMemoryLimitBytes = 2ull * 1024ull * 1024ull * 1024ull;
constexpr size_t kMaxBridgeInputUnits = 256;
constexpr size_t kMaxLearnPhraseUnits = 512;
constexpr size_t kMaxSelectionFeedbackSkipped = 64;
constexpr size_t kMaxClipboardTextUnits = 1000000;
constexpr size_t kMaxLexiconPathUnits = 4096;
constexpr uint32_t kRustModeTraditionalOutput = srf_engine_contract::MODE_TRADITIONAL_OUTPUT;
constexpr size_t kEnginePipeResponseHeaderBytes = 16;
constexpr size_t kEnginePipeMaxResponseBytes =
    kEnginePipeResponseHeaderBytes + 3 + srf_candidate_limits::kFullResult * kLookupRowMaxBytes;
constexpr int kRustFfiPanicRc = -100;
constexpr int kRustEngineBusyRc = -5;
constexpr int kRustAuthDeniedRc = -6;
constexpr int kRustLearnPendingRc = -7;
constexpr wchar_t kAppPathName[] = L"kaixin";
constexpr wchar_t kStateRegPath[] = L"Software\\kaixin\\State";
constexpr wchar_t kStateInstallMaintenanceValue[] = L"InstallMaintenance";
constexpr wchar_t kStateInstallMaintenanceTickValue[] = L"InstallMaintenanceTick";
constexpr wchar_t kStateEngineStateValue[] = L"EngineState";

constexpr wchar_t kStateLastEngineRecoveryReasonValue[] = L"LastEngineRecoveryReason";
constexpr wchar_t kStateLastEngineRecoveryTimeValue[] = L"LastEngineRecoveryTime";

#pragma pack(push, 1)
struct EngineHealthRecordV1 {
  DWORD magic;
  WORD version;
  BYTE state;
  BYTE reserved;
  DWORD ownerPid;
  ULONGLONG updatedTick;
  DWORD errorCode;
};
#pragma pack(pop)
static_assert(sizeof(EngineHealthRecordV1) == 24);
constexpr DWORD kEngineHealthRecordMagic = 0x4845584B;  // "KXEH" on disk.
constexpr DWORD kEngineHealthFailureUnspecified = 0xE0010001;
constexpr DWORD kEngineHealthVersionMismatch = 0xE0010002;
constexpr DWORD kEngineHealthStartupFailed = 0xE0010003;

enum class EnginePipeCommand : uint16_t {
  Init = 1,
  Lookup = 2,
  Learn = 3,
  SyllableBounds = 4,
  RecordClipboard = 5,
  SetCandidatePin = 6,
  Health = 7,
  ResolveClipboard = 8,
  Shutdown = 9,
  LearnCorrection = 10,
  LearnSelectionFeedback = 11,
  CandidateAction = 12,
  ResetLearningContext = 13,
  CancelLookup = 14,
  LearnStatus = 15,
};

enum class EngineBackend : unsigned char {
  None = 0,
  Remote,
};

struct RustBridge {
  HANDLE pipe = INVALID_HANDLE_VALUE;
  EngineBackend backend = EngineBackend::None;
  bool initialized = false;
  uint32_t pendingModeFlags = 0;
  std::filesystem::path loadedLexiconDir;
  std::wstring buildId;
  std::wstring cacheSignature;
};

constexpr DWORD kSingleLetterReadyWaitMs = 8;
constexpr DWORD kLookupBusyWaitMs = 16;
constexpr ULONGLONG kPrewarmQuietAfterInteractiveLookupMs = 1500;

std::vector<std::wstring> HotLookupPrewarmReadings() {
  std::vector<std::wstring> readings;
  kx_tip_cache_hot_prewarm_readings(AppendUtf16ListSink, &readings);
  return readings;
}

enum class PendingLearnKind : unsigned char {
  Boundary,
  Commit,
  Correction,
  SelectionFeedback,
};

struct PendingLearnRequest {
  PendingLearnKind kind = PendingLearnKind::Commit;
  std::wstring reading;
  std::wstring committedText;
  std::wstring correctedReading;
  std::vector<std::wstring> skippedCandidates;
  unsigned long selectedIndex = 0;
  unsigned long page = 0;
  unsigned long flags = 0;
  unsigned int repeatCount = 1;
  HWND completionWindow = nullptr;
  UINT completionMessage = 0;
  unsigned long long completionId = 0;
};

constexpr size_t kLearnQueueCapacity = 128;
constexpr unsigned int kLearnQueueMaxRepeatCount = 16;

// The bridge belongs to this TSF module. Background workers hold the module
// alive while using it, and teardown closes the last local pipe handle.
class EngineBridgeClient {
 public:
  static EngineBridgeClient& Instance() {
    static EngineBridgeClient client;
    return client;
  }

  void InvalidateRemoteBackendLocked();
  bool EnsureRemoteConnectionLocked(EnginePipeCommand command, DWORD timeoutMs,
                                    std::wstring* error);
  bool SendRemoteRequestLocked(EnginePipeCommand command, const std::vector<BYTE>& payload,
                               int* status, std::vector<BYTE>* responsePayload, std::wstring* error,
                               unsigned long long requestId = 0);
  void ResetBridgeLocked();
  bool EnsureLoadedLocked();

  void ClosePipeLocked() {
    if (connection.pipe == nullptr || connection.pipe == INVALID_HANDLE_VALUE) return;
    CloseHandle(connection.pipe);
    connection.pipe = INVALID_HANDLE_VALUE;
    engineHelperPid.store(0, std::memory_order_release);
  }

  std::atomic<DWORD> engineHealthErrorCode{ERROR_SUCCESS};
  std::atomic<DWORD> engineHelperPid{0};
  std::mutex connectionMutex;
  RustBridge connection;
  std::atomic<uint32_t> pendingModeFlagsMirror{0};
  std::atomic<SrfEngineState> engineState = SrfEngineState::Idle;
  std::atomic<bool> warmupInFlight = false;
  std::atomic<bool> retryOnFailureEnabled = false;
  SrfEngineRecoveryBudget recoveryBudget;
  std::atomic<bool> retryLoopInFlight = false;
  std::atomic<unsigned long long> retryLoopGeneration = 0;
  std::atomic<unsigned long long> recoveryTriggerRequestId{0};
  std::atomic<ULONGLONG> lastInteractiveLookupTick{0};
  std::atomic<ULONGLONG> lastUserTriggeredWarmupTick{0};
  std::atomic<unsigned> consecutiveLookupTimeouts{0};
  std::atomic<ULONGLONG> lastLookupTimeoutRestartTick{0};
  std::atomic<unsigned long long> latestLookupRequestId{0};
  std::atomic<unsigned long long> latestLookupCancelRequestId{0};
  std::atomic<unsigned long long> remoteLookupInFlight{0};
  std::atomic<bool> lookupCancelWorkerRunning{false};
  std::atomic<bool> trayWatchdogRunning{false};
  std::wstring lastEngineFailure;
  std::atomic<ULONGLONG> lastRuntimePayloadCacheCheckTick{0};
  std::atomic<bool> runtimePayloadStaleForCache{false};
  std::atomic<bool> singleLetterPrewarmInFlight{false};
  std::mutex learnQueueMutex;
  std::deque<PendingLearnRequest> learnQueue;
  std::atomic<bool> learnWorkerRunning{false};
  std::atomic<unsigned long long> nextLearnCompletionId{1};
  std::mutex resolvedClipboardMutex;
  std::map<std::wstring, std::wstring> resolvedClipboardCache;

 private:
  EngineBridgeClient() = default;
  ~EngineBridgeClient() { ClosePipeLocked(); }
};

// Preserve the originating launch/access error if a subsequent connection
// attempt merely times out. Success clears it before the next failure cycle.
void RememberEngineFailure(DWORD code) {
  DWORD expected = ERROR_SUCCESS;
  EngineBridgeClient::Instance().engineHealthErrorCode.compare_exchange_strong(
      expected, code, std::memory_order_acq_rel);
}

std::vector<BYTE>& RemoteLookupPayloadScratch() {
  thread_local std::vector<BYTE> scratch;
  return scratch;
}

std::vector<BYTE>& RemoteLookupResponseScratch() {
  thread_local std::vector<BYTE> scratch;
  return scratch;
}

std::wstring WideFromUtf8(const char* value) {
  if (!value || !*value) return {};
  const int required = MultiByteToWideChar(CP_UTF8, 0, value, -1, nullptr, 0);
  if (required <= 1) return {};
  std::wstring out(static_cast<size_t>(required), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, value, -1, out.data(), required);
  if (!out.empty() && out.back() == L'\0') out.pop_back();
  return out;
}

std::wstring ExpectedEngineBuildIdPrefix() {
  std::wstring id = L"kaixin-";
  id += WideFromUtf8(SRF_APP_VERSION);
  id += L"+git.";
  return id;
}

std::wstring ExpectedEngineBuildId() {
  std::wstring id = ExpectedEngineBuildIdPrefix();
  id += WideFromUtf8(SRF_GIT_COMMIT);
#if SRF_GIT_DIRTY
  id += L".dirty";
#endif
  return id;
}

bool EngineBuildIdHasExpectedVersion(const std::wstring& buildId) {
  const std::wstring prefix = ExpectedEngineBuildIdPrefix();
  return buildId.size() > prefix.size() &&
         _wcsnicmp(buildId.c_str(), prefix.c_str(), prefix.size()) == 0;
}

bool IsLoadedRuntimePayloadStaleForCache();

void EnsureLocalLookupCacheInitialized() {
  static std::once_flag once;
  std::call_once(once, []() {
    const std::wstring prefix = L"build=" + ExpectedEngineBuildIdPrefix();
    kx_tip_cache_set_expected_build_prefix(AsUtf16Ptr(prefix.data()), prefix.size());
  });
}

void ClearLocalLookupCache() {
  kx_tip_cache_clear();
}

void PruneLocalLookupCachePreservingHot() {
  kx_tip_cache_prune_preserving_hot();
}

void InvalidateLocalLookupCacheReading(const std::wstring& reading) {
  if (reading.empty()) return;
  kx_tip_cache_invalidate_reading(AsUtf16Ptr(reading.data()), reading.size());
}

void SetLocalLookupCacheSignature(const std::wstring& signature) {
  EnsureLocalLookupCacheInitialized();
  kx_tip_cache_set_signature(AsUtf16Ptr(signature.data()), signature.size());
}

bool TryGetLocalLookupCacheInternal(const std::wstring& reading, uint32_t modeFlags,
                                    std::vector<std::wstring>& candidates,
                                    std::vector<CandidateMetaParts>* metaScores, bool allowExpired,
                                    bool fullResult, bool* hasMore) {
  EnsureLocalLookupCacheInitialized();
  if (!kx_tip_cache_is_cacheable(AsUtf16Ptr(reading.data()), reading.size())) return false;
  if (IsLoadedRuntimePayloadStaleForCache()) {
    kx_tip_cache_clear();
    return false;
  }
  candidates.clear();
  if (metaScores) metaScores->clear();
  bool cachedHasMore = false;
  uint32_t cachedCount = 0;
  CandidateRowCollectContext rowCtx{&candidates, metaScores};
  const bool hit = kx_tip_cache_get(AsUtf16Ptr(reading.data()), reading.size(), modeFlags,
                                    fullResult, allowExpired, GetTickCount64(), &cachedHasMore,
                                    &cachedCount, CollectCandidateRowSink, &rowCtx);
  if (!hit || candidates.empty()) {
    candidates.clear();
    if (metaScores) metaScores->clear();
    return false;
  }
  if (hasMore) *hasMore = cachedHasMore;
  return true;
}

bool TryGetLocalLookupCache(const std::wstring& reading, uint32_t modeFlags,
                            std::vector<std::wstring>& candidates,
                            std::vector<CandidateMetaParts>* metaScores, bool fullResult = false,
                            bool* hasMore = nullptr) {
  return TryGetLocalLookupCacheInternal(reading, modeFlags, candidates, metaScores, false,
                                        fullResult, hasMore);
}

bool TryGetStaleLocalLookupCache(const std::wstring& reading, uint32_t modeFlags,
                                 std::vector<std::wstring>& candidates,
                                 std::vector<CandidateMetaParts>* metaScores,
                                 bool fullResult = false, bool* hasMore = nullptr) {
  return TryGetLocalLookupCacheInternal(reading, modeFlags, candidates, metaScores, true,
                                        fullResult, hasMore);
}

void PutLocalLookupCacheFrame(const std::wstring& reading, uint32_t modeFlags, bool fullResult,
                              const std::vector<BYTE>& frame) {
  if (frame.empty()) return;
  EnsureLocalLookupCacheInitialized();
  if (!kx_tip_cache_is_cacheable(AsUtf16Ptr(reading.data()), reading.size())) return;
  if (IsLoadedRuntimePayloadStaleForCache()) {
    kx_tip_cache_clear();
    return;
  }
  (void)kx_tip_cache_put_frame(AsUtf16Ptr(reading.data()), reading.size(), modeFlags, fullResult,
                               GetTickCount64(), frame.data(), frame.size());
}

std::wstring ToLower(std::wstring value) {
  std::transform(value.begin(), value.end(), value.begin(),
                 [](wchar_t ch) { return static_cast<wchar_t>(towlower(ch)); });
  return value;
}

std::filesystem::path ModuleDir() {
  HMODULE module = nullptr;
  if (!GetModuleHandleExW(
          GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
          reinterpret_cast<LPCWSTR>(&SrfTip_InitializeEngine), &module) ||
      !module) {
    return {};
  }
  wchar_t path[MAX_PATH] = {};
  if (!GetModuleFileNameW(module, path, MAX_PATH)) return {};
  return std::filesystem::path(path).parent_path();
}

std::filesystem::path FindHelper(const std::filesystem::path& moduleDir, const wchar_t* exeName) {
  std::error_code ec;
  std::filesystem::path current = moduleDir;
  // moduleDir sits under runtime\pkg-...\x64|x86, so the install root is one level
  // farther up than the old search depth reached.
  for (int depth = 0; depth < 4 && !current.empty(); ++depth) {
    const auto candidate = current / exeName;
    if (!candidate.empty() && std::filesystem::is_regular_file(candidate, ec)) return candidate;
    ec.clear();
    current = current.parent_path();
  }
  return {};
}

std::filesystem::path NormalizePath(const std::filesystem::path& path);
bool ResolveTrustedInstallLayout(const std::filesystem::path& moduleDir,
                                 std::filesystem::path* installRoot,
                                 std::filesystem::path* runtimeRoot);

bool IsCurrentProcessAppContainer() {
  static const bool kIsAppContainer = []() {
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return false;
    DWORD value = 0;
    DWORD bytes = 0;
    const BOOL ok = GetTokenInformation(token, TokenIsAppContainer, &value, sizeof(value), &bytes);
    CloseHandle(token);
    return ok != FALSE && value != 0;
  }();
  return kIsAppContainer;
}

std::wstring ResolvedInstallRootForModuleDir(const std::filesystem::path& moduleDir) {
  std::filesystem::path installRoot;
  if (!ResolveTrustedInstallLayout(moduleDir, &installRoot, nullptr) || installRoot.empty()) {
    return {};
  }
  return NormalizePath(installRoot).wstring();
}

std::wstring EnginePipeNameForModuleDir(const std::filesystem::path& moduleDir) {
  const std::wstring installRoot = ResolvedInstallRootForModuleDir(moduleDir);
  std::wstring name;
  kx_tip_engine_pipe_name(AsUtf16Ptr(installRoot.data()), installRoot.size(),
                          IsCurrentProcessAppContainer(), AssignUtf16Sink, &name);
  return name;
}

std::wstring EngineMutexNameForModuleDir(const std::filesystem::path& moduleDir) {
  const std::wstring installRoot = ResolvedInstallRootForModuleDir(moduleDir);
  std::wstring name;
  kx_tip_engine_mutex_name(AsUtf16Ptr(installRoot.data()), installRoot.size(), AssignUtf16Sink,
                           &name);
  return name;
}

bool AssignEngineHelperJob(HANDLE process) {
  static HANDLE job = nullptr;
  if (!process) return false;
  if (!job) {
    job = CreateJobObjectW(nullptr, L"Local\\KaixinInput_Engine_Job");
    if (!job) return false;

    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = kEngineHelperMemoryLimitBytes;
    if (!SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof(limits))) {
      CloseHandle(job);
      job = nullptr;
      return false;
    }
  }
  return AssignProcessToJobObject(job, process) != FALSE;
}

bool InstallMaintenanceActive() {
  DWORD value = 0;
  DWORD cb = sizeof(value);
  if (RegGetValueW(HKEY_CURRENT_USER, kStateRegPath, kStateInstallMaintenanceValue,
                   RRF_RT_REG_DWORD, nullptr, &value, &cb) != ERROR_SUCCESS ||
      value == 0) {
    return false;
  }

  // A killed installer must not disable the input engine forever. New
  // installers publish a boot-relative tick together with the flag. A flag
  // from an older installer (or from a previous boot) has no valid lease and
  // is therefore treated as stale.
  DWORD maintenanceTick = 0;
  cb = sizeof(maintenanceTick);
  if (RegGetValueW(HKEY_CURRENT_USER, kStateRegPath, kStateInstallMaintenanceTickValue,
                   RRF_RT_REG_DWORD, nullptr, &maintenanceTick, &cb) != ERROR_SUCCESS) {
    return false;
  }
  return GetTickCount() - maintenanceTick <= kInstallMaintenanceMaxAgeMs;
}

bool EnsureEngineHelperRunning(const std::filesystem::path& moduleDir) {
  if (IsCurrentProcessAppContainer()) return false;
  if (InstallMaintenanceActive()) return false;

  const std::wstring mutexName = EngineMutexNameForModuleDir(moduleDir);
  HANDLE mutex = OpenMutexW(SYNCHRONIZE, FALSE, mutexName.c_str());
  if (mutex) {
    CloseHandle(mutex);
    return false;
  }

  auto helperExe = FindHelper(moduleDir, L"srf_ime_engine.exe");
  if (helperExe.empty()) {
    RememberEngineFailure(ERROR_FILE_NOT_FOUND);
    return false;
  }

  const std::wstring pipeName = EnginePipeNameForModuleDir(moduleDir);
  std::wstring commandLine = L"\"" + helperExe.wstring() + L"\" --pipe-name \"" + pipeName +
                             L"\" --mutex-name \"" + mutexName + L"\"";
  std::wstring workDir = helperExe.parent_path().wstring();

  STARTUPINFOW startup = {};
  startup.cb = sizeof(startup);
  PROCESS_INFORMATION processInfo = {};
  bool started = false;
  if (CreateProcessW(helperExe.c_str(), commandLine.data(), nullptr, nullptr, FALSE,
                     CREATE_DEFAULT_ERROR_MODE | CREATE_SUSPENDED, nullptr,
                     workDir.empty() ? nullptr : workDir.c_str(), &startup, &processInfo)) {
    // Browser renderers, packaged apps, and IDE hosts commonly run inside
    // their own jobs. Our memory-limit job is optional; failure to join it
    // must not make the entire input method unavailable.
    (void)AssignEngineHelperJob(processInfo.hProcess);
    if (ResumeThread(processInfo.hThread) == static_cast<DWORD>(-1)) {
      RememberEngineFailure(GetLastError());
      TerminateProcess(processInfo.hProcess, 1);
    } else {
      started = true;
    }
    CloseHandle(processInfo.hThread);
    CloseHandle(processInfo.hProcess);
  } else {
    const DWORD code = GetLastError();
    RememberEngineFailure(code == ERROR_SUCCESS ? kEngineHealthStartupFailed : code);
  }
  return started;
}

bool WaitForEnginePipeReady(const std::filesystem::path& moduleDir, DWORD timeoutMs) {
  const std::wstring pipeName = EnginePipeNameForModuleDir(moduleDir);
  const ULONGLONG deadline = GetTickCount64() + timeoutMs;
  do {
    if (WaitNamedPipeW(pipeName.c_str(), 1)) return true;
    const DWORD error = GetLastError();
    if (error != ERROR_FILE_NOT_FOUND && error != ERROR_PIPE_BUSY && error != ERROR_SEM_TIMEOUT) {
      return false;
    }
    Sleep(20);
  } while (GetTickCount64() < deadline);
  return false;
}

std::filesystem::path NormalizePath(const std::filesystem::path& path) {
  if (path.empty()) return {};
  std::error_code ec;
  auto absolute = std::filesystem::absolute(path, ec);
  auto normalized = (ec ? path : absolute).lexically_normal();
  auto canonical = std::filesystem::weakly_canonical(normalized, ec);
  return ec ? normalized : canonical;
}

bool PathEquals(const std::filesystem::path& lhs, const std::filesystem::path& rhs) {
  return ToLower(NormalizePath(lhs).wstring()) == ToLower(NormalizePath(rhs).wstring());
}

bool PathStartsWith(const std::filesystem::path& path, const std::filesystem::path& root) {
  const auto normalizedPath = NormalizePath(path);
  const auto normalizedRoot = NormalizePath(root);
  if (normalizedPath.empty() || normalizedRoot.empty()) return false;

  auto pathIt = normalizedPath.begin();
  auto rootIt = normalizedRoot.begin();
  for (; rootIt != normalizedRoot.end(); ++rootIt, ++pathIt) {
    if (pathIt == normalizedPath.end()) return false;
    if (ToLower(pathIt->wstring()) != ToLower(rootIt->wstring())) return false;
  }
  return true;
}

std::filesystem::path GetEnvPath(const wchar_t* name) {
  const DWORD len = GetEnvironmentVariableW(name, nullptr, 0);
  if (len == 0) return {};
  std::wstring value(len, L'\0');
  if (GetEnvironmentVariableW(name, value.data(), len) == 0) return {};
  if (!value.empty() && value.back() == L'\0') value.pop_back();
  return value.empty() ? std::filesystem::path() : std::filesystem::path(value);
}

std::filesystem::path UserInstallRoot(const wchar_t* appName) {
  const auto localAppData = GetEnvPath(L"LOCALAPPDATA");
  return localAppData.empty() ? std::filesystem::path() : localAppData / L"Programs" / appName;
}

std::filesystem::path UnredirectedUserInstallRoot(const wchar_t* appName) {
  const auto profile = GetEnvPath(L"USERPROFILE");
  return profile.empty() ? std::filesystem::path()
                         : profile / L"AppData" / L"Local" / L"Programs" / appName;
}

std::vector<std::filesystem::path> MachineInstallRoots(const wchar_t* appName) {
  std::vector<std::filesystem::path> roots;
  const wchar_t* envNames[] = {L"ProgramW6432", L"ProgramFiles", L"ProgramFiles(x86)"};
  for (const wchar_t* envName : envNames) {
    const auto base = GetEnvPath(envName);
    if (base.empty()) continue;
    const auto root = base / appName;
    const bool exists = std::any_of(roots.begin(), roots.end(), [&](const auto& existing) {
      return PathEquals(existing, root);
    });
    if (!exists) roots.push_back(root);
  }
  return roots;
}

std::filesystem::path UserDataRoot(const wchar_t* appName = kAppPathName) {
  const auto localAppData = GetEnvPath(L"LOCALAPPDATA");
  return localAppData.empty() ? std::filesystem::path() : localAppData / appName;
}

bool IsTrustedInstallRoot(const std::filesystem::path& path) {
  const auto userRoot = UserInstallRoot(kAppPathName);
  if (!userRoot.empty() && PathEquals(path, userRoot)) {
    return true;
  }
  for (const auto& machineRoot : MachineInstallRoots(kAppPathName)) {
    if (!machineRoot.empty() && PathEquals(path, machineRoot)) return true;
  }
  return false;
}

bool TryResolveTrustedInstallLayoutForRoot(const std::filesystem::path& moduleDir,
                                           const std::filesystem::path& trustedRoot,
                                           std::filesystem::path* installRoot,
                                           std::filesystem::path* runtimeRoot) {
  if (trustedRoot.empty()) return false;
  if (PathEquals(moduleDir, trustedRoot)) {
    if (installRoot) *installRoot = trustedRoot;
    if (runtimeRoot) *runtimeRoot = trustedRoot;
    return true;
  }

  const auto runtimeParent = trustedRoot / L"runtime";
  if (PathEquals(moduleDir.parent_path(), runtimeParent)) {
    // The installer can move old payload directories while host processes still
    // have this DLL mapped. Trust the loaded module path even if the file no
    // longer exists at its original location.
    if (installRoot) *installRoot = trustedRoot;
    if (runtimeRoot) *runtimeRoot = moduleDir;
    return true;
  }

  const std::wstring archDirName = moduleDir.filename().wstring();
  const bool isArchRuntimeDir =
      _wcsicmp(archDirName.c_str(), L"x64") == 0 || _wcsicmp(archDirName.c_str(), L"x86") == 0;
  if (!isArchRuntimeDir) return false;
  const auto payloadDir = moduleDir.parent_path();
  if (!PathEquals(payloadDir.parent_path(), runtimeParent)) return false;

  if (installRoot) *installRoot = trustedRoot;
  if (runtimeRoot) *runtimeRoot = moduleDir;
  return true;
}

bool ResolveTrustedInstallLayout(const std::filesystem::path& moduleDir,
                                 std::filesystem::path* installRoot,
                                 std::filesystem::path* runtimeRoot) {
  if (TryResolveTrustedInstallLayoutForRoot(moduleDir, UserInstallRoot(kAppPathName), installRoot,
                                            runtimeRoot)) {
    return true;
  }
  if (TryResolveTrustedInstallLayoutForRoot(moduleDir, UnredirectedUserInstallRoot(kAppPathName),
                                            installRoot, runtimeRoot)) {
    return true;
  }
  for (const auto& machineRoot : MachineInstallRoots(kAppPathName)) {
    if (TryResolveTrustedInstallLayoutForRoot(moduleDir, machineRoot, installRoot, runtimeRoot)) {
      return true;
    }
  }
  return false;
}

std::wstring TrimAsciiWhitespace(std::wstring value) {
  while (!value.empty() && (value.back() == L' ' || value.back() == L'\t' ||
                            value.back() == L'\r' || value.back() == L'\n')) {
    value.pop_back();
  }
  size_t start = 0;
  while (start < value.size() && (value[start] == L' ' || value[start] == L'\t' ||
                                  value[start] == L'\r' || value[start] == L'\n')) {
    ++start;
  }
  return start == 0 ? value : value.substr(start);
}

std::filesystem::path CurrentRuntimePayloadRoot(const std::filesystem::path& installRoot) {
  if (installRoot.empty()) return {};
  const auto markerPath = installRoot / L"current_runtime_payload.txt";
  std::wifstream file(markerPath);
  if (!file) return {};

  std::wstring text;
  std::getline(file, text);
  text = TrimAsciiWhitespace(text);
  if (text.empty()) return {};

  std::filesystem::path markerValue(text);
  if (markerValue.is_absolute()) return {};

  const auto payloadRoot = NormalizePath(installRoot / markerValue);
  if (payloadRoot.empty() || !PathStartsWith(payloadRoot, installRoot)) return {};
  return payloadRoot;
}

bool IsArchRuntimeDirName(const std::filesystem::path& path) {
  const std::wstring name = path.filename().wstring();
  return _wcsicmp(name.c_str(), L"x64") == 0 || _wcsicmp(name.c_str(), L"x86") == 0;
}

std::filesystem::path RuntimePayloadRootForModule(const std::filesystem::path& installRoot,
                                                  const std::filesystem::path& runtimeRoot) {
  if (installRoot.empty() || runtimeRoot.empty()) return {};
  const auto runtimeParent = installRoot / L"runtime";
  if (PathEquals(runtimeRoot.parent_path(), runtimeParent)) {
    return NormalizePath(runtimeRoot);
  }
  if (IsArchRuntimeDirName(runtimeRoot) &&
      PathEquals(runtimeRoot.parent_path().parent_path(), runtimeParent)) {
    return NormalizePath(runtimeRoot.parent_path());
  }
  return {};
}

bool IsStaleRuntimePayload(const std::filesystem::path& installRoot,
                           const std::filesystem::path& runtimeRoot) {
  const auto currentPayloadRoot = CurrentRuntimePayloadRoot(installRoot);
  if (currentPayloadRoot.empty()) return false;
  const auto modulePayloadRoot = RuntimePayloadRootForModule(installRoot, runtimeRoot);
  if (modulePayloadRoot.empty()) return false;
  return !PathEquals(modulePayloadRoot, currentPayloadRoot);
}

bool IsLoadedRuntimePayloadStaleForCache() {
  const ULONGLONG now = GetTickCount64();
  const ULONGLONG last = EngineBridgeClient::Instance().lastRuntimePayloadCacheCheckTick.load(
      std::memory_order_acquire);
  if (last != 0 && now >= last && now - last < 1000) {
    return EngineBridgeClient::Instance().runtimePayloadStaleForCache.load(
        std::memory_order_acquire);
  }
  EngineBridgeClient::Instance().lastRuntimePayloadCacheCheckTick.store(now,
                                                                        std::memory_order_release);

  bool stale = false;
  const auto moduleDir = ModuleDir();
  if (!moduleDir.empty()) {
    std::filesystem::path installRoot;
    std::filesystem::path runtimeRoot;
    if (ResolveTrustedInstallLayout(moduleDir, &installRoot, &runtimeRoot)) {
      stale = IsStaleRuntimePayload(installRoot, runtimeRoot);
    }
  }
  EngineBridgeClient::Instance().runtimePayloadStaleForCache.store(stale,
                                                                   std::memory_order_release);
  if (stale) ClearLocalLookupCache();
  return stale;
}

bool IsTrustedUserDataPath(const std::filesystem::path& path) {
  const auto userRoot = UserDataRoot(kAppPathName);
  return !userRoot.empty() && PathStartsWith(path, userRoot);
}

void AppendEngineFailureLogDeduped(const std::wstring& detail);
void AppendEngineStateLogDeduped(const std::wstring& detail);

std::filesystem::path FindLexiconDirDirect(const std::filesystem::path& root) {
  if (root.empty() || !std::filesystem::is_directory(root)) return {};

  const auto lexiconDir = root / L"lexicon";
  if (std::filesystem::is_directory(lexiconDir)) return lexiconDir;

  const auto preferred = root / L"\u8bcd\u5e93-2026-03-26";
  if (std::filesystem::is_directory(preferred)) return preferred;

  std::error_code ec;
  for (const auto& entry : std::filesystem::directory_iterator(root, ec)) {
    if (ec) break;
    if (!entry.is_directory()) continue;
    const auto name = entry.path().filename().wstring();
    if (name.rfind(L"\u8bcd\u5e93-", 0) == 0) return entry.path();
  }

  return {};
}

[[maybe_unused]] bool ReadExpectedSha256(const std::filesystem::path& path, std::wstring* out,
                                         std::wstring* error) {
  std::ifstream file(path, std::ios::binary);
  if (!file) {
    if (error) *error = L"missing hash manifest: " + path.wstring();
    return false;
  }

  std::string text((std::istreambuf_iterator<char>(file)), std::istreambuf_iterator<char>());
  while (!text.empty() && isspace(static_cast<unsigned char>(text.back())))
    text.pop_back();
  size_t start = 0;
  while (start < text.size() && isspace(static_cast<unsigned char>(text[start])))
    ++start;
  text = text.substr(start);
  std::transform(text.begin(), text.end(), text.begin(),
                 [](unsigned char ch) { return static_cast<char>(tolower(ch)); });
  if (text.size() != 64 ||
      !std::all_of(text.begin(), text.end(), [](unsigned char ch) { return isxdigit(ch) != 0; })) {
    if (error) *error = L"invalid hash manifest contents: " + path.wstring();
    return false;
  }

  if (out) *out = std::wstring(text.begin(), text.end());
  return true;
}

[[maybe_unused]] bool ComputeSha256(const std::filesystem::path& path, std::wstring* out,
                                    std::wstring* error) {
  if (out) out->clear();
  if (error) error->clear();
  const std::wstring raw = path.wstring();
  if (raw.empty()) {
    if (error) *error = L"cannot open file for hashing: ";
    return false;
  }
  return kx_tip_sha256_file_hex(AsUtf16Ptr(raw.data()), raw.size(), out ? AssignUtf16Sink : nullptr,
                                out, error ? AssignUtf16Sink : nullptr, error);
}

std::filesystem::path ResolveTrustedLexiconDir(const std::filesystem::path& moduleDir,
                                               std::wstring* error) {
  std::filesystem::path installRoot;
  std::filesystem::path runtimeRoot;
  if (!ResolveTrustedInstallLayout(moduleDir, &installRoot, &runtimeRoot)) {
    if (error) *error = L"untrusted install root for lexicon lookup";
    return {};
  }
  if (IsStaleRuntimePayload(installRoot, runtimeRoot)) {
    const auto currentPayloadRoot = CurrentRuntimePayloadRoot(installRoot);
    const auto modulePayloadRoot = RuntimePayloadRootForModule(installRoot, runtimeRoot);
    std::wstring detail = L"engine init: stale runtime payload tolerated";
    if (!modulePayloadRoot.empty()) {
      detail += L"; modulePayload=";
      detail += modulePayloadRoot.wstring();
    }
    if (!currentPayloadRoot.empty()) {
      detail += L"; currentPayload=";
      detail += currentPayloadRoot.wstring();
    }
    AppendEngineStateLogDeduped(detail);
  }

  const auto bundled = FindLexiconDirDirect(installRoot);
  if (!bundled.empty()) return bundled;

  const auto userLexiconRoot = UserDataRoot(kAppPathName) / L"lexicon";
  if (IsTrustedUserDataPath(userLexiconRoot)) {
    const auto userLexicon = FindLexiconDirDirect(userLexiconRoot);
    if (!userLexicon.empty()) return userLexicon;
  }

  if (error) *error = L"trusted lexicon directory not found";
  return {};
}

std::wstring TrimRight(std::wstring value) {
  while (!value.empty()) {
    const wchar_t ch = value.back();
    if (ch == L'\r' || ch == L'\n' || ch == L' ' || ch == L'\t') {
      value.pop_back();
      continue;
    }
    break;
  }
  return value;
}

std::wstring FormatSystemError(DWORD error) {
  if (error == 0) return L"unknown error";

  LPWSTR buffer = nullptr;
  const DWORD flags =
      FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS;
  const DWORD length =
      FormatMessageW(flags, nullptr, error, 0, reinterpret_cast<LPWSTR>(&buffer), 0, nullptr);
  if (length == 0 || !buffer) {
    return L"error " + std::to_wstring(error);
  }

  std::wstring message(buffer, length);
  LocalFree(buffer);
  return TrimRight(message);
}

void SetFailureDetailLocked(const std::wstring& detail) {
  EngineBridgeClient::Instance().lastEngineFailure = detail;
}

void ClearFailureDetailLocked() {
  EngineBridgeClient::Instance().lastEngineFailure.clear();
  EngineBridgeClient::Instance().engineHealthErrorCode.store(ERROR_SUCCESS,
                                                             std::memory_order_release);
}

std::string Utf8FromWide(const std::wstring& w) {
  if (w.empty()) return {};
  const int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), static_cast<int>(w.size()), nullptr, 0,
                                    nullptr, nullptr);
  if (n <= 0) return {};
  std::string out(static_cast<size_t>(n), '\0');
  WideCharToMultiByte(CP_UTF8, 0, w.c_str(), static_cast<int>(w.size()), out.data(), n, nullptr,
                      nullptr);
  return out;
}

std::wstring LogValue(std::wstring value, size_t maxUnits = 240) {
  for (wchar_t& ch : value) {
    if (ch == L' ' || ch == L'\t' || ch == L'\r' || ch == L'\n' || ch == L',' || ch == L';' ||
        ch == L'=') {
      ch = L'_';
    }
  }
  if (value.size() > maxUnits) value.resize(maxUnits);
  return value.empty() ? L"(none)" : value;
}

void AppendEngineLogDeduped(const std::wstring& level, const std::wstring& event,
                            const std::wstring& detail) {
  static std::mutex s_logMutex;
  static std::wstring s_lastKey;
  static ULONGLONG s_lastTick = 0;
  std::lock_guard<std::mutex> guard(s_logMutex);
  const ULONGLONG now = GetTickCount64();
  const std::wstring key = level + L"\n" + event + L"\n" + detail;
  if (key == s_lastKey && now >= s_lastTick && now - s_lastTick < 60000ULL) return;
  s_lastKey = key;
  s_lastTick = now;

  const std::filesystem::path local = GetEnvPath(L"LOCALAPPDATA");
  if (local.empty()) return;
  std::error_code ec;
  const auto dir = local / kAppPathName / L"logs";
  std::filesystem::create_directories(dir, ec);
  if (ec) return;
  const auto logPath = dir / L"engine.log";

  SYSTEMTIME st{};
  GetLocalTime(&st);
  char timestamp[48];
  sprintf_s(timestamp, "%04u-%02u-%02u %02u:%02u:%02u ", static_cast<unsigned>(st.wYear),
            static_cast<unsigned>(st.wMonth), static_cast<unsigned>(st.wDay),
            static_cast<unsigned>(st.wHour), static_cast<unsigned>(st.wMinute),
            static_cast<unsigned>(st.wSecond));

  std::ofstream out(logPath, std::ios::app | std::ios::binary);
  if (!out) return;
  const std::wstring& line = detail.empty() ? L"(empty engine failure detail)" : detail;
  std::wstring structured = L"[" + level + L"] component=engine event=" + event + L" pid=";
  structured += std::to_wstring(GetCurrentProcessId());
  structured += L" tid=";
  structured += std::to_wstring(GetCurrentThreadId());
  structured += L" source=tsf_bridge detail=";
  structured += LogValue(line);
  out << timestamp << Utf8FromWide(structured) << '\n';
}

void AppendEngineFailureLogDeduped(const std::wstring& detail) {
  AppendEngineLogDeduped(L"error", L"tsf_bridge_failure", detail);
}

void AppendEngineStateLogDeduped(const std::wstring& detail) {
  AppendEngineLogDeduped(L"basic", L"tsf_bridge_state", detail);
}

std::wstring CurrentLocalTimestampText() {
  SYSTEMTIME st{};
  GetLocalTime(&st);
  wchar_t buffer[32] = {};
  swprintf_s(buffer, L"%04u-%02u-%02u %02u:%02u:%02u", static_cast<unsigned>(st.wYear),
             static_cast<unsigned>(st.wMonth), static_cast<unsigned>(st.wDay),
             static_cast<unsigned>(st.wHour), static_cast<unsigned>(st.wMinute),
             static_cast<unsigned>(st.wSecond));
  return buffer;
}

void WriteStateStringValue(const wchar_t* name, const std::wstring& value) {
#ifdef SRF_IDLE_RECOVERY_TEST
  (void)name;
  (void)value;
  return;
#endif
  if (IsCurrentProcessAppContainer()) return;
  HKEY key = nullptr;
  if (RegCreateKeyExW(HKEY_CURRENT_USER, kStateRegPath, 0, nullptr, 0, KEY_SET_VALUE, nullptr, &key,
                      nullptr) != ERROR_SUCCESS) {
    return;
  }
  const DWORD bytes = static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t));
  RegSetValueExW(key, name, 0, REG_SZ, reinterpret_cast<const BYTE*>(value.c_str()), bytes);
  RegCloseKey(key);
}

void WriteStateDwordValue(const wchar_t* name, DWORD value) {
#ifdef SRF_IDLE_RECOVERY_TEST
  (void)name;
  (void)value;
  return;
#endif
  if (IsCurrentProcessAppContainer()) return;
  HKEY key = nullptr;
  if (RegCreateKeyExW(HKEY_CURRENT_USER, kStateRegPath, 0, nullptr, 0, KEY_SET_VALUE, nullptr, &key,
                      nullptr) != ERROR_SUCCESS) {
    return;
  }
  RegSetValueExW(key, name, 0, REG_DWORD, reinterpret_cast<const BYTE*>(&value), sizeof(value));
  RegCloseKey(key);
}

void WriteStateBinaryValue(const wchar_t* name, const BYTE* value, DWORD bytes) {
#ifdef SRF_IDLE_RECOVERY_TEST
  (void)name;
  (void)value;
  (void)bytes;
  return;
#endif
  if (IsCurrentProcessAppContainer()) return;
  HKEY key = nullptr;
  if (RegCreateKeyExW(HKEY_CURRENT_USER, kStateRegPath, 0, nullptr, 0, KEY_SET_VALUE, nullptr, &key,
                      nullptr) != ERROR_SUCCESS) {
    return;
  }
  RegSetValueExW(key, name, 0, REG_BINARY, value, bytes);
  RegCloseKey(key);
}

void PublishEngineState(SrfEngineState state, DWORD errorCode = ERROR_SUCCESS,
                        const wchar_t* reasonCode = L"unspecified") {
  const SrfEngineState previous =
      EngineBridgeClient::Instance().engineState.exchange(state, std::memory_order_acq_rel);
  if (previous != state) {
    WriteStateDwordValue(kStateEngineStateValue, static_cast<DWORD>(state));
  }
  if (state == SrfEngineState::Failed) {
    if (errorCode != ERROR_SUCCESS) {
      EngineBridgeClient::Instance().engineHealthErrorCode.store(errorCode,
                                                                 std::memory_order_release);
    } else {
      DWORD expected = ERROR_SUCCESS;
      EngineBridgeClient::Instance().engineHealthErrorCode.compare_exchange_strong(
          expected, kEngineHealthFailureUnspecified, std::memory_order_acq_rel);
    }
  } else {
    EngineBridgeClient::Instance().engineHealthErrorCode.store(ERROR_SUCCESS,
                                                               std::memory_order_release);
  }
  const EngineHealthRecordV1 record{
      kEngineHealthRecordMagic,
      1,
      static_cast<BYTE>(state),
      0,
      GetCurrentProcessId(),
      GetTickCount64(),
      EngineBridgeClient::Instance().engineHealthErrorCode.load(std::memory_order_acquire)};
  const std::wstring healthValue = L"EngineHealthV2_" + WideFromUtf8(SRF_APP_VERSION);
  WriteStateBinaryValue(healthValue.c_str(), reinterpret_cast<const BYTE*>(&record),
                        sizeof(record));
  if (previous != state) {
    AppendEngineLogDeduped(
        state == SrfEngineState::Failed ? L"error" : L"basic", L"tsf_bridge_transition",
        L"from=" + std::to_wstring(static_cast<unsigned>(previous)) + L" to=" +
            std::to_wstring(static_cast<unsigned>(state)) + L" helper_pid=" +
            std::to_wstring(
                EngineBridgeClient::Instance().engineHelperPid.load(std::memory_order_acquire)) +
            L" error_code=" + std::to_wstring(record.errorCode) + L" reason_code=" + reasonCode);
  }
}

void WriteEngineRecoveryState(const std::wstring& reason) {
  WriteStateStringValue(kStateLastEngineRecoveryReasonValue,
                        reason.empty() ? L"(empty recovery reason)" : reason);
  WriteStateStringValue(kStateLastEngineRecoveryTimeValue, CurrentLocalTimestampText());
}

const wchar_t* RemoteCommandLabel(EnginePipeCommand command) {
  switch (command) {
    case EnginePipeCommand::Init:
      return L"init";
    case EnginePipeCommand::Lookup:
      return L"lookup";
    case EnginePipeCommand::Learn:
      return L"learn";
    case EnginePipeCommand::SyllableBounds:
      return L"syllable-bounds";
    case EnginePipeCommand::RecordClipboard:
      return L"record-clipboard";
    case EnginePipeCommand::SetCandidatePin:
      return L"set-candidate-pin";
    case EnginePipeCommand::Health:
      return L"health";
    case EnginePipeCommand::ResolveClipboard:
      return L"resolve-clipboard";
    case EnginePipeCommand::Shutdown:
      return L"shutdown";
    case EnginePipeCommand::LearnCorrection:
      return L"learn-correction";
    case EnginePipeCommand::LearnSelectionFeedback:
      return L"learn-selection-feedback";
    case EnginePipeCommand::CandidateAction:
      return L"candidate-action";
    case EnginePipeCommand::ResetLearningContext:
      return L"reset-learning-context";
    case EnginePipeCommand::CancelLookup:
      return L"cancel-lookup";
    case EnginePipeCommand::LearnStatus:
      return L"learn-status";
  }
  return L"unknown";
}

std::wstring RemoteStatusError(EnginePipeCommand command, int status,
                               const std::vector<BYTE>* payload = nullptr) {
  std::wstring message = L"shared engine ";
  message += RemoteCommandLabel(command);
  if (status == kRustFfiPanicRc) {
    message +=
        L" failed because the helper process panicked; details may be in "
        L"%LOCALAPPDATA%\\kaixin\\logs\\engine.log";
    return message;
  }
  std::wstring detail;
  if (payload && !payload->empty()) {
    (void)kx_tip_wire_decode_error_payload(payload->data(), payload->size(), AssignUtf16Sink,
                                           &detail);
  }
  if (!detail.empty()) {
    message += L" failed: ";
    message += detail;
    message += L" (rc=";
    message += std::to_wstring(status);
    message += L")";
    return message;
  }
  message += L" failed, rc=";
  message += std::to_wstring(status);
  return message;
}

bool IsPipeDisconnectSystemError(DWORD error) {
  return error == ERROR_NO_DATA || error == ERROR_BROKEN_PIPE || error == ERROR_PIPE_NOT_CONNECTED;
}

bool IsPipeDisconnectError(const std::wstring& error) {
  return error.find(L" [pipe-disconnect]") != std::wstring::npos;
}

bool IsTransientRemoteLookupError(const std::wstring& error) {
  return error.find(L" timed out after ") != std::wstring::npos ||
         error.find(L" ERROR_OPERATION_ABORTED") != std::wstring::npos ||
         IsPipeDisconnectError(error);
}

bool IsLookupTimeoutError(const std::wstring& error) {
  return error.find(L"lookup") != std::wstring::npos &&
         error.find(L" timed out after ") != std::wstring::npos;
}

bool IsRemoteEngineBusyError(const std::wstring& error) {
  return error.find(L"shared engine busy") != std::wstring::npos;
}

void PublishLatestLookupRequestId(unsigned long long requestId) {
  if (requestId == 0) return;
  const ULONGLONG now = GetTickCount64();
  EngineBridgeClient::Instance().lastInteractiveLookupTick.store(now, std::memory_order_release);
  unsigned long long current =
      EngineBridgeClient::Instance().latestLookupRequestId.load(std::memory_order_acquire);
  while (requestId > current &&
         !EngineBridgeClient::Instance().latestLookupRequestId.compare_exchange_weak(
             current, requestId, std::memory_order_acq_rel, std::memory_order_acquire)) {
  }
}

bool IsLookupRequestSuperseded(unsigned long long requestId) {
  return requestId != 0 && EngineBridgeClient::Instance().latestLookupRequestId.load(
                               std::memory_order_acquire) > requestId;
}

bool IsLookupSupersededError(const std::wstring& error) {
  return error.find(L"lookup superseded") != std::wstring::npos;
}

void ResetLookupTimeoutStreak() {
  EngineBridgeClient::Instance().consecutiveLookupTimeouts.store(0, std::memory_order_release);
}

bool ShouldRestartHelperAfterLookupTimeout() {
  const unsigned streak = EngineBridgeClient::Instance().consecutiveLookupTimeouts.fetch_add(
                              1, std::memory_order_acq_rel) +
                          1;
  if (streak < kLookupTimeoutRestartThreshold) return false;

  const ULONGLONG now = GetTickCount64();
  // Limit repeated restarts even when a machine remains slow for minutes.
  static std::mutex restartWindowMutex;
  static std::deque<ULONGLONG> restarts;
  std::lock_guard<std::mutex> windowGuard(restartWindowMutex);
  while (!restarts.empty() && now - restarts.front() >= kLookupRestartWindowMs) {
    restarts.pop_front();
  }
  if (restarts.size() >= kLookupRestartWindowLimit) return false;
  ULONGLONG last =
      EngineBridgeClient::Instance().lastLookupTimeoutRestartTick.load(std::memory_order_acquire);
  while (last == 0 || now < last || now - last >= kLookupTimeoutRestartCooldownMs) {
    if (EngineBridgeClient::Instance().lastLookupTimeoutRestartTick.compare_exchange_weak(
            last, now, std::memory_order_acq_rel, std::memory_order_acquire)) {
      ResetLookupTimeoutStreak();
      restarts.push_back(now);
      return true;
    }
  }
  return false;
}

DWORD TimeoutMsForCommand(EnginePipeCommand command) {
  switch (command) {
    case EnginePipeCommand::Init:
      return kEnginePipeInitTimeoutMs;
    case EnginePipeCommand::Lookup:
      return kEnginePipeLookupTimeoutMs;
    case EnginePipeCommand::Learn:
      return kEnginePipeLearnTimeoutMs;
    case EnginePipeCommand::SyllableBounds:
      return kEnginePipeSyllableTimeoutMs;
    case EnginePipeCommand::RecordClipboard:
      return kEnginePipeClipboardTimeoutMs;
    case EnginePipeCommand::ResolveClipboard:
      return kEnginePipeClipboardTimeoutMs;
    case EnginePipeCommand::SetCandidatePin:
    case EnginePipeCommand::CandidateAction:
    case EnginePipeCommand::ResetLearningContext:
      return kEnginePipeLearnTimeoutMs;
    case EnginePipeCommand::LearnCorrection:
    case EnginePipeCommand::LearnSelectionFeedback:
      return kEnginePipeLearnTimeoutMs;
    case EnginePipeCommand::LearnStatus:
      return kEnginePipeLearnStatusTimeoutMs;
    case EnginePipeCommand::Health:
      return kEnginePipeHealthTimeoutMs;
    case EnginePipeCommand::Shutdown:
      return kEnginePipeShutdownTimeoutMs;
    case EnginePipeCommand::CancelLookup:
      return kEnginePipeCancelTimeoutMs;
  }
  return kEnginePipeLookupTimeoutMs;
}

DWORD RetryTimeoutMsForCommand(EnginePipeCommand command, DWORD timeoutMs) {
  switch (command) {
    case EnginePipeCommand::Lookup:
      return kEnginePipeLookupRetryTimeoutMs;
    case EnginePipeCommand::Init:
      return timeoutMs;
    case EnginePipeCommand::Learn:
    case EnginePipeCommand::SyllableBounds:
    case EnginePipeCommand::RecordClipboard:
    case EnginePipeCommand::ResolveClipboard:
    case EnginePipeCommand::SetCandidatePin:
    case EnginePipeCommand::CandidateAction:
    case EnginePipeCommand::ResetLearningContext:
    case EnginePipeCommand::LearnCorrection:
    case EnginePipeCommand::LearnSelectionFeedback:
    case EnginePipeCommand::Health:
    case EnginePipeCommand::Shutdown:
    case EnginePipeCommand::CancelLookup:
    case EnginePipeCommand::LearnStatus:
      return timeoutMs;
  }
  return timeoutMs;
}

void EngineBridgeClient::InvalidateRemoteBackendLocked() {
  ClearLocalLookupCache();
  SetLocalLookupCacheSignature(std::wstring());
  ClosePipeLocked();
  if (connection.backend == EngineBackend::Remote) {
    connection.backend = EngineBackend::None;
    connection.initialized = false;
    connection.loadedLexiconDir.clear();
    connection.buildId.clear();
    connection.cacheSignature.clear();
  }
}

bool AwaitPipeIo(SrfOverlappedIo& operation, DWORD timeoutMs, DWORD* transferred,
                 EnginePipeCommand command, const wchar_t* stage, std::wstring* error) {
  if (operation.Await(timeoutMs, transferred)) return true;
  const DWORD lastError = GetLastError();
  RememberEngineFailure(lastError);
  if (error) {
    *error = L"shared engine pipe ";
    *error += RemoteCommandLabel(command);
    *error += L" ";
    *error += stage;
    if (lastError == ERROR_TIMEOUT) {
      *error += L" timed out after ";
      *error += std::to_wstring(timeoutMs);
      *error += L" ms";
    } else {
      *error += L" failed: ";
      *error += FormatSystemError(lastError);
      if (IsPipeDisconnectSystemError(lastError)) *error += L" [pipe-disconnect]";
    }
  }
  return false;
}

bool WritePipeMessageWithTimeout(HANDLE handle, const void* buffer, size_t bytes, DWORD timeoutMs,
                                 EnginePipeCommand command, const wchar_t* stage,
                                 std::wstring* error) {
  if (!buffer || bytes == 0) return true;

  auto operation = SrfOverlappedIo::Create(handle, bytes);
  if (!operation) {
    if (error) {
      *error = L"Create I/O operation failed for shared engine pipe write: ";
      *error += FormatSystemError(GetLastError());
    }
    return false;
  }

  std::copy_n(static_cast<const BYTE*>(buffer), bytes, operation->buffer.data());

  DWORD transferred = 0;
  const BOOL ok = WriteFile(operation->handle, operation->buffer.data(), static_cast<DWORD>(bytes),
                            &transferred, &operation->overlapped);
  if (!ok) {
    const DWORD lastError = GetLastError();
    if (lastError != ERROR_IO_PENDING) {
      if (error) {
        *error = L"shared engine pipe ";
        *error += RemoteCommandLabel(command);
        *error += L" ";
        *error += stage;
        *error += L" write failed: ";
        *error += FormatSystemError(lastError);
        if (IsPipeDisconnectSystemError(lastError)) *error += L" [pipe-disconnect]";
      }
      return false;
    }

    operation->pending = true;
    if (!AwaitPipeIo(*operation, timeoutMs, &transferred, command, stage, error)) {
      return false;
    }
  }

  if (transferred != bytes) {
    if (error) {
      *error = L"shared engine pipe ";
      *error += RemoteCommandLabel(command);
      *error += L" ";
      *error += stage;
      *error += L" write was truncated";
    }
    return false;
  }
  return true;
}

bool ReadPipeMessageWithTimeout(HANDLE handle, void* buffer, size_t bytes, DWORD timeoutMs,
                                EnginePipeCommand command, const wchar_t* stage,
                                std::wstring* error) {
  if (!buffer || bytes == 0) return true;

  auto operation = SrfOverlappedIo::Create(handle, bytes);
  if (!operation) {
    if (error) {
      *error = L"Create I/O operation failed for shared engine pipe read: ";
      *error += FormatSystemError(GetLastError());
    }
    return false;
  }

  DWORD transferred = 0;
  const BOOL ok = ReadFile(operation->handle, operation->buffer.data(), static_cast<DWORD>(bytes),
                           &transferred, &operation->overlapped);
  if (!ok) {
    const DWORD lastError = GetLastError();
    if (lastError != ERROR_IO_PENDING) {
      if (error) {
        *error = L"shared engine pipe ";
        *error += RemoteCommandLabel(command);
        *error += L" ";
        *error += stage;
        *error += L" read failed: ";
        *error += FormatSystemError(lastError);
        if (IsPipeDisconnectSystemError(lastError)) *error += L" [pipe-disconnect]";
      }
      return false;
    }

    operation->pending = true;
    if (!AwaitPipeIo(*operation, timeoutMs, &transferred, command, stage, error)) {
      return false;
    }
  }

  if (transferred != bytes) {
    if (error) {
      *error = L"shared engine pipe ";
      *error += RemoteCommandLabel(command);
      *error += L" ";
      *error += stage;
      *error += L" response was truncated";
    }
    return false;
  }
  std::copy_n(operation->buffer.data(), bytes, static_cast<BYTE*>(buffer));
  return true;
}

bool EngineBridgeClient::EnsureRemoteConnectionLocked(EnginePipeCommand command, DWORD timeoutMs,
                                                      std::wstring* error) {
  if (connection.pipe != nullptr && connection.pipe != INVALID_HANDLE_VALUE) return true;

  const std::wstring pipeName = EnginePipeNameForModuleDir(ModuleDir());
  const ULONGLONG deadline = GetTickCount64() + timeoutMs;
  while (true) {
    HANDLE pipe = CreateFileW(
        pipeName.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING,
        FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, nullptr);
    if (pipe != INVALID_HANDLE_VALUE) {
      DWORD mode = PIPE_READMODE_MESSAGE;
      if (!SetNamedPipeHandleState(pipe, &mode, nullptr, nullptr)) {
        if (error) *error = L"SetNamedPipeHandleState failed: " + FormatSystemError(GetLastError());
        CloseHandle(pipe);
        return false;
      }
      connection.pipe = pipe;
      DWORD helperPid = 0;
      (void)GetNamedPipeServerProcessId(pipe, &helperPid);
      engineHelperPid.store(helperPid, std::memory_order_release);
      return true;
    }

    const DWORD lastError = GetLastError();
    if (lastError != ERROR_FILE_NOT_FOUND && lastError != ERROR_PIPE_BUSY) {
      RememberEngineFailure(lastError);
      if (error) *error = L"CreateFileW(pipe) failed: " + FormatSystemError(lastError);
      return false;
    }

    if (GetTickCount64() >= deadline) {
      RememberEngineFailure(ERROR_TIMEOUT);
      if (error) {
        *error = L"shared engine pipe ";
        *error += RemoteCommandLabel(command);
        *error += L" connection timed out after ";
        *error += std::to_wstring(timeoutMs);
        *error += L" ms";
      }
      return false;
    }

    if (lastError == ERROR_PIPE_BUSY) {
      const ULONGLONG remaining64 =
          deadline > GetTickCount64() ? (deadline - GetTickCount64()) : 0ULL;
      const DWORD remaining = static_cast<DWORD>(
          remaining64 < static_cast<ULONGLONG>(kEnginePipeRetrySleepMs) ? remaining64
                                                                        : kEnginePipeRetrySleepMs);
      if (!WaitNamedPipeW(pipeName.c_str(), remaining == 0 ? 1 : remaining)) {
        Sleep(remaining == 0 ? 1 : remaining);
      }
    } else {
      const ULONGLONG remaining64 =
          deadline > GetTickCount64() ? (deadline - GetTickCount64()) : 0ULL;
      const DWORD remaining = static_cast<DWORD>(
          remaining64 < static_cast<ULONGLONG>(kEnginePipeRetrySleepMs) ? remaining64
                                                                        : kEnginePipeRetrySleepMs);
      Sleep(remaining == 0 ? 1 : remaining);
    }
  }
}

bool EngineBridgeClient::SendRemoteRequestLocked(EnginePipeCommand command,
                                                 const std::vector<BYTE>& payload, int* status,
                                                 std::vector<BYTE>* responsePayload,
                                                 std::wstring* error,
                                                 unsigned long long requestId) {
  const auto logFailure = [&](const wchar_t* stage, int result) {
    AppendEngineLogDeduped(L"error", L"tsf_bridge_request_failed",
                           L"command=" + std::to_wstring(static_cast<unsigned>(command)) +
                               L" request_id=" + std::to_wstring(requestId) + L" helper_pid=" +
                               std::to_wstring(engineHelperPid.load(std::memory_order_acquire)) +
                               L" stage=" + stage + L" status=" + std::to_wstring(result));
  };
  if (status) *status = -1;
  if (responsePayload) responsePayload->clear();
  const DWORD timeoutMs = TimeoutMsForCommand(command);
  if (!EnsureRemoteConnectionLocked(command, timeoutMs, error)) {
    logFailure(L"connect", -1);
    return false;
  }

  BYTE header[12] = {};
  kx_tip_wire_encode_request_header(static_cast<uint16_t>(command),
                                    static_cast<uint32_t>(payload.size()), header);
  if (!WritePipeMessageWithTimeout(connection.pipe, header, sizeof(header), timeoutMs, command,
                                   L"request-header", error) ||
      (!payload.empty() &&
       !WritePipeMessageWithTimeout(connection.pipe, payload.data(), payload.size(), timeoutMs,
                                    command, L"request-payload", error))) {
    logFailure(L"write", -1);
    InvalidateRemoteBackendLocked();
    return false;
  }

  BYTE responseHeader[kEnginePipeResponseHeaderBytes] = {};
  bool readOk = ReadPipeMessageWithTimeout(connection.pipe, responseHeader, sizeof(responseHeader),
                                           timeoutMs, command, L"response-header", error);
  if (!readOk && error && error->find(L" timed out after ") != std::wstring::npos &&
      (command == EnginePipeCommand::Lookup || command == EnginePipeCommand::Init)) {
    // Retry once with a wider timeout budget. Lookup can be busy in the
    // engine; Init can contend with lexicon loading or warmup.
    if (error) error->clear();
    const DWORD retryTimeoutMs = RetryTimeoutMsForCommand(command, timeoutMs);
    readOk = ReadPipeMessageWithTimeout(connection.pipe, responseHeader, sizeof(responseHeader),
                                        retryTimeoutMs, command, L"response-header(retry)", error);
  }
  if (!readOk) {
    logFailure(L"read_header", -1);
    InvalidateRemoteBackendLocked();
    return false;
  }

  int32_t responseStatus = -1;
  uint32_t responseSize = 0;
  std::wstring headerError;
  if (!kx_tip_wire_decode_response_header(responseHeader, static_cast<uint16_t>(command),
                                          static_cast<uint32_t>(command == EnginePipeCommand::ResolveClipboard
                                              ? 4 + 2 * kMaxClipboardTextUnits
                                              : kEnginePipeMaxResponseBytes),
                                          &responseStatus, &responseSize, AssignUtf16Sink,
                                          &headerError)) {
    if (headerError.find(L"version") != std::wstring::npos ||
        headerError.find(L"protocol") != std::wstring::npos) {
      engineHealthErrorCode.store(kEngineHealthVersionMismatch, std::memory_order_release);
    }
    logFailure(L"response_header", responseStatus);
    if (error) {
      *error = headerError.empty() ? L"shared engine pipe returned an invalid response header"
                                   : headerError;
    }
    InvalidateRemoteBackendLocked();
    return false;
  }

  if (responsePayload && responseSize > 0) {
    responsePayload->resize(responseSize);
    if (!ReadPipeMessageWithTimeout(connection.pipe, responsePayload->data(),
                                    responsePayload->size(), timeoutMs, command,
                                    L"response-payload", error)) {
      logFailure(L"read_payload", responseStatus);
      InvalidateRemoteBackendLocked();
      return false;
    }
  } else if (responseSize > 0) {
    std::vector<BYTE> sink(responseSize);
    if (!ReadPipeMessageWithTimeout(connection.pipe, sink.data(), sink.size(), timeoutMs, command,
                                    L"response-payload", error)) {
      logFailure(L"read_payload", responseStatus);
      InvalidateRemoteBackendLocked();
      return false;
    }
  }

  if (status) *status = responseStatus;
  if (responseStatus != 0 && !(command == EnginePipeCommand::Lookup && requestId == 0 &&
                               responseStatus == kRustEngineBusyRc)) {
    logFailure(L"remote_status", responseStatus);
  }
  if (command == EnginePipeCommand::Shutdown) ClosePipeLocked();
  return true;
}

bool SendLookupCancelRequest(unsigned long long supersedingRequestId) {
  if (supersedingRequestId == 0) return false;
  const std::wstring pipeName = EnginePipeNameForModuleDir(ModuleDir());
  HANDLE pipe = INVALID_HANDLE_VALUE;
  for (int attempt = 0; attempt < 2; ++attempt) {
    pipe = CreateFileW(pipeName.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING,
                       FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                       nullptr);
    if (pipe != INVALID_HANDLE_VALUE) break;
    if (GetLastError() != ERROR_PIPE_BUSY || attempt != 0) return false;
    if (!WaitNamedPipeW(pipeName.c_str(), kEnginePipeCancelTimeoutMs)) return false;
  }
  if (pipe == INVALID_HANDLE_VALUE) return false;

  auto closePipe = [&]() {
    if (pipe != INVALID_HANDLE_VALUE) {
      CloseHandle(pipe);
      pipe = INVALID_HANDLE_VALUE;
    }
  };
  DWORD mode = PIPE_READMODE_MESSAGE;
  if (!SetNamedPipeHandleState(pipe, &mode, nullptr, nullptr)) {
    closePipe();
    return false;
  }

  std::vector<BYTE> payload;
  if (!kx_tip_wire_encode_cancel_lookup(static_cast<uint64_t>(supersedingRequestId),
                                        AssignBytesSink, &payload)) {
    closePipe();
    return false;
  }
  BYTE header[12] = {};
  kx_tip_wire_encode_request_header(static_cast<uint16_t>(EnginePipeCommand::CancelLookup),
                                    static_cast<uint32_t>(payload.size()), header);

  std::wstring error;
  if (!WritePipeMessageWithTimeout(pipe, header, sizeof(header), kEnginePipeCancelTimeoutMs,
                                   EnginePipeCommand::CancelLookup, L"request-header", &error) ||
      !WritePipeMessageWithTimeout(pipe, payload.data(), payload.size(), kEnginePipeCancelTimeoutMs,
                                   EnginePipeCommand::CancelLookup, L"request-payload", &error)) {
    closePipe();
    return false;
  }

  BYTE responseHeader[kEnginePipeResponseHeaderBytes] = {};
  if (!ReadPipeMessageWithTimeout(pipe, responseHeader, sizeof(responseHeader),
                                  kEnginePipeCancelTimeoutMs, EnginePipeCommand::CancelLookup,
                                  L"response-header", &error)) {
    closePipe();
    return false;
  }
  closePipe();
  int32_t status = -1;
  uint32_t responseSize = 0;
  return kx_tip_wire_decode_response_header(responseHeader,
                                            static_cast<uint16_t>(EnginePipeCommand::CancelLookup),
                                            0, &status, &responseSize, nullptr, nullptr) &&
         status == 0 && responseSize == 0;
}

void LookupCancelWorkerMain() {
  for (;;) {
    const unsigned long long target =
        EngineBridgeClient::Instance().latestLookupCancelRequestId.load(std::memory_order_acquire);
    (void)SendLookupCancelRequest(target);
    if (EngineBridgeClient::Instance().latestLookupCancelRequestId.load(
            std::memory_order_acquire) != target)
      continue;

    EngineBridgeClient::Instance().lookupCancelWorkerRunning.store(false,
                                                                   std::memory_order_release);
    if (EngineBridgeClient::Instance().latestLookupCancelRequestId.load(
            std::memory_order_acquire) == target)
      return;

    bool expected = false;
    if (!EngineBridgeClient::Instance().lookupCancelWorkerRunning.compare_exchange_strong(
            expected, true, std::memory_order_acq_rel, std::memory_order_acquire)) {
      return;
    }
  }
}

bool RequestRemoteHelperShutdownLocked(std::wstring* error) {
  if (IsCurrentProcessAppContainer()) {
    if (error) *error = L"sandboxed host cannot shut down shared engine";
    return false;
  }
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_cap_only(false, AssignBytesSink, &payload,
                                   error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }
  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::Shutdown, payload,
                                                              &status, &response, error)) {
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }
  EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::Shutdown, status, &response);
    return false;
  }
  return true;
}

bool EnsureRemoteLoadedLocked(const std::filesystem::path& lexiconDir, std::wstring* error) {
  const bool appContainer = IsCurrentProcessAppContainer();
  if (EngineBridgeClient::Instance().connection.initialized &&
      EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote &&
      (appContainer ||
       PathEquals(EngineBridgeClient::Instance().connection.loadedLexiconDir, lexiconDir))) {
    return true;
  }

  const std::wstring requestedLexicon = appContainer ? std::wstring() : lexiconDir.wstring();
  std::vector<BYTE> payload;
  if (!kx_tip_wire_encode_init(AsUtf16Ptr(requestedLexicon.data()), requestedLexicon.size(),
                               AssignBytesSink, &payload)) {
    if (error) *error = L"failed to encode init request";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::Init, payload,
                                                              &status, &response, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::Init, status, &response);
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }

  EngineBridgeClient::Instance().connection.backend = EngineBackend::Remote;
  EngineBridgeClient::Instance().connection.initialized = true;
  EngineBridgeClient::Instance().connection.loadedLexiconDir = lexiconDir;
  return true;
}

bool VerifyRemoteInstanceLocked(const std::filesystem::path& moduleDir, std::wstring* error) {
  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::Health, {},
                                                              &status, &response, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::Health, status, &response);
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }

  DecodedHealthInfo health;
  const bool parsed = kx_tip_wire_decode_health_response(SafeBytesPtr(response), response.size(),
                                                         AssignHealthSink, &health);
  if (!parsed || health.protoVer != kEnginePipeVersion) {
    if (parsed && health.protoVer != kEnginePipeVersion) {
      EngineBridgeClient::Instance().engineHealthErrorCode.store(kEngineHealthVersionMismatch,
                                                                 std::memory_order_release);
    }
    if (error) *error = L"shared engine health response was invalid";
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }

  const std::wstring expectedBuildId = ExpectedEngineBuildId();
  // Wire protocol compatibility (checked above) allows an already-loaded TSF
  // DLL in open host apps to keep talking to a newly upgraded shared helper
  // across in-place upgrades until those host apps restart.
  if (!EngineBuildIdHasExpectedVersion(health.buildId)) {
    std::wstring notice =
        L"shared engine helper app version differs; accepting protocol-compatible helper: helper=";
    notice += health.buildId.empty() ? L"(empty)" : health.buildId;
    notice += L", expected=";
    notice += expectedBuildId;
    AppendEngineStateLogDeduped(notice);
    ClearLocalLookupCache();
  } else if (_wcsicmp(health.buildId.c_str(), expectedBuildId.c_str()) != 0) {
    std::wstring mismatch =
        L"shared engine helper build id differs; accepting compatible helper: helper=";
    mismatch += health.buildId;
    mismatch += L", expected=";
    mismatch += expectedBuildId;
    AppendEngineStateLogDeduped(mismatch);
  }

  const std::wstring expectedPipeName = EnginePipeNameForModuleDir(moduleDir);
  const std::wstring expectedMutexName = EngineMutexNameForModuleDir(moduleDir);
  if ((!health.pipeName.empty() &&
       _wcsicmp(health.pipeName.c_str(), expectedPipeName.c_str()) != 0) ||
      (!health.mutexName.empty() &&
       _wcsicmp(health.mutexName.c_str(), expectedMutexName.c_str()) != 0)) {
    if (error) {
      *error = L"shared engine helper IPC identity mismatch: helper_pipe=";
      *error += health.pipeName;
      *error += L", expected_pipe=";
      *error += expectedPipeName;
      *error += L", helper_mutex=";
      *error += health.mutexName;
      *error += L", expected_mutex=";
      *error += expectedMutexName;
    }
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }

  std::filesystem::path expectedInstallRoot;
  if (ResolveTrustedInstallLayout(moduleDir, &expectedInstallRoot, nullptr) &&
      !expectedInstallRoot.empty() && !health.installRoot.empty() &&
      !PathStartsWith(std::filesystem::path(health.installRoot), expectedInstallRoot)) {
    if (error) {
      *error = L"shared engine helper install root mismatch: helper=";
      *error += health.installRoot;
      *error += L", tip=";
      *error += expectedInstallRoot.wstring();
    }
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    return false;
  }
  if (_wcsicmp(health.lexiconState.c_str(), L"busy") == 0) {
    EngineBridgeClient::Instance().connection.buildId = health.buildId;
    AppendEngineStateLogDeduped(L"shared helper health busy: build=" + health.buildId);
    return true;
  }
  if (health.cacheSignature.empty()) {
    health.cacheSignature = L"build=" + health.buildId + L";model=" + health.modelHash +
                            L";lexicon_state=" + health.lexiconState + L";lexicon=" +
                            health.targetLexicon;
  }
  EngineBridgeClient::Instance().connection.buildId = health.buildId;
  EngineBridgeClient::Instance().connection.cacheSignature = health.cacheSignature;
  SetLocalLookupCacheSignature(health.cacheSignature);
  AppendEngineStateLogDeduped(L"shared helper health ok: build=" + health.buildId +
                              L"; lexicon_state=" + health.lexiconState + L"; full_in_flight=" +
                              std::to_wstring(health.fullInFlight));
  return true;
}

bool RemoteLookupLocked(const std::wstring& reading, unsigned long long requestId,
                        std::vector<std::wstring>* candidates,
                        std::vector<CandidateMetaParts>* metaScores, int* count,
                        std::wstring* error, bool fullResult = false, bool* hasMore = nullptr) {
  if (!candidates || !count) return false;
  candidates->clear();
  if (metaScores) metaScores->clear();
  *count = 0;
  if (hasMore) *hasMore = false;

  std::vector<BYTE>& payload = RemoteLookupPayloadScratch();
  payload.clear();
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_lookup(IsCurrentProcessAppContainer(),
                                 EngineBridgeClient::Instance().connection.pendingModeFlags,
                                 AsUtf16Ptr(reading.data()), reading.size(),
                                 static_cast<uint64_t>(requestId), fullResult, AssignBytesSink,
                                 &payload, error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE>& response = RemoteLookupResponseScratch();
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(
          EnginePipeCommand::Lookup, payload, &status, &response, error, requestId)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::Lookup, status, &response);
    return false;
  }
  bool decodedHasMore = false;
  uint32_t decodedCount = 0;
  std::wstring parseError;
  CandidateRowCollectContext rowCtx{candidates, metaScores};
  if (kx_tip_wire_decode_lookup_response(SafeBytesPtr(response), response.size(), &decodedHasMore,
                                         &decodedCount, CollectCandidateRowSink, &rowCtx,
                                         AssignUtf16Sink, &parseError)) {
    if (hasMore) *hasMore = decodedHasMore;
    *count = static_cast<int>(candidates->size());
    return true;
  }
  candidates->clear();
  if (metaScores) metaScores->clear();
  *count = 0;
  if (error) {
    *error = parseError;
    if (error->empty()) *error = L"shared engine lookup response could not be parsed";
  }
  return false;
}

bool IsFatalRemoteLearnStatus(int status) {
  return status == kRustAuthDeniedRc || status == kRustFfiPanicRc;
}

bool RemoteLearnStatusLocked(uint64_t completionId, bool* pending, std::wstring* error,
                             bool* fatalBackendError = nullptr) {
  if (pending) *pending = false;
  if (fatalBackendError) *fatalBackendError = false;
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_learn_status(IsCurrentProcessAppContainer(), completionId,
                                       AssignBytesSink, &payload, error ? AssignUtf16Sink : nullptr,
                                       error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::LearnStatus,
                                                              payload, &status, &response, error)) {
    if (fatalBackendError) *fatalBackendError = true;
    return false;
  }
  if (status == kRustLearnPendingRc) {
    if (pending) *pending = true;
    return true;
  }
  if (status != 0) {
    if (fatalBackendError) *fatalBackendError = IsFatalRemoteLearnStatus(status);
    if (error) *error = RemoteStatusError(EnginePipeCommand::LearnStatus, status, &response);
    return false;
  }
  if (!response.empty()) {
    if (error) *error = L"shared engine learn status response was unexpected";
    return false;
  }
  return true;
}

bool WaitForRemoteLearnCompletionLocked(uint64_t completionId, std::wstring* error,
                                        bool* fatalBackendError = nullptr) {
  if (fatalBackendError) *fatalBackendError = false;
  const ULONGLONG deadline = GetTickCount64() + kLearnCompletionWaitMs;
  for (;;) {
    bool pending = false;
    if (!RemoteLearnStatusLocked(completionId, &pending, error, fatalBackendError)) return false;
    if (!pending) return true;
    if (GetTickCount64() >= deadline) {
      if (error) {
        *error = L"shared engine learn completion timed out after ";
        *error += std::to_wstring(kLearnCompletionWaitMs);
        *error += L" ms";
      }
      return false;
    }
    Sleep(kLearnCompletionPollIntervalMs);
  }
}

bool WaitForAcceptedLearnLocked(const std::vector<BYTE>& response, std::wstring* error,
                                bool* fatalBackendError = nullptr) {
  if (fatalBackendError) *fatalBackendError = false;
  // An empty response is the synchronous-success format used by older V5
  // helpers.  New helpers return an operation id and require confirmation.
  if (response.empty()) return true;
  uint64_t completionId = 0;
  if (!kx_tip_wire_decode_u64(response.data(), response.size(), &completionId) ||
      completionId == 0) {
    if (error) *error = L"shared engine learn response contained an invalid completion id";
    return false;
  }
  return WaitForRemoteLearnCompletionLocked(completionId, error, fatalBackendError);
}

bool RemoteLearnLocked(const std::wstring& reading, const std::wstring& committedText,
                       unsigned long flags, std::wstring* error,
                       bool* fatalBackendError = nullptr) {
  if (fatalBackendError) *fatalBackendError = false;
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_learn(IsCurrentProcessAppContainer(), AsUtf16Ptr(reading.data()),
                                reading.size(), AsUtf16Ptr(committedText.data()),
                                committedText.size(), static_cast<uint32_t>(flags), AssignBytesSink,
                                &payload, error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::Learn, payload,
                                                              &status, &response, error)) {
    if (fatalBackendError) *fatalBackendError = true;
    return false;
  }
  if (status != 0) {
    if (fatalBackendError) *fatalBackendError = IsFatalRemoteLearnStatus(status);
    if (error) *error = RemoteStatusError(EnginePipeCommand::Learn, status, &response);
    return false;
  }
  return WaitForAcceptedLearnLocked(response, error, fatalBackendError);
}

bool RemoteLearnCorrectionLocked(const std::wstring& rawReading,
                                 const std::wstring& correctedReading,
                                 const std::wstring& committedText, std::wstring* error,
                                 bool* fatalBackendError = nullptr) {
  if (fatalBackendError) *fatalBackendError = false;
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_learn_correction(
          IsCurrentProcessAppContainer(), AsUtf16Ptr(rawReading.data()), rawReading.size(),
          AsUtf16Ptr(correctedReading.data()), correctedReading.size(),
          AsUtf16Ptr(committedText.data()), committedText.size(), AssignBytesSink, &payload,
          error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::LearnCorrection,
                                                              payload, &status, &response, error)) {
    if (fatalBackendError) *fatalBackendError = true;
    return false;
  }
  if (status != 0) {
    if (fatalBackendError) *fatalBackendError = IsFatalRemoteLearnStatus(status);
    if (error) {
      *error = RemoteStatusError(EnginePipeCommand::LearnCorrection, status, &response);
    }
    return false;
  }
  return WaitForAcceptedLearnLocked(response, error, fatalBackendError);
}

bool RemoteLearnSelectionFeedbackLocked(const std::wstring& reading,
                                        const std::wstring& committedText,
                                        unsigned long selectedIndex, unsigned long page,
                                        const std::vector<std::wstring>& skippedCandidates,
                                        std::wstring* error, bool* fatalBackendError = nullptr) {
  if (fatalBackendError) *fatalBackendError = false;
  std::vector<KxUtf16Slice> skipped;
  skipped.reserve(skippedCandidates.size() < kMaxSelectionFeedbackSkipped
                      ? skippedCandidates.size()
                      : kMaxSelectionFeedbackSkipped);
  for (const auto& candidate : skippedCandidates) {
    if (candidate.empty() || candidate == committedText ||
        candidate.size() > kMaxLearnPhraseUnits) {
      continue;
    }
    skipped.push_back(KxUtf16Slice{AsUtf16Ptr(candidate.data()), candidate.size()});
    if (skipped.size() >= kMaxSelectionFeedbackSkipped) break;
  }

  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_learn_selection_feedback(
          IsCurrentProcessAppContainer(), AsUtf16Ptr(reading.data()), reading.size(),
          AsUtf16Ptr(committedText.data()), committedText.size(),
          static_cast<uint32_t>(selectedIndex), static_cast<uint32_t>(page),
          skipped.empty() ? nullptr : skipped.data(), skipped.size(), AssignBytesSink, &payload,
          error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(
          EnginePipeCommand::LearnSelectionFeedback, payload, &status, &response, error)) {
    if (fatalBackendError) *fatalBackendError = true;
    return false;
  }
  if (status != 0) {
    if (fatalBackendError) *fatalBackendError = IsFatalRemoteLearnStatus(status);
    if (error) {
      *error = RemoteStatusError(EnginePipeCommand::LearnSelectionFeedback, status, &response);
    }
    return false;
  }
  return WaitForAcceptedLearnLocked(response, error, fatalBackendError);
}

bool RemoteSetCandidatePinLocked(const std::wstring& reading, const std::wstring& committedText,
                                 bool pinned, std::wstring* error) {
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_set_pin(
          IsCurrentProcessAppContainer(), pinned, AsUtf16Ptr(reading.data()), reading.size(),
          AsUtf16Ptr(committedText.data()), committedText.size(), AssignBytesSink, &payload,
          error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::SetCandidatePin,
                                                              payload, &status, nullptr, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::SetCandidatePin, status);
    return false;
  }
  return true;
}

bool RemoteCandidateActionLocked(const std::wstring& reading, const std::wstring& committedText,
                                 SrfCandidateAction action, std::wstring* error) {
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_candidate_action(
          IsCurrentProcessAppContainer(), static_cast<uint32_t>(action), AsUtf16Ptr(reading.data()),
          reading.size(), AsUtf16Ptr(committedText.data()), committedText.size(), AssignBytesSink,
          &payload, error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::CandidateAction,
                                                              payload, &status, nullptr, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::CandidateAction, status);
    return false;
  }
  return true;
}

bool RemoteResetLearningContextLocked(bool deletion, std::wstring* error) {
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_cap_only(IsCurrentProcessAppContainer(), AssignBytesSink, &payload,
                                   error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  if (deletion) payload.insert(payload.end(), {1, 0, 0, 0});
  int status = -1;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(
          EnginePipeCommand::ResetLearningContext, payload, &status, nullptr, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::ResetLearningContext, status);
    return false;
  }
  return true;
}

bool RemoteRecordClipboardLocked(const std::wstring& text, std::wstring* error) {
  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_record_clipboard(IsCurrentProcessAppContainer(), AsUtf16Ptr(text.data()),
                                           text.size(), AssignBytesSink, &payload,
                                           error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::RecordClipboard,
                                                              payload, &status, nullptr, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::RecordClipboard, status);
    return false;
  }
  return true;
}

bool RemoteResolveClipboardLocked(const std::wstring& id, std::wstring* text, std::wstring* error) {
  if (text) text->clear();

  std::vector<BYTE> payload;
  ScopedSecureZero zeroPayload{payload};
  if (!kx_tip_wire_encode_resolve_clipboard(IsCurrentProcessAppContainer(), AsUtf16Ptr(id.data()),
                                            id.size(), AssignBytesSink, &payload,
                                            error ? AssignUtf16Sink : nullptr, error)) {
    if (error && error->empty()) *error = L"engine capability token unavailable";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::ResolveClipboard,
                                                              payload, &status, &response, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::ResolveClipboard, status, &response);
    return false;
  }

  std::wstring resolved;
  if (!kx_tip_wire_decode_string(SafeBytesPtr(response), response.size(), AssignUtf16Sink,
                                 &resolved) ||
      resolved.empty()) {
    if (error) *error = L"shared engine clipboard resolve returned empty text";
    return false;
  }
  if (text) *text = std::move(resolved);
  return true;
}

bool RemoteSyllableBoundsLocked(const wchar_t* text, size_t unitCount, uint32_t* out, size_t cap,
                                size_t* written, std::wstring* error) {
  if (written) *written = 0;
  if (!text || !out || cap == 0) return false;

  std::vector<BYTE> payload;
  if (!kx_tip_wire_encode_syllable_bounds(AsUtf16Ptr(text), unitCount, AssignBytesSink, &payload)) {
    if (error) *error = L"failed to encode syllable bounds request";
    return false;
  }

  int status = -1;
  std::vector<BYTE> response;
  if (!EngineBridgeClient::Instance().SendRemoteRequestLocked(EnginePipeCommand::SyllableBounds,
                                                              payload, &status, &response, error)) {
    return false;
  }
  if (status != 0) {
    if (error) *error = RemoteStatusError(EnginePipeCommand::SyllableBounds, status);
    return false;
  }

  SyllableCopyContext copyCtx{out, cap, 0};
  if (!kx_tip_wire_decode_syllable_bounds(SafeBytesPtr(response), response.size(),
                                          CopySyllableBoundsSink, &copyCtx)) {
    if (error) *error = L"shared engine syllable response payload was truncated";
    return false;
  }
  if (written) *written = copyCtx.written;
  return true;
}

void EngineBridgeClient::ResetBridgeLocked() {
  const uint32_t pendingModeFlags = connection.pendingModeFlags;
  ClearLocalLookupCache();
  SetLocalLookupCacheSignature(std::wstring());
  ClosePipeLocked();
  connection = {};
  connection.pendingModeFlags = pendingModeFlags;
  pendingModeFlagsMirror.store(pendingModeFlags, std::memory_order_release);
}

void EnsureEngineWatchdogStarted(const std::filesystem::path& moduleDir);
void EnsureRetryLoopScheduled();
bool ShouldStartUserTriggeredWarmup();
bool StartWarmupWorkerAsync();

bool EngineBridgeClient::EnsureLoadedLocked() {
  if (connection.initialized) {
    if (connection.backend == EngineBackend::Remote) return true;
  }

  engineHealthErrorCode.store(ERROR_SUCCESS, std::memory_order_release);
  const auto moduleDir = ModuleDir();
  if (moduleDir.empty()) {
    RememberEngineFailure(kEngineHealthStartupFailed);
    SetFailureDetailLocked(L"engine init: ModuleDir() returned empty path");
    return false;
  }
  AppendEngineStateLogDeduped(L"engine init: moduleDir=" + moduleDir.wstring());

  const bool helperStarted = EnsureEngineHelperRunning(moduleDir);
  EnsureEngineWatchdogStarted(moduleDir);
  const bool appContainer = IsCurrentProcessAppContainer();
  std::wstring lexiconError;
  const auto lexiconDir = ResolveTrustedLexiconDir(moduleDir, &lexiconError);
  if (lexiconDir.empty() && !appContainer) {
    RememberEngineFailure(ERROR_PATH_NOT_FOUND);
    ResetBridgeLocked();
    const std::wstring detail =
        lexiconError.empty() ? L"trusted lexicon directory not found" : lexiconError;
    SetFailureDetailLocked(detail);
    AppendEngineFailureLogDeduped(L"engine init: lexicon resolution failed: " + detail +
                                  L" (moduleDir=" + moduleDir.wstring() + L")");
    return false;
  }
  AppendEngineStateLogDeduped(
      L"engine init: lexiconDir=" +
      (lexiconDir.empty() ? std::wstring(L"(sandbox-default)") : lexiconDir.wstring()));

  // The helper claims its single-instance mutex before its listener thread has
  // created the first named-pipe instance. Warmup runs off the keystroke path,
  // so absorb that short launch race here instead of failing a 500 ms health
  // handshake and making the first composition wait for the retry loop.
  if (!WaitForEnginePipeReady(moduleDir, helperStarted ? kEnginePipeStartupReadyTimeoutMs
                                                       : kEnginePipeHealthTimeoutMs)) {
    AppendEngineStateLogDeduped(L"engine prestart: pipe not ready before health handshake");
  }

  std::wstring remoteError;
  bool remoteVerified = false;
  for (int attempt = 0; attempt < 3 && !remoteVerified; ++attempt) {
    if (attempt > 0) {
      Sleep(static_cast<DWORD>(80 * attempt));
      EnsureEngineHelperRunning(moduleDir);
      (void)WaitForEnginePipeReady(moduleDir, kEnginePipeHealthTimeoutMs);
    }
    remoteError.clear();
    remoteVerified = VerifyRemoteInstanceLocked(moduleDir, &remoteError);
  }
  if (!remoteVerified) {
    ResetBridgeLocked();
    SetFailureDetailLocked(remoteError.empty() ? L"shared engine helper health check failed"
                                               : L"shared helper: " + remoteError);
    return false;
  }

  if (EnsureRemoteLoadedLocked(lexiconDir, &remoteError)) {
    ClearFailureDetailLocked();
    return true;
  }

  ResetBridgeLocked();
  SetFailureDetailLocked(remoteError.empty() ? L"shared engine helper unavailable"
                                             : L"shared helper: " + remoteError);
  return false;
}

// A dormant pipe can be closed by the service even though the engine remains
// healthy. Re-establish its identity and initialization, then repeat only the
// read-only lookup. Other commands may have side effects and must not be replayed.
bool RemoteLookupWithReconnectLocked(const std::wstring& reading, unsigned long long requestId,
                                     std::vector<std::wstring>* candidates,
                                     std::vector<CandidateMetaParts>* metaScores, int* count,
                                     std::wstring* error, bool fullResult, bool* hasMore) {
  struct LookupFlight {
    explicit LookupFlight(unsigned long long id) {
      EngineBridgeClient::Instance().remoteLookupInFlight.store(id, std::memory_order_release);
    }
    ~LookupFlight() {
      EngineBridgeClient::Instance().remoteLookupInFlight.store(0, std::memory_order_release);
    }
  } flight(requestId);
  if (IsLookupRequestSuperseded(requestId)) {
    if (error) *error = L"lookup superseded before sending";
    return false;
  }
  const auto lexiconDir = EngineBridgeClient::Instance().connection.loadedLexiconDir;
  if (RemoteLookupLocked(reading, requestId, candidates, metaScores, count, error, fullResult,
                         hasMore)) {
    return true;
  }
  if (!error || !IsPipeDisconnectError(*error) ||
      (!IsCurrentProcessAppContainer() && lexiconDir.empty()))
    return false;
  if (IsLookupRequestSuperseded(requestId)) {
    *error = L"lookup superseded during pipe reconnect";
    return false;
  }

  std::wstring retryError;
  if (!VerifyRemoteInstanceLocked(ModuleDir(), &retryError) ||
      !EnsureRemoteLoadedLocked(lexiconDir, &retryError)) {
    if (!retryError.empty()) *error = retryError;
    return false;
  }
  if (IsLookupRequestSuperseded(requestId)) {
    *error = L"lookup superseded during pipe reconnect";
    return false;
  }
  error->clear();
  return RemoteLookupLocked(reading, requestId, candidates, metaScores, count, error, fullResult,
                            hasMore);
}

void EngineWatchdogWorker(std::filesystem::path moduleDir) {
  const bool appContainer = IsCurrentProcessAppContainer();
  while (EngineBridgeClient::Instance().trayWatchdogRunning.load(std::memory_order_acquire)) {
    Sleep(kEngineWatchdogIntervalMs);
    if (!EngineBridgeClient::Instance().trayWatchdogRunning.load(std::memory_order_acquire)) break;
    if (appContainer) {
      // AppContainer isolates Local\ kernel mutex namespaces, so probe the
      // global read-only sandbox pipe instead of OpenMutexW.
      const std::wstring pipeName = EnginePipeNameForModuleDir(moduleDir);
      const BOOL pipeReady = WaitNamedPipeW(pipeName.c_str(), 1);
      const DWORD error = pipeReady ? ERROR_SUCCESS : GetLastError();
      if (pipeReady || error == ERROR_PIPE_BUSY || error == ERROR_SEM_TIMEOUT) {
        const SrfEngineState currentState =
            EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
        if (currentState == SrfEngineState::Failed && ShouldStartUserTriggeredWarmup()) {
          (void)StartWarmupWorkerAsync();
          continue;
        }
        continue;
      }
      if (error == ERROR_FILE_NOT_FOUND || error == ERROR_INVALID_NAME) {
        PublishEngineState(SrfEngineState::Failed, error, L"watchdog_sandbox_pipe_missing");
        EnsureRetryLoopScheduled();
      }
      continue;
    }
    const std::wstring mutexName = EngineMutexNameForModuleDir(moduleDir);
    HANDLE mutex = OpenMutexW(SYNCHRONIZE, FALSE, mutexName.c_str());
    if (mutex) {
      CloseHandle(mutex);
      const SrfEngineState currentState =
          EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
      if (currentState == SrfEngineState::Failed && ShouldStartUserTriggeredWarmup()) {
        // The helper process is alive again (e.g. restarted by tray or another
        // host). Wake this host out of a Failed/cooldown state immediately.
        (void)StartWarmupWorkerAsync();
        continue;
      }
      // The tray treats old health records as unknown. Keep this host's
      // liveness record fresh even when the engine state itself is unchanged.
      PublishEngineState(currentState);
      continue;
    }
    const DWORD error = GetLastError();
    if (error == ERROR_FILE_NOT_FOUND || error == ERROR_INVALID_NAME) {
      AppendEngineStateLogDeduped(L"reason=watchdog_mutex_missing status=failed pid=" +
                                  std::to_wstring(GetCurrentProcessId()) + L" error=" +
                                  std::to_wstring(error));
      // All restart attempts go through the bounded recovery scheduler.
      PublishEngineState(SrfEngineState::Failed, error, L"watchdog_mutex_missing");
      EnsureRetryLoopScheduled();
      continue;
    }

    // Access denied and unexpected API failures do not prove the helper is
    // dead. Let the current record age out to Unknown and retain the error
    // code for diagnosis instead of triggering a potentially harmful restart.
    AppendEngineStateLogDeduped(L"reason=watchdog_probe_unconfirmed status=unknown pid=" +
                                std::to_wstring(GetCurrentProcessId()) + L" error=" +
                                std::to_wstring(error));
  }
}

void EnsureEngineWatchdogStarted(const std::filesystem::path& moduleDir) {
  bool expected = false;
  if (EngineBridgeClient::Instance().trayWatchdogRunning.compare_exchange_strong(
          expected, true, std::memory_order_acq_rel)) {
    if (!StartDetachedBackgroundWorker([moduleDir] { EngineWatchdogWorker(moduleDir); })) {
      EngineBridgeClient::Instance().trayWatchdogRunning.store(false, std::memory_order_release);
    }
  }
}

void ResetRetryLoopState() {
  EngineBridgeClient::Instance().recoveryBudget.Reset();
  EngineBridgeClient::Instance().recoveryTriggerRequestId.store(0, std::memory_order_release);
  EngineBridgeClient::Instance().retryLoopGeneration.fetch_add(1, std::memory_order_acq_rel);
  EngineBridgeClient::Instance().retryLoopInFlight.store(false, std::memory_order_release);
}

DWORD RetryBackoffMsForAttempt(size_t attempt) {
  const size_t maxIndex = kRetryBackoffMs.size() - 1;
  const size_t index = attempt < maxIndex ? attempt : maxIndex;
  return kRetryBackoffMs[index];
}

void WarmupEngineWorker();

void RetryLoopWorker(unsigned long long generation, unsigned long long triggerRequestId) {
  size_t attempt = 0;
  const ULONGLONG startedTick = GetTickCount64();
  while (attempt < kRetryBackoffMs.size()) {
    if (generation !=
        EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire))
      break;
    if (!EngineBridgeClient::Instance().retryOnFailureEnabled.load(std::memory_order_acquire))
      break;
    if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
        SrfEngineState::Ready)
      break;

    const DWORD delayMs = RetryBackoffMsForAttempt(attempt);
    AppendEngineLogDeduped(L"basic", L"tsf_bridge_recovery",
                           L"generation=" + std::to_wstring(generation) + L" trigger_request_id=" +
                               std::to_wstring(triggerRequestId) + L" attempt=" +
                               std::to_wstring(attempt + 1) + L" phase=wait delay_ms=" +
                               std::to_wstring(delayMs));
    Sleep(delayMs);

    if (generation !=
        EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire))
      break;
    if (!EngineBridgeClient::Instance().retryOnFailureEnabled.load(std::memory_order_acquire))
      break;
    if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
        SrfEngineState::Ready)
      break;

    if (EngineBridgeClient::Instance().warmupInFlight.exchange(true, std::memory_order_acq_rel))
      continue;
    if (!EngineBridgeClient::Instance().recoveryBudget.TryAcquire()) {
      AppendEngineLogDeduped(L"error", L"tsf_bridge_recovery",
                             L"generation=" + std::to_wstring(generation) +
                                 L" trigger_request_id=" + std::to_wstring(triggerRequestId) +
                                 L" phase=budget_exhausted attempts=" + std::to_wstring(attempt));
      EngineBridgeClient::Instance().warmupInFlight.store(false, std::memory_order_release);
      break;
    }
    PublishEngineState(SrfEngineState::Loading, ERROR_SUCCESS, L"recovery_attempt");
    WarmupEngineWorker();
    AppendEngineLogDeduped(
        EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
                SrfEngineState::Ready
            ? L"basic"
            : L"error",
        L"tsf_bridge_recovery",
        L"generation=" + std::to_wstring(generation) + L" trigger_request_id=" +
            std::to_wstring(triggerRequestId) + L" attempt=" + std::to_wstring(attempt + 1) +
            L" phase=result status=" +
            (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
                     SrfEngineState::Ready
                 ? L"ready"
                 : L"failed") +
            L" elapsed_ms=" + std::to_wstring(GetTickCount64() - startedTick));
    if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
        SrfEngineState::Ready)
      break;
    ++attempt;
  }

  if (generation ==
          EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire) &&
      EngineBridgeClient::Instance().retryOnFailureEnabled.load(std::memory_order_acquire) &&
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
          SrfEngineState::Ready &&
      EngineBridgeClient::Instance().recoveryBudget.Exhausted()) {
    AppendEngineLogDeduped(L"error", L"tsf_bridge_recovery",
                           L"generation=" + std::to_wstring(generation) + L" trigger_request_id=" +
                               std::to_wstring(triggerRequestId) + L" phase=cooldown delay_ms=" +
                               std::to_wstring(kEngineRecoveryCooldownMs));
    // Keep a slow health probe after the short recovery budget is consumed.
    // A transient outage can then recover without an infinite rapid restart
    // loop or requiring the user to restart Windows.
    if (StartDetachedBackgroundWorker([generation] {
          Sleep(kEngineRecoveryCooldownMs);
          if (generation !=
              EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire))
            return;
          if (!EngineBridgeClient::Instance().retryOnFailureEnabled.load(
                  std::memory_order_acquire) ||
              EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
                  SrfEngineState::Ready) {
            EngineBridgeClient::Instance().retryLoopInFlight.store(false,
                                                                   std::memory_order_release);
            return;
          }
          EngineBridgeClient::Instance().recoveryBudget.Reset();
          EngineBridgeClient::Instance().retryLoopInFlight.store(false, std::memory_order_release);
          EnsureRetryLoopScheduled();
        })) {
      return;
    }
  }

  if (generation ==
      EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire)) {
    EngineBridgeClient::Instance().retryLoopInFlight.store(false, std::memory_order_release);
  }
}

void EnsureRetryLoopScheduled() {
  if (!EngineBridgeClient::Instance().retryOnFailureEnabled.load(std::memory_order_acquire)) return;
  if (EngineBridgeClient::Instance().recoveryBudget.Exhausted()) return;
  if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
      SrfEngineState::Ready)
    return;

  bool expected = false;
  if (!EngineBridgeClient::Instance().retryLoopInFlight.compare_exchange_strong(
          expected, true, std::memory_order_acq_rel)) {
    return;
  }

  const unsigned long long generation =
      EngineBridgeClient::Instance().retryLoopGeneration.load(std::memory_order_acquire);
  const unsigned long long triggerRequestId =
      EngineBridgeClient::Instance().recoveryTriggerRequestId.load(std::memory_order_acquire);
  AppendEngineLogDeduped(L"basic", L"tsf_bridge_recovery",
                         L"generation=" + std::to_wstring(generation) + L" trigger_request_id=" +
                             std::to_wstring(triggerRequestId) + L" phase=scheduled");
  if (!StartDetachedBackgroundWorker(
          [generation, triggerRequestId] { RetryLoopWorker(generation, triggerRequestId); })) {
    AppendEngineLogDeduped(
        L"error", L"tsf_bridge_recovery",
        L"generation=" + std::to_wstring(generation) + L" phase=worker_start_failed");
    EngineBridgeClient::Instance().retryLoopInFlight.store(false, std::memory_order_release);
  }
}

bool ShouldStartUserTriggeredWarmup() {
  const ULONGLONG now = GetTickCount64();
  ULONGLONG last =
      EngineBridgeClient::Instance().lastUserTriggeredWarmupTick.load(std::memory_order_acquire);
  while (last == 0 || now < last || now - last >= kFailedStateWarmupCooldownMs) {
    if (EngineBridgeClient::Instance().lastUserTriggeredWarmupTick.compare_exchange_weak(
            last, now, std::memory_order_acq_rel, std::memory_order_acquire)) {
      return true;
    }
  }
  return false;
}

bool StartWarmupWorkerAsync() {
  if (EngineBridgeClient::Instance().warmupInFlight.exchange(true, std::memory_order_acq_rel))
    return false;

  PublishEngineState(SrfEngineState::Loading, ERROR_SUCCESS, L"warmup_started");
  if (StartDetachedBackgroundWorker([] { WarmupEngineWorker(); })) return true;

  EngineBridgeClient::Instance().warmupInFlight.store(false, std::memory_order_release);
  PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"warmup_worker_start_failed");
  EnsureRetryLoopScheduled();
  return false;
}

void WarmupEngineWorker() {
  std::wstring failureSnap;
  const bool initialized = [&] {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
    const bool ok = EngineBridgeClient::Instance().EnsureLoadedLocked();
    if (!ok) failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    return ok;
  }();

  PublishEngineState(initialized ? SrfEngineState::Ready : SrfEngineState::Failed, ERROR_SUCCESS,
                     initialized ? L"warmup_succeeded" : L"warmup_failed");
  EngineBridgeClient::Instance().warmupInFlight.store(false, std::memory_order_release);
  if (initialized) {
    EngineBridgeClient::Instance().lastUserTriggeredWarmupTick.store(0, std::memory_order_release);
    ResetRetryLoopState();
    SrfTip_PrewarmSingleLetterLookupCacheAsync();
  } else {
    EnsureRetryLoopScheduled();
  }
  if (!initialized) AppendEngineFailureLogDeduped(failureSnap);
}

bool EnsureReadyNow() {
  std::wstring failureSnap;
  const bool initialized = [&] {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
    const bool ok = EngineBridgeClient::Instance().EnsureLoadedLocked();
    if (!ok) failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    return ok;
  }();

  PublishEngineState(initialized ? SrfEngineState::Ready : SrfEngineState::Failed, ERROR_SUCCESS,
                     initialized ? L"load_succeeded" : L"load_failed");
  EngineBridgeClient::Instance().warmupInFlight.store(false, std::memory_order_release);
  if (initialized) {
    ResetRetryLoopState();
  } else {
    EnsureRetryLoopScheduled();
  }
  if (!initialized) AppendEngineFailureLogDeduped(failureSnap);
  return initialized;
}

}  // namespace

extern "C" const char* __cdecl KxGetBuildInfo() {
  static const std::string info =
      std::string("{\"schema\":1,\"component\":\"tsf\",\"version\":\"") + SRF_APP_VERSION +
      "\",\"git\":\"" + SRF_GIT_COMMIT + "\",\"protocol\":" + std::to_string(kEnginePipeVersion) +
      ",\"bits\":" + std::to_string(sizeof(void*) * 8) + "}";
  return info.c_str();
}

// Exercise the production handshake, capability token and first-batch decoder.
// The build owns the isolated helper; this probe never registers COM, launches
// a watchdog or publishes health into the user's TSF state.
extern "C" int __cdecl KxReleaseProbe(wchar_t* detail, unsigned capacity) {
  std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
  const auto moduleDir = ModuleDir();
  std::wstring error;
  std::vector<std::wstring> candidates;
  int count = 0;
  int result = 0;
  if (!WaitForEnginePipeReady(moduleDir, 10000)) {
    error = L"staged engine listener timed out";
    result = 10;
  } else if (!VerifyRemoteInstanceLocked(moduleDir, &error)) {
    result = 11;
  } else {
    const auto lexicon = ResolveTrustedLexiconDir(moduleDir, &error);
    if (lexicon.empty() || !EnsureRemoteLoadedLocked(lexicon, &error))
      result = 12;
    else if (!RemoteLookupLocked(L"nihao", 1, &candidates, nullptr, &count, &error))
      result = 13;
    else if (std::find(candidates.begin(), candidates.end(), L"你好") == candidates.end()) {
      error = L"nihao did not return 你好 in the first candidate batch";
      result = 14;
    }
  }
  EngineBridgeClient::Instance().ResetBridgeLocked();
  if (detail && capacity) wcsncpy_s(detail, capacity, error.c_str(), _TRUNCATE);
  return result;
}

#ifdef SRF_IDLE_RECOVERY_TEST
// Compiled only into the standalone test executable, never the TSF DLL.
int SrfTip_TestIdleRecovery(DWORD idleMs, std::wstring* detail) {
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
  const auto moduleDir = ModuleDir();
  std::wstring error;
  if (!WaitForEnginePipeReady(moduleDir, 10000) || !VerifyRemoteInstanceLocked(moduleDir, &error)) {
    if (detail) *detail = L"initial handshake: " + error;
    return 10;
  }
  const auto lexicon = ResolveTrustedLexiconDir(moduleDir, &error);
  if (lexicon.empty() || !EnsureRemoteLoadedLocked(lexicon, &error)) {
    if (detail) *detail = L"initialization: " + error;
    return 11;
  }
  std::vector<std::wstring> candidates;
  int count = 0;
  if (!RemoteLookupLocked(L"nihao", 0, &candidates, nullptr, &count, &error) ||
      std::find(candidates.begin(), candidates.end(), L"你好") == candidates.end()) {
    if (detail) *detail = L"initial lookup: " + error;
    return 12;
  }
  const DWORD originalPid =
      EngineBridgeClient::Instance().engineHelperPid.load(std::memory_order_acquire);
  Sleep(idleMs);
  if (PeekNamedPipe(EngineBridgeClient::Instance().connection.pipe, nullptr, 0, nullptr, nullptr,
                    nullptr) ||
      !IsPipeDisconnectSystemError(GetLastError())) {
    if (detail) *detail = L"server did not close the idle connection";
    return 13;
  }
  // Leave automatic retries disabled to prove a stale pipe is recovered by the
  // first lookup itself, without waiting for a background recovery cycle.
  EngineBridgeClient::Instance().engineState.store(SrfEngineState::Ready,
                                                   std::memory_order_release);
  guard.unlock();
  candidates.clear();
  const auto status = SrfTip_LookupCandidates(L"nihao", candidates);
  if (status != SrfLookupCandidatesStatus::Ok ||
      std::find(candidates.begin(), candidates.end(), L"你好") == candidates.end() ||
      SrfTip_GetEngineState() != SrfEngineState::Ready ||
      EngineBridgeClient::Instance().engineHelperPid.load(std::memory_order_acquire) !=
          originalPid) {
    if (detail) {
      *detail = L"lookup after idle failed: status=" + std::to_wstring(static_cast<int>(status));
    }
    return 14;
  }
  return 0;
}
#endif

unsigned long long SrfTip_NextLookupRequestId() {
  LARGE_INTEGER counter = {};
  unsigned long long candidate = 0;
  if (QueryPerformanceCounter(&counter) && counter.QuadPart > 0) {
    candidate = static_cast<unsigned long long>(counter.QuadPart);
  } else {
    candidate = static_cast<unsigned long long>(GetTickCount64());
  }

  unsigned long long current =
      EngineBridgeClient::Instance().latestLookupRequestId.load(std::memory_order_acquire);
  for (;;) {
    const unsigned long long next = (std::max)(candidate, current + 1);
    if (EngineBridgeClient::Instance().latestLookupRequestId.compare_exchange_weak(
            current, next, std::memory_order_acq_rel, std::memory_order_acquire)) {
      return next;
    }
  }
}

void SrfTip_CancelPendingLookupBefore(unsigned long long requestId) {
  if (requestId == 0) return;
  const auto inFlight =
      EngineBridgeClient::Instance().remoteLookupInFlight.load(std::memory_order_acquire);
  if (inFlight == 0 || inFlight >= requestId) return;
  unsigned long long current =
      EngineBridgeClient::Instance().latestLookupCancelRequestId.load(std::memory_order_acquire);
  while (requestId > current &&
         !EngineBridgeClient::Instance().latestLookupCancelRequestId.compare_exchange_weak(
             current, requestId, std::memory_order_acq_rel, std::memory_order_acquire)) {
  }
  if (requestId < current) return;
  if (EngineBridgeClient::Instance().lookupCancelWorkerRunning.exchange(true,
                                                                        std::memory_order_acq_rel))
    return;
  if (!StartDetachedBackgroundWorker([] { LookupCancelWorkerMain(); })) {
    EngineBridgeClient::Instance().lookupCancelWorkerRunning.store(false,
                                                                   std::memory_order_release);
  }
}

void SrfTip_ClearLookupCache() {
  ClearLocalLookupCache();
}

bool SrfTip_InitializeEngine() {
  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state == SrfEngineState::Ready) return true;
  SrfTip_WarmupEngineAsync();
  return false;
}

void SrfTip_SetRetryOnFailureEnabled(bool enabled) {
  const bool previous = EngineBridgeClient::Instance().retryOnFailureEnabled.exchange(
      enabled, std::memory_order_acq_rel);
  if (previous != enabled) {
    ResetRetryLoopState();
  }
  if (enabled && EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
                     SrfEngineState::Failed) {
    EnsureRetryLoopScheduled();
  }
}

void SrfTip_WarmupEngineAsync() {
  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state == SrfEngineState::Ready) return;
  if (state == SrfEngineState::Failed) {
    if (ShouldStartUserTriggeredWarmup()) {
      (void)StartWarmupWorkerAsync();
      return;
    }
    EnsureRetryLoopScheduled();
    return;
  }
  (void)StartWarmupWorkerAsync();
}

SrfEngineState SrfTip_GetEngineState() {
  return EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
}

std::wstring SrfTip_GetEngineFailureDetail() {
  std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
  return EngineBridgeClient::Instance().lastEngineFailure;
}

size_t SrfTip_SyllableBoundaryOffsetsUtf16(const wchar_t* text, size_t unitCount, uint32_t* out,
                                           size_t cap) {
  if (!text || !out || cap == 0 || unitCount > kMaxBridgeInputUnits) return 0;
  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state != SrfEngineState::Ready) {
    SrfTip_WarmupEngineAsync();
    return 0;
  }
  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::try_to_lock);
  if (!guard.owns_lock()) return 0;
  if (!EngineBridgeClient::Instance().EnsureLoadedLocked()) return 0;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    size_t written = 0;
    std::wstring error;
    if (RemoteSyllableBoundsLocked(text, unitCount, out, cap, &written, &error)) return written;
    SetFailureDetailLocked(error.empty() ? L"shared engine syllable bounds failed" : error);
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"syllable_bounds_failed");
    EnsureRetryLoopScheduled();
  }
  if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
  return 0;
}

bool SrfTip_TryGetCachedLookupCandidates(const std::wstring& reading,
                                         std::vector<std::wstring>& candidates,
                                         std::vector<CandidateMetaParts>* metaScores,
                                         bool* hasMore) {
  candidates.clear();
  if (metaScores) metaScores->clear();
  if (hasMore) *hasMore = false;
  if (reading.empty() || reading.size() > kMaxBridgeInputUnits) return false;
  const uint32_t modeFlags =
      EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire);
  return TryGetLocalLookupCache(reading, modeFlags, candidates, metaScores, false, hasMore);
}

void SrfTip_SetEngineModeFlags(unsigned long flags) {
  EngineBridgeClient::Instance().pendingModeFlagsMirror.store(static_cast<uint32_t>(flags),
                                                              std::memory_order_release);
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::try_to_lock);
  if (guard.owns_lock()) {
    EngineBridgeClient::Instance().connection.pendingModeFlags = static_cast<uint32_t>(flags);
  }
  if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) ==
      SrfEngineState::Ready) {
    SrfTip_PrewarmSingleLetterLookupCacheAsync();
  }
}

bool ProcessQueuedLearnRequest(PendingLearnRequest request) {
  unsigned int busyAttempt = 0;
  for (;;) {
    const ULONGLONG deadline = GetTickCount64() + kAsyncLearnReadyWaitMs;
    SrfEngineState state =
        EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
    while (state != SrfEngineState::Ready && GetTickCount64() < deadline) {
      SrfTip_WarmupEngineAsync();
      Sleep(10);
      state = EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
    }
    if (state != SrfEngineState::Ready) {
      SrfTip_WarmupEngineAsync();
      return false;
    }

    std::wstring failureSnap;
    std::wstring error;
    bool completed = false;
    bool engineBusy = false;
    bool madeProgress = false;
    bool fatalBackendError = false;
    {
      std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex);
      if (!EngineBridgeClient::Instance().EnsureLoadedLocked()) return false;
      if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
        switch (request.kind) {
          case PendingLearnKind::Boundary:
            completed = RemoteResetLearningContextLocked(request.flags != 0, &error);
            if (completed) ClearLocalLookupCache();
            break;
          case PendingLearnKind::Commit:
            if (RemoteLearnLocked(request.reading, request.committedText, request.flags, &error,
                                  &fatalBackendError)) {
              // The lookup cache may have been filled again while the async
              // learn request was waiting in the queue.  Pruning only removes
              // non-hot entries, so explicitly invalidate this reading to
              // make the next lookup observe the updated user lexicon.
              InvalidateLocalLookupCacheReading(request.reading);
              if (request.repeatCount > 0) --request.repeatCount;
              completed = request.repeatCount == 0;
              madeProgress = true;
            }
            break;
          case PendingLearnKind::Correction:
            completed =
                RemoteLearnCorrectionLocked(request.reading, request.correctedReading,
                                            request.committedText, &error, &fatalBackendError);
            break;
          case PendingLearnKind::SelectionFeedback:
            completed = RemoteLearnSelectionFeedbackLocked(
                request.reading, request.committedText, request.selectedIndex, request.page,
                request.skippedCandidates, &error, &fatalBackendError);
            break;
        }

        if (!completed && !error.empty()) engineBusy = IsRemoteEngineBusyError(error);
        if (completed && request.kind != PendingLearnKind::Commit && request.kind != PendingLearnKind::Boundary) {
          // The Rust completion response now means the mutation actually
          // finished, rather than merely entering the helper queue.
          InvalidateLocalLookupCacheReading(request.reading);
        }
        if (!completed && !engineBusy) {
          failureSnap = error.empty() ? L"shared engine learning request failed" : error;
          // Never let a server-side learning/storage error tear down the live
          // lookup connection or suspend Chinese typing. Only invalidate and
          // fail the engine on actual transport/connection or auth/panic errors.
          if (fatalBackendError) {
            SetFailureDetailLocked(failureSnap);
            EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
            PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"learning_request_failed");
            EnsureRetryLoopScheduled();
          }
        }
      } else {
        failureSnap = L"shared engine backend is not connected";
        PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"learning_backend_disconnected");
        EnsureRetryLoopScheduled();
      }
    }

    if (completed) {
      PruneLocalLookupCachePreservingHot();
      return true;
    }
    if (madeProgress) {
      busyAttempt = 0;
      continue;
    }
    if (engineBusy) {
      ++busyAttempt;
      const DWORD backoffMs = (std::min)(10u + busyAttempt * 10u, 200u);
      Sleep(backoffMs);
      continue;
    }
    if (failureSnap.empty()) failureSnap = L"shared engine learning request failed";
    AppendEngineFailureLogDeduped(failureSnap);
    return false;
  }
}

void PostLearnCompletion(const PendingLearnRequest& request, bool succeeded) {
  if (!request.completionWindow || request.completionMessage == 0 || request.completionId == 0) {
    return;
  }
  (void)PostMessageW(request.completionWindow, request.completionMessage,
                     static_cast<WPARAM>(request.completionId), succeeded ? 1 : 0);
}

void LearnCommitWorkerMain() {
  for (;;) {
    PendingLearnRequest request;
    {
      std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().learnQueueMutex);
      if (EngineBridgeClient::Instance().learnQueue.empty()) {
        EngineBridgeClient::Instance().learnWorkerRunning.store(false, std::memory_order_release);
        return;
      }
      request = std::move(EngineBridgeClient::Instance().learnQueue.front());
      EngineBridgeClient::Instance().learnQueue.pop_front();
    }
    const bool completed = ProcessQueuedLearnRequest(request);
    PostLearnCompletion(request, completed);
  }
}

void EnsureLearnCommitWorkerRunning() {
  bool expected = false;
  if (!EngineBridgeClient::Instance().learnWorkerRunning.compare_exchange_strong(
          expected, true, std::memory_order_acq_rel)) {
    return;
  }
  if (!StartDetachedBackgroundWorker([] { LearnCommitWorkerMain(); })) {
    EngineBridgeClient::Instance().learnWorkerRunning.store(false, std::memory_order_release);
  }
}

int LearnRequestPriority(const PendingLearnRequest& request) {
  if (request.kind == PendingLearnKind::Boundary) return 4;
  if (request.kind == PendingLearnKind::Correction) return 3;
  if (request.kind == PendingLearnKind::SelectionFeedback) return 1;
  if ((request.flags & kSrfLearnCommitComposedPhrase) != 0) return 2;
  if ((request.flags & kSrfLearnCommitWeak) != 0) return 0;
  return 1;
}

void DropLowestPriorityLearnRequestLocked() {
  if (EngineBridgeClient::Instance().learnQueue.empty()) return;
  auto dropIt = EngineBridgeClient::Instance().learnQueue.begin();
  int dropPriority = LearnRequestPriority(*dropIt);
  for (auto it = std::next(EngineBridgeClient::Instance().learnQueue.begin());
       it != EngineBridgeClient::Instance().learnQueue.end(); ++it) {
    const int priority = LearnRequestPriority(*it);
    if (priority < dropPriority) {
      dropPriority = priority;
      dropIt = it;
      if (dropPriority == 0) break;
    }
  }
  PostLearnCompletion(*dropIt, false);
  EngineBridgeClient::Instance().learnQueue.erase(dropIt);
}

unsigned long long QueueLearnCommitAsync(const std::wstring& reading,
                                         const std::wstring& committedText, unsigned long flags,
                                         HWND completionWindow = nullptr,
                                         UINT completionMessage = 0) {
  const unsigned long long completionId =
      completionWindow && completionMessage != 0
          ? EngineBridgeClient::Instance().nextLearnCompletionId.fetch_add(
                1, std::memory_order_relaxed)
          : 0;
  {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().learnQueueMutex);
    // Coalesce adjacent repetitions only. Moving a commit across another
    // word or a context boundary would manufacture a false phrase.
    auto& queue = EngineBridgeClient::Instance().learnQueue;
    if (completionId == 0 && !queue.empty() && queue.back().completionId == 0 &&
        queue.back().kind == PendingLearnKind::Commit && queue.back().flags == flags &&
        queue.back().reading == reading && queue.back().committedText == committedText) {
      auto& count = queue.back().repeatCount;
      count = (std::min)(count + 1, kLearnQueueMaxRepeatCount);
    } else {
      while (EngineBridgeClient::Instance().learnQueue.size() >= kLearnQueueCapacity) {
        DropLowestPriorityLearnRequestLocked();
      }
      PendingLearnRequest request;
      request.kind = PendingLearnKind::Commit;
      request.reading = reading;
      request.committedText = committedText;
      request.flags = flags;
      request.repeatCount = 1;
      request.completionWindow = completionWindow;
      request.completionMessage = completionMessage;
      request.completionId = completionId;
      EngineBridgeClient::Instance().learnQueue.push_back(std::move(request));
    }
  }
  EnsureLearnCommitWorkerRunning();
  return completionId;
}

void QueueLearnCorrectionAsync(const std::wstring& rawReading, const std::wstring& correctedReading,
                               const std::wstring& committedText) {
  {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().learnQueueMutex);
    while (EngineBridgeClient::Instance().learnQueue.size() >= kLearnQueueCapacity) {
      DropLowestPriorityLearnRequestLocked();
    }
    PendingLearnRequest request;
    request.kind = PendingLearnKind::Correction;
    request.reading = rawReading;
    request.correctedReading = correctedReading;
    request.committedText = committedText;
    EngineBridgeClient::Instance().learnQueue.push_back(std::move(request));
  }
  EnsureLearnCommitWorkerRunning();
}

void QueueLearnSelectionFeedbackAsync(const std::wstring& reading,
                                      const std::wstring& committedText,
                                      unsigned long selectedIndex, unsigned long page,
                                      std::vector<std::wstring> skippedCandidates) {
  {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().learnQueueMutex);
    while (EngineBridgeClient::Instance().learnQueue.size() >= kLearnQueueCapacity) {
      DropLowestPriorityLearnRequestLocked();
    }
    PendingLearnRequest request;
    request.kind = PendingLearnKind::SelectionFeedback;
    request.reading = reading;
    request.committedText = committedText;
    request.selectedIndex = selectedIndex;
    request.page = page;
    request.skippedCandidates = std::move(skippedCandidates);
    EngineBridgeClient::Instance().learnQueue.push_back(std::move(request));
  }
  EnsureLearnCommitWorkerRunning();
}

void SrfTip_LearnCommit(const std::wstring& reading, const std::wstring& committedText) {
  SrfTip_LearnCommitEx(reading, committedText, kSrfLearnCommitDefault);
}

void SrfTip_LearnCommitEx(const std::wstring& reading, const std::wstring& committedText,
                          unsigned long flags) {
  if (IsCurrentProcessAppContainer()) return;
  if (reading.empty() || committedText.empty()) return;
  if (reading.size() > kMaxBridgeInputUnits || committedText.size() > kMaxLearnPhraseUnits) return;
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return;
  }
  PruneLocalLookupCachePreservingHot();
  QueueLearnCommitAsync(reading, committedText, flags);
  // 引擎学习在后台完成；学习完成时才会再次失效。这里先失效一次，避免
  // 学习处理期间用户重打同一 reading 时本地缓存仍返回旧候选列表。
  InvalidateLocalLookupCacheReading(reading);
}

unsigned long long SrfTip_LearnCommitExWithCompletion(const std::wstring& reading,
                                                      const std::wstring& committedText,
                                                      unsigned long flags, HWND completionWindow,
                                                      UINT completionMessage) {
  if (IsCurrentProcessAppContainer()) return 0;
  if (reading.empty() || committedText.empty() || !completionWindow || completionMessage == 0) {
    return 0;
  }
  if (reading.size() > kMaxBridgeInputUnits || committedText.size() > kMaxLearnPhraseUnits) {
    return 0;
  }
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return 0;
  }
  PruneLocalLookupCachePreservingHot();
  unsigned long long requestId =
      QueueLearnCommitAsync(reading, committedText, flags, completionWindow, completionMessage);
  InvalidateLocalLookupCacheReading(reading);
  return requestId;
}

void SrfTip_LearnCorrection(const std::wstring& rawReading, const std::wstring& correctedReading,
                            const std::wstring& committedText) {
  if (IsCurrentProcessAppContainer()) return;
  if (rawReading.empty() || correctedReading.empty() || committedText.empty()) return;
  if (rawReading.size() > kMaxBridgeInputUnits || correctedReading.size() > kMaxBridgeInputUnits ||
      committedText.size() > kMaxLearnPhraseUnits) {
    return;
  }
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return;
  }
  PruneLocalLookupCachePreservingHot();
  QueueLearnCorrectionAsync(rawReading, correctedReading, committedText);
  // 纠错学习会改写 rawReading 与 correctedReading 两组的候选顺序。
  InvalidateLocalLookupCacheReading(rawReading);
  InvalidateLocalLookupCacheReading(correctedReading);
}

void SrfTip_LearnSelectionFeedback(const std::wstring& reading, const std::wstring& committedText,
                                   unsigned long selectedIndex, unsigned long page,
                                   const std::vector<std::wstring>& skippedCandidates) {
  if (IsCurrentProcessAppContainer()) return;
  if (reading.empty() || committedText.empty()) return;
  if (reading.size() > kMaxBridgeInputUnits || committedText.size() > kMaxLearnPhraseUnits) {
    return;
  }
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return;
  }
  PruneLocalLookupCachePreservingHot();
  std::vector<std::wstring> queuedSkipped;
  queuedSkipped.reserve(skippedCandidates.size() < kMaxSelectionFeedbackSkipped
                            ? skippedCandidates.size()
                            : kMaxSelectionFeedbackSkipped);
  for (const auto& candidate : skippedCandidates) {
    if (candidate.empty() || candidate == committedText ||
        candidate.size() > kMaxLearnPhraseUnits) {
      continue;
    }
    queuedSkipped.push_back(candidate);
    if (queuedSkipped.size() >= kMaxSelectionFeedbackSkipped) break;
  }
  QueueLearnSelectionFeedbackAsync(reading, committedText, selectedIndex, page,
                                   std::move(queuedSkipped));
  // 选择反馈会更新同 reading 下的候选权重，处理期间立即失效本地缓存。
  InvalidateLocalLookupCacheReading(reading);
}

void SrfTip_ResetLearningContext(bool deletion) {
  if (IsCurrentProcessAppContainer()) return;
  auto& bridge = EngineBridgeClient::Instance();
  ClearLocalLookupCache();
  if (bridge.engineState.load(std::memory_order_acquire) != SrfEngineState::Ready) return;
  // Boundaries must follow pending commits on the same writer queue. Do
  // not block the TSF key callback or drop the reset on a busy pipe.
  {
    std::lock_guard<std::mutex> guard(bridge.learnQueueMutex);
    auto& queue = bridge.learnQueue;
    if (!queue.empty() && queue.back().kind == PendingLearnKind::Boundary) {
      queue.back().flags = deletion ? 1 : 0;
      return;
    }
    while (queue.size() >= kLearnQueueCapacity) DropLowestPriorityLearnRequestLocked();
    PendingLearnRequest request;
    request.kind = PendingLearnKind::Boundary;
    request.flags = deletion ? 1 : 0;
    queue.push_back(std::move(request));
  }
  EnsureLearnCommitWorkerRunning();
}

bool SrfTip_SetCandidatePin(const std::wstring& reading, const std::wstring& committedText,
                            bool pinned) {
  if (IsCurrentProcessAppContainer()) return false;
  if (reading.empty() || committedText.empty()) return false;
  if (reading.size() > kMaxBridgeInputUnits || committedText.size() > kMaxLearnPhraseUnits)
    return false;
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return false;
  }
  InvalidateLocalLookupCacheReading(reading);

  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state != SrfEngineState::Ready) {
    SrfTip_WarmupEngineAsync();
    return false;
  }

  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::try_to_lock);
  if (!guard.owns_lock()) return false;
  if (!EngineBridgeClient::Instance().EnsureLoadedLocked()) return false;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    std::wstring error;
    if (RemoteSetCandidatePinLocked(reading, committedText, pinned, &error)) return true;
    SetFailureDetailLocked(error.empty() ? L"shared engine candidate pin failed" : error);
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"candidate_pin_failed");
    EnsureRetryLoopScheduled();
  }
  if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
  return false;
}

void SrfTip_ApplyCandidateAction(const std::wstring& reading, const std::wstring& committedText,
                                 SrfCandidateAction action) {
  if (IsCurrentProcessAppContainer()) return;
  if (reading.empty() || committedText.empty()) return;
  if (reading.size() > kMaxBridgeInputUnits || committedText.size() > kMaxLearnPhraseUnits) return;
  if ((EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire) &
       kRustModeTraditionalOutput) != 0) {
    return;
  }
  InvalidateLocalLookupCacheReading(reading);

  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state != SrfEngineState::Ready) {
    SrfTip_WarmupEngineAsync();
    return;
  }

  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::try_to_lock);
  if (!guard.owns_lock()) return;
  if (!EngineBridgeClient::Instance().EnsureLoadedLocked()) return;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    std::wstring error;
    if (RemoteCandidateActionLocked(reading, committedText, action, &error)) {
      guard.unlock();
      InvalidateLocalLookupCacheReading(reading);
      return;
    }
    SetFailureDetailLocked(error.empty() ? L"shared engine candidate action failed" : error);
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"candidate_action_failed");
    EnsureRetryLoopScheduled();
  }
  if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
}

void SrfTip_RecordClipboardText(const std::wstring& text) {
  if (IsCurrentProcessAppContainer()) return;
  if (text.empty() || text.size() > kMaxClipboardTextUnits) return;

  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state != SrfEngineState::Ready) {
    SrfTip_WarmupEngineAsync();
    return;
  }

  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::defer_lock);
  const ULONGLONG deadline = GetTickCount64() + kLookupBusyWaitMs;
  while (!guard.try_lock() && GetTickCount64() < deadline)
    Sleep(0);
  if (!guard.owns_lock()) return;
  if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
      SrfEngineState::Ready)
    return;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    std::wstring error;
    if (RemoteRecordClipboardLocked(text, &error)) return;
    SetFailureDetailLocked(error.empty() ? L"shared engine clipboard record failed" : error);
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"clipboard_record_failed");
    EnsureRetryLoopScheduled();
  }
  if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
}

bool SrfTip_ResolveClipboardText(const std::wstring& id, std::wstring* text) {
  if (text) text->clear();
  if (IsCurrentProcessAppContainer()) return false;
  if (id.empty() || !text) return false;

  const SrfEngineState state =
      EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  if (state != SrfEngineState::Ready) {
    SrfTip_WarmupEngineAsync();
    return false;
  }

  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::defer_lock);
  const ULONGLONG deadline = GetTickCount64() + kLookupBusyWaitMs;
  while (!guard.try_lock() && GetTickCount64() < deadline)
    Sleep(0);
  if (!guard.owns_lock()) return false;
  if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
      SrfEngineState::Ready)
    return false;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    std::wstring error;
    if (RemoteResolveClipboardLocked(id, text, &error)) return true;
    SetFailureDetailLocked(error.empty() ? L"shared engine clipboard resolve failed" : error);
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"clipboard_resolve_failed");
    EnsureRetryLoopScheduled();
  }
  if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
  return false;
}

// Resolved clipboard texts keyed by entry id.  Entries are prefetched when a
// vvu candidate list is built, so the commit path resolves long entries from
// this cache instead of a blocking pipe round trip on the key thread.  Entry
// ids are immutable and never reused, and a removed id can no longer appear
// in a fresh candidate list, so a cached text stays valid for its id.
namespace {
constexpr size_t kResolvedClipboardCacheCapacity = 64;
constexpr size_t kResolvedClipboardCacheMaxUnits = 65536;
}  // namespace

bool SrfTip_ResolveClipboardTextCached(const std::wstring& id, std::wstring* text) {
  if (text) text->clear();
  if (id.empty() || !text) return false;
  {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().resolvedClipboardMutex);
    const auto it = EngineBridgeClient::Instance().resolvedClipboardCache.find(id);
    if (it != EngineBridgeClient::Instance().resolvedClipboardCache.end()) {
      *text = it->second;
      return true;
    }
  }
  if (!SrfTip_ResolveClipboardText(id, text)) return false;
  if (!text->empty() && text->size() <= kResolvedClipboardCacheMaxUnits) {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().resolvedClipboardMutex);
    if (EngineBridgeClient::Instance().resolvedClipboardCache.size() >=
        kResolvedClipboardCacheCapacity) {
      EngineBridgeClient::Instance().resolvedClipboardCache.clear();
    }
    EngineBridgeClient::Instance().resolvedClipboardCache[id] = *text;
  }
  return true;
}

void SrfTip_PrefetchClipboardTexts(const std::vector<std::wstring>& ids) {
  if (ids.empty()) return;
  std::vector<std::wstring> missing;
  missing.reserve(ids.size());
  {
    std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().resolvedClipboardMutex);
    for (const std::wstring& id : ids) {
      if (EngineBridgeClient::Instance().resolvedClipboardCache.find(id) ==
          EngineBridgeClient::Instance().resolvedClipboardCache.end()) {
        missing.push_back(id);
      }
    }
  }
  if (missing.empty()) return;
  // Runs off the key thread; SrfTip_ResolveClipboardText serializes pipe
  // access through EngineBridgeClient::Instance().connectionMutex itself.
  StartDetachedBackgroundWorker([missing = std::move(missing)]() {
    for (const std::wstring& id : missing) {
      std::wstring text;
      if (!SrfTip_ResolveClipboardText(id, &text) || text.empty() ||
          text.size() > kResolvedClipboardCacheMaxUnits) continue;
      std::lock_guard<std::mutex> guard(EngineBridgeClient::Instance().resolvedClipboardMutex);
      if (EngineBridgeClient::Instance().resolvedClipboardCache.size() >=
          kResolvedClipboardCacheCapacity) {
        EngineBridgeClient::Instance().resolvedClipboardCache.clear();
      }
      EngineBridgeClient::Instance().resolvedClipboardCache[id] = std::move(text);
    }
  });
}

bool TryServeLookupFromStaleCache(const std::wstring& reading, uint32_t modeFlags,
                                  std::vector<std::wstring>& candidates,
                                  std::vector<CandidateMetaParts>* metaScores,
                                  unsigned long long requestId, const wchar_t* reason,
                                  bool fullResult = false, bool* hasMore = nullptr) {
  if (!TryGetStaleLocalLookupCache(reading, modeFlags, candidates, metaScores, fullResult,
                                   hasMore)) {
    return false;
  }
  std::wstring detail = L"lookup fallback=local_cache stale=1 reason=";
  detail += reason ? reason : L"unknown";
  detail += L" candidates=";
  detail += std::to_wstring(candidates.size());
  if (requestId != 0) {
    detail += L" request_id=";
    detail += std::to_wstring(requestId);
  }
  AppendEngineFailureLogDeduped(detail);
  return true;
}

SrfLookupCandidatesStatus SrfTip_LookupCandidates(const std::wstring& reading,
                                                  std::vector<std::wstring>& candidates,
                                                  std::vector<CandidateMetaParts>* metaScores,
                                                  unsigned long long requestId, bool fullResult,
                                                  bool* hasMore) {
  candidates.clear();
  if (metaScores) metaScores->clear();
  if (hasMore) *hasMore = false;
  if (reading.empty() || reading.size() > kMaxBridgeInputUnits) {
    return SrfLookupCandidatesStatus::Empty;
  }
  if (requestId == 0) requestId = SrfTip_NextLookupRequestId();
  PublishLatestLookupRequestId(requestId);
  const uint32_t modeFlags =
      EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire);
  auto tryStale = [&](const wchar_t* reason) {
    return TryServeLookupFromStaleCache(reading, modeFlags, candidates, metaScores, requestId,
                                        reason, fullResult, hasMore);
  };
  if (TryGetLocalLookupCache(reading, modeFlags, candidates, metaScores, fullResult, hasMore)) {
    return SrfLookupCandidatesStatus::Ok;
  }

  const bool singleLetterLookup =
      reading.size() == 1 &&
      ((reading[0] >= L'a' && reading[0] <= L'z') || (reading[0] >= L'A' && reading[0] <= L'Z'));
  const ULONGLONG singleLetterDeadline = GetTickCount64() + kSingleLetterReadyWaitMs;
  SrfEngineState state = EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  while (singleLetterLookup && state != SrfEngineState::Ready &&
         GetTickCount64() < singleLetterDeadline) {
    Sleep(0);
    state = EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire);
  }
  if (state != SrfEngineState::Ready) {
    // Lookup never blocks the key path. If the engine is idle we kick off
    // warmup, and if it has failed we only schedule background retry.
    SrfTip_WarmupEngineAsync();
    if (tryStale(L"engine_not_ready")) {
      return SrfLookupCandidatesStatus::EngineNotReady;
    }
    return SrfLookupCandidatesStatus::EngineNotReady;
  }

  std::wstring failureSnap;
  std::unique_lock<std::mutex> guard(EngineBridgeClient::Instance().connectionMutex,
                                     std::defer_lock);
  const ULONGLONG lockDeadline =
      GetTickCount64() + (singleLetterLookup ? kSingleLetterReadyWaitMs : kLookupBusyWaitMs);
  while (!guard.try_lock() && GetTickCount64() < lockDeadline) {
    if (IsLookupRequestSuperseded(requestId)) {
      tryStale(L"superseded");
      return SrfLookupCandidatesStatus::Superseded;
    }
    Sleep(0);
  }
  if (!guard.owns_lock()) {
    if (tryStale(L"bridge_lock_busy")) {
      return SrfLookupCandidatesStatus::BridgeBusy;
    }
    return SrfLookupCandidatesStatus::BridgeBusy;
  }
  if (!EngineBridgeClient::Instance().EnsureLoadedLocked()) {
    failureSnap = EngineBridgeClient::Instance().lastEngineFailure;
    EngineBridgeClient::Instance().recoveryTriggerRequestId.store(requestId,
                                                                  std::memory_order_release);
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"lookup_ensure_failed");
    guard.unlock();
    EnsureRetryLoopScheduled();
    if (!failureSnap.empty()) AppendEngineFailureLogDeduped(failureSnap);
    if (tryStale(L"ensure_loaded_failed")) {
      return SrfLookupCandidatesStatus::EnsureFailed;
    }
    return SrfLookupCandidatesStatus::EnsureFailed;
  }
  EngineBridgeClient::Instance().connection.pendingModeFlags = modeFlags;

  int count = 0;
  if (EngineBridgeClient::Instance().connection.backend == EngineBackend::Remote) {
    std::wstring error;
    if (!RemoteLookupWithReconnectLocked(reading, requestId, &candidates, metaScores, &count,
                                         &error, fullResult, hasMore)) {
      failureSnap = error.empty() ? L"shared engine lookup failed" : error;
      if (requestId != 0) {
        failureSnap = L"request_id=" + std::to_wstring(requestId) + L" " + failureSnap;
      }
      if (IsLookupSupersededError(failureSnap)) {
        ResetLookupTimeoutStreak();
        if (tryStale(L"superseded")) {
          return SrfLookupCandidatesStatus::Superseded;
        }
        return SrfLookupCandidatesStatus::Superseded;
      }
      const bool remoteBusy = IsRemoteEngineBusyError(failureSnap);
      if (!remoteBusy) EngineBridgeClient::Instance().InvalidateRemoteBackendLocked();
      if (remoteBusy) {
        ResetLookupTimeoutStreak();
        AppendEngineFailureLogDeduped(failureSnap);
        if (tryStale(L"remote_busy")) {
          return SrfLookupCandidatesStatus::RemoteBusy;
        }
        return SrfLookupCandidatesStatus::RemoteBusy;
      }
      if (IsLookupTimeoutError(failureSnap) && ShouldRestartHelperAfterLookupTimeout()) {
        std::wstring restartDetail = L"shared engine helper restart requested after ";
        restartDetail += std::to_wstring(kLookupTimeoutRestartThreshold);
        restartDetail += L" consecutive lookup timeouts; last=";
        restartDetail += failureSnap;
        SetFailureDetailLocked(restartDetail);
        WriteEngineRecoveryState(restartDetail);
        std::wstring shutdownError;
        if (!RequestRemoteHelperShutdownLocked(&shutdownError) && !shutdownError.empty()) {
          restartDetail += L"; shutdown=";
          restartDetail += shutdownError;
          SetFailureDetailLocked(restartDetail);
          WriteEngineRecoveryState(restartDetail);
        }
        EngineBridgeClient::Instance().recoveryTriggerRequestId.store(requestId,
                                                                      std::memory_order_release);
        PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"lookup_timeout_restart");
        guard.unlock();
        EnsureRetryLoopScheduled();
        AppendEngineFailureLogDeduped(restartDetail);
        if (tryStale(L"lookup_timeout_restart")) {
          return SrfLookupCandidatesStatus::TransientFailure;
        }
        return SrfLookupCandidatesStatus::TransientFailure;
      }
      if (IsTransientRemoteLookupError(failureSnap)) {
        if (!IsLookupTimeoutError(failureSnap)) ResetLookupTimeoutStreak();
        EngineBridgeClient::Instance().recoveryTriggerRequestId.store(requestId,
                                                                      std::memory_order_release);
        PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"lookup_transient_error");
        guard.unlock();
        EnsureRetryLoopScheduled();
        AppendEngineFailureLogDeduped(failureSnap);
        if (tryStale(L"transient_remote_error")) {
          return SrfLookupCandidatesStatus::TransientFailure;
        }
        return SrfLookupCandidatesStatus::TransientFailure;
      }
      ResetLookupTimeoutStreak();
      SetFailureDetailLocked(failureSnap);
      EngineBridgeClient::Instance().recoveryTriggerRequestId.store(requestId,
                                                                    std::memory_order_release);
      PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"lookup_failed");
      EnsureRetryLoopScheduled();
      if (tryStale(L"lookup_failed")) {
        return SrfLookupCandidatesStatus::Failed;
      }
      return SrfLookupCandidatesStatus::Failed;
    } else {
      ResetLookupTimeoutStreak();
      goto finish_lookup;
    }
  } else {
    ResetLookupTimeoutStreak();
    failureSnap = L"shared engine backend is not connected";
    EngineBridgeClient::Instance().recoveryTriggerRequestId.store(requestId,
                                                                  std::memory_order_release);
    PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"lookup_backend_disconnected");
    EnsureRetryLoopScheduled();
    if (tryStale(L"backend_not_connected")) {
      return SrfLookupCandidatesStatus::BackendNotConnected;
    }
    return SrfLookupCandidatesStatus::BackendNotConnected;
  }
finish_lookup:
  if (!failureSnap.empty()) {
    AppendEngineFailureLogDeduped(failureSnap);
    return SrfLookupCandidatesStatus::Failed;
  }
  if (count <= 0 || candidates.empty()) return SrfLookupCandidatesStatus::Empty;
  PutLocalLookupCacheFrame(reading, modeFlags, fullResult, RemoteLookupResponseScratch());
  return SrfLookupCandidatesStatus::Ok;
}

void SrfTip_PrewarmSingleLetterLookupCacheAsync() {
  bool expected = false;
  if (!EngineBridgeClient::Instance().singleLetterPrewarmInFlight.compare_exchange_strong(
          expected, true, std::memory_order_acq_rel)) {
    return;
  }

  if (!StartDetachedBackgroundWorker([] {
        struct PrewarmFlagGuard {
          ~PrewarmFlagGuard() {
            EngineBridgeClient::Instance().singleLetterPrewarmInFlight.store(
                false, std::memory_order_release);
          }
        } guard;

        const ULONGLONG deadline = GetTickCount64() + 2500;
        while (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
                   SrfEngineState::Ready &&
               GetTickCount64() < deadline) {
          SrfTip_WarmupEngineAsync();
          Sleep(25);
        }
        if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
            SrfEngineState::Ready)
          return;

        const uint32_t modeFlags =
            EngineBridgeClient::Instance().pendingModeFlagsMirror.load(std::memory_order_acquire);
        auto interactiveLookupQuiet = []() {
          const ULONGLONG last = EngineBridgeClient::Instance().lastInteractiveLookupTick.load(
              std::memory_order_acquire);
          if (last == 0) return true;
          const ULONGLONG now = GetTickCount64();
          return now < last || now - last >= kPrewarmQuietAfterInteractiveLookupMs;
        };
        auto prewarmReading = [&](const std::wstring& reading) {
          if (EngineBridgeClient::Instance().engineState.load(std::memory_order_acquire) !=
              SrfEngineState::Ready)
            return false;
          if (EngineBridgeClient::Instance().pendingModeFlagsMirror.load(
                  std::memory_order_acquire) != modeFlags)
            return false;

          std::vector<std::wstring> candidates;
          std::vector<CandidateMetaParts> meta;
          if (TryGetLocalLookupCache(reading, modeFlags, candidates, &meta)) return true;
          if (!interactiveLookupQuiet()) return false;

          std::unique_lock<std::mutex> bridgeGuard(EngineBridgeClient::Instance().connectionMutex,
                                                   std::try_to_lock);
          if (!bridgeGuard.owns_lock()) return false;
          if (!interactiveLookupQuiet()) return false;
          if (!EngineBridgeClient::Instance().connection.initialized ||
              EngineBridgeClient::Instance().connection.backend != EngineBackend::Remote)
            return false;

          EngineBridgeClient::Instance().connection.pendingModeFlags = modeFlags;
          int count = 0;
          bool hasMore = false;
          std::wstring error;
          if (!RemoteLookupWithReconnectLocked(reading, 0, &candidates, &meta, &count, &error,
                                               false, &hasMore)) {
            if (!EngineBridgeClient::Instance().connection.initialized) {
              SetFailureDetailLocked(error.empty() ? L"shared engine prewarm failed" : error);
              const std::wstring failure = EngineBridgeClient::Instance().lastEngineFailure;
              PublishEngineState(SrfEngineState::Failed, ERROR_SUCCESS, L"prewarm_lookup_failed");
              bridgeGuard.unlock();
              EnsureRetryLoopScheduled();
              AppendEngineFailureLogDeduped(failure);
            }
            return false;
          }
          if (count <= 0 || candidates.empty()) {
            return false;
          }
          PutLocalLookupCacheFrame(reading, modeFlags, false, RemoteLookupResponseScratch());
          Sleep(0);
          return true;
        };
        for (wchar_t ch = L'a'; ch <= L'z'; ++ch) {
          std::wstring reading(1, ch);
          if (!prewarmReading(reading)) return;
        }
        for (const auto& reading : HotLookupPrewarmReadings()) {
          if (!prewarmReading(reading)) return;
        }
      })) {
    EngineBridgeClient::Instance().singleLetterPrewarmInFlight.store(false,
                                                                     std::memory_order_release);
  }
}
