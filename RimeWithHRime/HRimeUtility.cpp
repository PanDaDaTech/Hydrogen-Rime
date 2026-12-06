#include "stdafx.h"
#include <filesystem>
#include <fstream>
#include <iterator>
#include <mutex>
#include <string>
#include <HRimeUtility.h>

fs::path HRimeUserDataPath() {
  WCHAR _path[MAX_PATH] = {0};
  const WCHAR KEY[] = L"Software\\Rime\\HRime";
  HKEY hKey;
  LSTATUS ret = RegOpenKey(HKEY_CURRENT_USER, KEY, &hKey);
  if (ret == ERROR_SUCCESS) {
    DWORD len = sizeof(_path);
    DWORD type = 0;
    DWORD data = 0;
    ret =
        RegQueryValueEx(hKey, L"RimeUserDir", NULL, &type, (LPBYTE)_path, &len);
    RegCloseKey(hKey);
    if (ret == ERROR_SUCCESS && type == REG_SZ && _path[0]) {
      return fs::path(_path);
    }
  }
  // default location
  ExpandEnvironmentStringsW(L"%AppData%\\Rime", _path, _countof(_path));
  return fs::path(_path);
}

void MigrateLegacyUserConfig() {
  static std::once_flag once;
  std::call_once(once, [] {
    std::error_code ec;
    const fs::path dir = HRimeUserDataPath();
    const fs::path legacy = dir / L"weasel.custom.yaml";
    const fs::path current = dir / L"hrime.custom.yaml";
    if (fs::exists(current, ec) || !fs::exists(legacy, ec))
      return;

    std::string content;
    {
      std::ifstream in(legacy, std::ios::binary);
      if (!in)
        return;
      content.assign(std::istreambuf_iterator<char>(in),
                     std::istreambuf_iterator<char>());
    }

    // 设置页把字体、字号、配色写在 Weasel::UIStyleSettings 这个节点下，
    // 新版读的是 HRime::UIStyleSettings。只改文件名不改节点名，这部分
    // 配置等于没搬过来，用户会以为自己的设置被重置了。
    const std::string kOldNode = "Weasel::UIStyleSettings";
    const std::string kNewNode = "HRime::UIStyleSettings";
    for (size_t at = content.find(kOldNode); at != std::string::npos;
         at = content.find(kOldNode))
      content.replace(at, kOldNode.size(), kNewNode);

    std::ofstream out(current, std::ios::binary | std::ios::trunc);
    if (!out)
      return;
    out.write(content.data(), static_cast<std::streamsize>(content.size()));
    out.close();
    if (!out)
      return;
    // 确认写出去了才删旧文件；失败就留着，用户还能自己拷一份过去。
    fs::remove(legacy, ec);
  });
}

fs::path HRimeSharedDataPath() {
  wchar_t _path[MAX_PATH] = {0};
  GetModuleFileNameW(NULL, _path, _countof(_path));
  return fs::path(_path).remove_filename().append("data");
}

std::string GetCustomResource(const char* name, const char* type) {
  const HINSTANCE module = 0;  // main executable
  HRSRC hRes = FindResourceA(module, name, type);
  if (hRes) {
    HGLOBAL hData = LoadResource(module, hRes);
    if (hData) {
      const char* data = (const char*)::LockResource(hData);
      size_t size = ::SizeofResource(module, hRes);

      if (data && size) {
        if (data[size - 1] == '\0')  // null-terminated string
          size--;
        return std::string(data, size);
      }
    }
  }

  return std::string();
}
