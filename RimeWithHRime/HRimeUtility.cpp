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
  ExpandEnvironmentStringsW(L"%AppData%\\HRime", _path, _countof(_path));
  return fs::path(_path);
}

namespace {

// 改名前的默认用户目录，也是官方小狼毫一直在用的目录。
fs::path LegacyRimeUserPath() {
  WCHAR path[MAX_PATH] = {0};
  ExpandEnvironmentStringsW(L"%AppData%\\Rime", path, _countof(path));
  return fs::path(path);
}

// rime 在 deploy 时会把 distribution_code_name（固定是 HRime）写进
// installation.yaml。靠它认目录归属：不是我们的就一个文件都不碰，
// 免得把官方小狼毫的词库当成自己的搬走。
bool LooksLikeHRimeData(const fs::path& dir) {
  std::error_code ec;
  if (fs::exists(dir / L"hrime.custom.yaml", ec))
    return true;
  std::ifstream in(dir / L"installation.yaml", std::ios::binary);
  if (!in)
    return false;
  const std::string text((std::istreambuf_iterator<char>(in)),
                         std::istreambuf_iterator<char>());
  return text.find("HRime") != std::string::npos;
}

// 新版默认用户目录。只在这个路径上做搬迁：用户自己指定过目录的，说明他
// 清楚自己在干什么，不去动他。
fs::path DefaultHRimeUserPath() {
  WCHAR path[MAX_PATH] = {0};
  ExpandEnvironmentStringsW(L"%AppData%\\HRime", path, _countof(path));
  return fs::path(path);
}

// 目录里是不是已经有用户在用的东西。安装包会先往新目录铺一份预编译缓存，
// 光看目录存不存在会误判成「已经迁移过了」。
bool HasUserData(const fs::path& dir) {
  std::error_code ec;
  for (const wchar_t* name :
       {L"installation.yaml", L"default.custom.yaml", L"user.yaml",
        L"hrime.custom.yaml", L"weasel.custom.yaml"}) {
    if (fs::exists(dir / name, ec))
      return true;
  }
  for (const auto& entry : fs::directory_iterator(dir, ec)) {
    if (entry.path().extension() == L".userdb")
      return true;
  }
  return false;
}

}  // namespace

void MigrateLegacyUserConfig() {
  static std::once_flag once;
  std::call_once(once, [] {
    std::error_code ec;
    const fs::path legacy_dir = LegacyRimeUserPath();
    const fs::path current_dir = HRimeUserDataPath();

    // 1) 用户目录：%APPDATA%\Rime → %APPDATA%\HRime。
    // 以前跟官方小狼毫共用同一个目录，userdb、default.custom.yaml、
    // build 缓存全是共享的，两套输入法装在一起会互相写坏。
    if (current_dir == DefaultHRimeUserPath() && legacy_dir != current_dir &&
        fs::exists(legacy_dir, ec) && LooksLikeHRimeData(legacy_dir) &&
        !HasUserData(current_dir)) {
      // 安装包刚铺进去的那份预编译缓存是按默认配置编的，用户的旧数据要
      // 占这个目录，先让它让开，否则 rename 会失败、复制也只能复制半份。
      fs::remove_all(current_dir, ec);
      ec.clear();
      fs::rename(legacy_dir, current_dir, ec);
      if (ec) {
        // 跨卷或者目录被占用时改名会失败，退化成整目录复制，
        // 旧目录留着不删，宁可多占一份也不丢用户词典。
        ec.clear();
        fs::create_directories(current_dir, ec);
        fs::copy(legacy_dir, current_dir,
                 fs::copy_options::recursive | fs::copy_options::skip_existing,
                 ec);
      }
    }

    // 2) 配置文件：weasel.custom.yaml → hrime.custom.yaml
    const fs::path legacy_file = current_dir / L"weasel.custom.yaml";
    const fs::path current_file = current_dir / L"hrime.custom.yaml";
    if (fs::exists(current_file, ec) || !fs::exists(legacy_file, ec))
      return;

    std::string content;
    {
      std::ifstream in(legacy_file, std::ios::binary);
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

    std::ofstream out(current_file, std::ios::binary | std::ios::trunc);
    if (!out)
      return;
    out.write(content.data(), static_cast<std::streamsize>(content.size()));
    out.close();
    if (!out)
      return;
    // 确认写出去了才删旧文件；失败就留着，用户还能自己拷一份过去。
    fs::remove(legacy_file, ec);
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
