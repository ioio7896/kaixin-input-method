#pragma once

#include <windows.h>
#include <string>
#include "game_input_policy.h"

inline std::uint64_t SrfGameFieldRegistryNumber(const std::wstring& path, const wchar_t* name) {
  std::uint64_t value = 0;
  DWORD bytes = sizeof(value);
  if (path.empty() || RegGetValueW(HKEY_CURRENT_USER, path.c_str(), name, RRF_RT_REG_QWORD, nullptr,
                                   &value, &bytes) != ERROR_SUCCESS)
    return 0;
  return value;
}

inline std::uint64_t SrfReadGameFieldProfile(const std::wstring& path, std::uint64_t signature) {
  if (!signature || path.empty()) return 0;
  const auto name = L"Field_" + std::to_wstring(signature);
  const auto stored = SrfGameFieldRegistryNumber(path, name.c_str());
  if (SrfValidGameFieldProfile(stored)) return stored;
  return SrfResolveGameFieldProfile(stored, signature,
                                    SrfGameFieldRegistryNumber(path, L"FieldSignature"));
}

inline bool SrfWriteGameFieldProfile(const std::wstring& path, std::uint64_t signature,
                                     std::uint64_t profile) {
  if (path.empty() || !signature || !SrfValidGameFieldProfile(profile)) return false;
  const auto name = L"Field_" + std::to_wstring(signature);
  return RegSetKeyValueW(HKEY_CURRENT_USER, path.c_str(), name.c_str(), REG_QWORD,
                         &profile, sizeof(profile)) == ERROR_SUCCESS;
}
