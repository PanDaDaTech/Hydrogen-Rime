#include "stdafx.h"
#include <resource.h>
#include <thread>
#include <vector>
#include <shellapi.h>
#include "HRimeTSF.h"
#include "LanguageBar.h"
#include "CandidateList.h"
#include "ResponseParser.h"
#include <HRimeUtility.h>

static const DWORD LANGBARITEMSINK_COOKIE = 0x42424242;

static void HMENU2ITfMenu(HMENU hMenu, ITfMenu* pTfMenu) {
  /* NOTE: Only limited functions are supported */
  int N = GetMenuItemCount(hMenu);
  for (int i = 0; i < N; i++) {
    MENUITEMINFO mii;
    mii.cbSize = sizeof(MENUITEMINFO);
    mii.fMask = MIIM_FTYPE | MIIM_ID | MIIM_STRING;
    mii.dwTypeData = NULL;
    if (GetMenuItemInfo(hMenu, i, TRUE, &mii)) {
      UINT id = mii.wID;
      if (mii.fType == MFT_SEPARATOR)
        pTfMenu->AddMenuItem(id, TF_LBMENUF_SEPARATOR, NULL, NULL, NULL, 0,
                             NULL);
      else if (mii.fType == MFT_STRING) {
        mii.dwTypeData = (LPWSTR)malloc(sizeof(WCHAR) * (mii.cch + 1));
        mii.cch++;
        if (GetMenuItemInfo(hMenu, i, TRUE, &mii))
          pTfMenu->AddMenuItem(id, 0, NULL, NULL, mii.dwTypeData, mii.cch,
                               NULL);
        free(mii.dwTypeData);
      }
    }
  }
}

static LPCWSTR GetHRimeRegName() {
  LPCWSTR HRIME_REG_NAME_;
  if (is_wow64())
    HRIME_REG_NAME_ = L"Software\\WOW6432Node\\Rime\\HRime";
  else
    HRIME_REG_NAME_ = L"Software\\Rime\\HRime";

  return HRIME_REG_NAME_;
}

CLangBarItemButton::CLangBarItemButton(com_ptr<HRimeTSF> pTextService,
                                       REFGUID guid,
                                       hrime::UIStyle& style)
    : _status(0),
      _style(style),
      _current_schema_zhung_icon(),
      _current_schema_ascii_icon() {
  DllAddRef();

  _pLangBarItemSink = NULL;
  _cRef = 1;
  _pTextService = pTextService;
  _guid = guid;
  ascii_mode = false;
}

CLangBarItemButton::~CLangBarItemButton() {
  DllRelease();
}

STDMETHODIMP CLangBarItemButton::QueryInterface(REFIID riid, void** ppvObject) {
  if (ppvObject == NULL)
    return E_INVALIDARG;

  *ppvObject = NULL;
  if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_ITfLangBarItem) ||
      IsEqualIID(riid, IID_ITfLangBarItemButton))
    *ppvObject = (ITfLangBarItemButton*)this;
  else if (IsEqualIID(riid, IID_ITfSource))
    *ppvObject = (ITfSource*)this;

  if (*ppvObject) {
    AddRef();
    return S_OK;
  }
  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) CLangBarItemButton::AddRef() {
  return ++_cRef;
}

STDMETHODIMP_(ULONG) CLangBarItemButton::Release() {
  LONG cr = --_cRef;
  assert(_cRef >= 0);
  if (_cRef == 0)
    delete this;
  return cr;
}

STDMETHODIMP CLangBarItemButton::GetInfo(TF_LANGBARITEMINFO* pInfo) {
  pInfo->clsidService = c_clsidTextService;
  pInfo->guidItem = _guid;
  pInfo->dwStyle = TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_BTN_MENU |
                   TF_LBI_STYLE_SHOWNINTRAY;
  pInfo->ulSort = 1;
  lstrcpyW(pInfo->szDescription, get_language_id() == TEXTSERVICE_LANGID_HANS
                                    ? L"HRime 中/英输入模式"
                                    : L"HRime Chinese/English mode");
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::GetStatus(DWORD* pdwStatus) {
  *pdwStatus = _status;
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::Show(BOOL fShow) {
  SetLangbarStatus(TF_LBI_STATUS_HIDDEN, fShow ? FALSE : TRUE);
  return S_OK;
}

static LANGID GetActiveProfileLangId() {
  CComPtr<ITfInputProcessorProfileMgr> pInputProcessorProfileMgr;
  HRESULT hr = pInputProcessorProfileMgr.CoCreateInstance(
      CLSID_TF_InputProcessorProfiles, NULL, CLSCTX_ALL);
  if (FAILED(hr))
    return MAKELANGID(LANG_CHINESE, SUBLANG_CHINESE_SIMPLIFIED);

  TF_INPUTPROCESSORPROFILE profile;
  hr = pInputProcessorProfileMgr->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD,
                                                   &profile);
  if (FAILED(hr))
    return MAKELANGID(LANG_CHINESE, SUBLANG_CHINESE_SIMPLIFIED);
  return profile.langid;
}

STDMETHODIMP CLangBarItemButton::GetTooltipString(BSTR* pbstrToolTip) {
  const bool chinese = get_language_id() == TEXTSERVICE_LANGID_HANS;
  const wchar_t* text;
  if (chinese)
    text = ascii_mode ? L"英文模式" : L"中文模式";
  else
    text = ascii_mode ? L"English mode" : L"Chinese mode";
  *pbstrToolTip = SysAllocString(text);
  return (*pbstrToolTip == NULL) ? E_OUTOFMEMORY : S_OK;
}

STDMETHODIMP CLangBarItemButton::OnClick(TfLBIClick click,
                                         POINT pt,
                                         const RECT* prcArea) {
  if (click == TF_LBI_CLK_LEFT) {
    _pTextService->_HandleLangBarMenuSelect(
        ascii_mode ? ID_HRIMETRAY_DISABLE_ASCII : ID_HRIMETRAY_ENABLE_ASCII);
    ascii_mode = !ascii_mode;
    if (_pLangBarItemSink) {
      _pLangBarItemSink->OnUpdate(TF_LBI_STATUS | TF_LBI_ICON | TF_LBI_TEXT |
                                  TF_LBI_TOOLTIP);
    }
  } else if (click == TF_LBI_CLK_RIGHT) {
    /* Open menu */
    HWND hwnd = _pTextService->_GetFocusedContextWindow();
    if (hwnd != NULL) {
      LANGID langid = get_language_id();
      HMENU menu;
      if (langid == TEXTSERVICE_LANGID_HANS) {
        menu = LoadMenuW(g_hInst, MAKEINTRESOURCE(IDR_MENU_POPUP_HANS));
      } else {
        menu = LoadMenuW(g_hInst, MAKEINTRESOURCE(IDR_MENU_POPUP));
      }
      HMENU popupMenu = GetSubMenu(menu, 0);
      UINT wID = TrackPopupMenuEx(
          popupMenu, TPM_NONOTIFY | TPM_RETURNCMD | TPM_HORPOSANIMATION, pt.x,
          pt.y, hwnd, NULL);
      DestroyMenu(menu);
      _pTextService->_HandleLangBarMenuSelect(wID);
    }
  }
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::InitMenu(ITfMenu* pMenu) {
  HMENU menu = LoadMenuW(g_hInst, MAKEINTRESOURCE(IDR_MENU_POPUP));
  HMENU popupMenu = GetSubMenu(menu, 0);
  HMENU2ITfMenu(popupMenu, pMenu);
  DestroyMenu(menu);
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::OnMenuSelect(UINT wID) {
  _pTextService->_HandleLangBarMenuSelect(wID);
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::GetIcon(HICON* phIcon) {
  const int cx = GetSystemMetrics(SM_CXSMICON);
  const int cy = GetSystemMetrics(SM_CYSMICON);
  const std::wstring& custom =
      ascii_mode ? _style.current_ascii_icon : _style.current_zhung_icon;
  if (!custom.empty()) {
    *phIcon = (HICON)LoadImageW(NULL, custom.c_str(), IMAGE_ICON, cx, cy,
                                LR_LOADFROMFILE);
  } else {
    UINT id;
    if (ascii_mode)
      id = IsTaskbarDarkMode() ? IDI_EN_DARK : IDI_EN;
    else
      id = IsTaskbarDarkMode() ? IDI_ZH_DARK : IDI_ZH;
    *phIcon = (HICON)LoadImageW(g_hInst, MAKEINTRESOURCEW(id), IMAGE_ICON, cx,
                                cy, 0);
  }
  return (*phIcon == NULL) ? E_FAIL : S_OK;
}

STDMETHODIMP CLangBarItemButton::GetText(BSTR* pbstrText) {
  *pbstrText = SysAllocString(ascii_mode ? L"英" : L"中");
  return (*pbstrText == NULL) ? E_OUTOFMEMORY : S_OK;
}

STDMETHODIMP CLangBarItemButton::AdviseSink(REFIID riid,
                                            IUnknown* punk,
                                            DWORD* pdwCookie) {
  if (!IsEqualIID(riid, IID_ITfLangBarItemSink))
    return CONNECT_E_CANNOTCONNECT;
  if (_pLangBarItemSink != NULL)
    return CONNECT_E_ADVISELIMIT;

  if (punk->QueryInterface(IID_ITfLangBarItemSink,
                           (LPVOID*)&_pLangBarItemSink) != S_OK) {
    _pLangBarItemSink = NULL;
    return E_NOINTERFACE;
  }
  *pdwCookie = LANGBARITEMSINK_COOKIE;
  return S_OK;
}

STDMETHODIMP CLangBarItemButton::UnadviseSink(DWORD dwCookie) {
  if (dwCookie != LANGBARITEMSINK_COOKIE || _pLangBarItemSink == NULL)
    return CONNECT_E_NOCONNECTION;
  _pLangBarItemSink = NULL;
  return S_OK;
}

void CLangBarItemButton::UpdateHRimeStatus(hrime::Status stat) {
  if (stat.ascii_mode != ascii_mode) {
    ascii_mode = stat.ascii_mode;
  }
  if (_current_schema_zhung_icon != _style.current_zhung_icon) {
    _current_schema_zhung_icon = _style.current_zhung_icon;
  }
  if (_current_schema_ascii_icon != _style.current_ascii_icon) {
    _current_schema_ascii_icon = _style.current_ascii_icon;
  }
  if (_pLangBarItemSink) {
    _pLangBarItemSink->OnUpdate(TF_LBI_STATUS | TF_LBI_ICON | TF_LBI_TEXT |
                                TF_LBI_TOOLTIP);
  }
}

void CLangBarItemButton::SetLangbarStatus(DWORD dwStatus, BOOL fSet) {
  BOOL isChange = FALSE;

  if (fSet) {
    if (!(_status & dwStatus)) {
      _status |= dwStatus;
      isChange = TRUE;
    }
  } else {
    if (_status & dwStatus) {
      _status &= ~dwStatus;
      isChange = TRUE;
    }
  }

  if (isChange && _pLangBarItemSink) {
    _pLangBarItemSink->OnUpdate(TF_LBI_STATUS | TF_LBI_ICON);
  }

  return;
}

std::wstring HRimeTSF::_GetRootDir() {
  std::wstring dir{};
  RegGetStringValue(HKEY_LOCAL_MACHINE, GetHRimeRegName(), L"HRimeRoot", dir);
  return dir;
}

void HRimeTSF::_HandleLangBarMenuSelect(UINT wID) {
  TSFLog("menu id=%u", (unsigned)wID);
  switch (wID) {
    case ID_HRIMETRAY_RERUN_SERVICE:
      {
        std::wstring dir{};
        if (RegGetStringValue(HKEY_LOCAL_MACHINE, GetHRimeRegName(), L"HRimeRoot",
                              dir) == ERROR_SUCCESS) {
          std::thread th([dir]() {
            ShellExecuteW(NULL, L"open", (dir + L"\\HRimeServer.exe").c_str(),
                          L"/restart", dir.c_str(), SW_SHOWNORMAL);
          });
          th.detach();
        }
      }
      break;
    default:
      // 服务重启过 / 还没握手时先补一次重连，菜单命令别悄悄丢掉。
      if (!m_client.Echo()) {
        _Reconnect();
      }
      m_client.TrayCommand(wID);
      {
        hrime::ResponseParser parser(NULL, NULL, &_status, NULL,
                                     &_cand->style());
        if (m_client.GetResponseData(std::ref(parser)))
          _UpdateLanguageBar(_status);
      }
      break;
  }
}

HWND HRimeTSF::_GetFocusedContextWindow() {
  HWND hwnd = NULL;
  ITfDocumentMgr* pDocMgr;
  if (_pThreadMgr->GetFocus(&pDocMgr) == S_OK && pDocMgr != NULL) {
    ITfContext* pContext;
    if (pDocMgr->GetTop(&pContext) == S_OK && pContext != NULL) {
      ITfContextView* pContextView;
      if (pContext->GetActiveView(&pContextView) == S_OK &&
          pContextView != NULL) {
        pContextView->GetWnd(&hwnd);
        pContextView->Release();
      }
      pContext->Release();
    }
    pDocMgr->Release();
  }

  if (hwnd == NULL) {
    HWND hwndForeground = GetForegroundWindow();
    if (GetWindowThreadProcessId(hwndForeground, NULL) == GetCurrentThreadId())
      hwnd = hwndForeground;
  }

  return hwnd;
}

BOOL HRimeTSF::_InitLanguageBar() {
  com_ptr<ITfLangBarItemMgr> pLangBarItemMgr;
  BOOL fRet = FALSE;

  if (_pThreadMgr->QueryInterface(&pLangBarItemMgr) != S_OK)
    return FALSE;

  if ((_pLangBarButton = new CLangBarItemButton(this, GUID_LBI_INPUTMODE,
                                                _cand->style())) == NULL)
    return FALSE;

  if (pLangBarItemMgr->AddItem(_pLangBarButton) != S_OK) {
    _pLangBarButton = NULL;
    return FALSE;
  }

  _pLangBarButton->Show(_UseToolbar() ? FALSE : TRUE);
  fRet = TRUE;

  return fRet;
}

void HRimeTSF::_UninitLanguageBar() {
  com_ptr<ITfLangBarItemMgr> pLangBarItemMgr;

  if (_pLangBarButton == NULL)
    return;

  if (_pThreadMgr->QueryInterface(&pLangBarItemMgr) == S_OK) {
    pLangBarItemMgr->RemoveItem(_pLangBarButton);
  }

  _pLangBarButton = NULL;
}

void HRimeTSF::_UpdateLanguageBar(hrime::Status stat) {
  if (!_pLangBarButton)
    return;
  DWORD flags;
  _GetCompartmentDWORD(flags, GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION);
  if (stat.ascii_mode)
    flags &= (~TF_CONVERSIONMODE_NATIVE);
  else
    flags |= TF_CONVERSIONMODE_NATIVE;
  if (stat.full_shape)
    flags |= TF_CONVERSIONMODE_FULLSHAPE;
  else
    flags &= (~TF_CONVERSIONMODE_FULLSHAPE);
  _SetCompartmentDWORD(flags, GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION);

  _pLangBarButton->UpdateHRimeStatus(stat);
  _SyncToolbar();
}

bool HRimeTSF::_UseToolbar() const {
  const std::wstring& mode = _toolbar_mode;
  if (mode == L"never" || mode == L"off" || mode == L"0")
    return false;
  if (mode == L"always" || mode == L"on" || mode == L"1")
    return true;
  return IsWinPE();
}

void HRimeTSF::_SyncToolbar() {
  if (_toolbar_hidden_by_user) {
    _langbar_hidden_by_toolbar = false;
    if (_pLangBarButton)
      _pLangBarButton->Show(TRUE);
    if (_toolbar)
      _toolbar->Hide();
    return;
  }
  const bool use_toolbar = _UseToolbar();
  if (use_toolbar) {
    if (_pLangBarButton)
      _pLangBarButton->Show(FALSE);
    _langbar_hidden_by_toolbar = true;
  } else if (_langbar_hidden_by_toolbar) {
    _langbar_hidden_by_toolbar = false;
    if (_pLangBarButton)
      _pLangBarButton->Show(TRUE);
  }

  if (!use_toolbar) {
    if (_toolbar)
      _toolbar->Hide();
    return;
  }
  if (!_toolbar) {
    _toolbar.reset(new hrime::Toolbar());
    _toolbar->SetCallback([this](int action) {
      _HandleToolbarAction(action);
    });
    if (!_toolbar->Create()) {
      TSFLog("toolbar create failed");
      _toolbar.reset();
      return;
    }
    TSFLog("toolbar created mode=%ls", _toolbar_mode.c_str());
  }
  _toolbar->Update(_status.ascii_mode, _status.ascii_punct, _status.full_shape,
                   _cand->style());
  _toolbar->Show();
}

void HRimeTSF::_DestroyToolbar() {
  if (_toolbar) {
    _toolbar->Destroy();
    _toolbar.reset();
  }
  _toolbar_hidden_by_user = false;
}

#define ID_TOOLBAR_LOCAL_HIDE 0x7F01

static void MenuAppendSep(HMENU menu) {
  MENUITEMINFOW mii = {};
  mii.cbSize = sizeof(mii);
  mii.fMask = MIIM_FTYPE;
  mii.fType = MFT_SEPARATOR;
  InsertMenuItemW(menu, GetMenuItemCount(menu), TRUE, &mii);
}

static void MenuAppendItem(HMENU menu,
                           UINT id,
                           LPCWSTR text,
                           bool checked) {
  MENUITEMINFOW mii = {};
  mii.cbSize = sizeof(mii);
  mii.fMask = MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING;
  mii.fType = MFT_STRING;
  mii.fState = checked ? MFS_CHECKED : MFS_UNCHECKED;
  mii.wID = id;
  mii.dwTypeData = (LPWSTR)text;
  mii.cch = (UINT)wcslen(text);
  InsertMenuItemW(menu, GetMenuItemCount(menu), TRUE, &mii);
}

static void MenuAppendSubmenu(HMENU menu, HMENU sub, LPCWSTR text) {
  MENUITEMINFOW mii = {};
  mii.cbSize = sizeof(mii);
  mii.fMask = MIIM_FTYPE | MIIM_STRING | MIIM_SUBMENU;
  mii.fType = MFT_STRING;
  mii.hSubMenu = sub;
  mii.dwTypeData = (LPWSTR)text;
  mii.cch = (UINT)wcslen(text);
  InsertMenuItemW(menu, GetMenuItemCount(menu), TRUE, &mii);
}

// 读 default.custom.yaml 的 schema_list 判断当前方案组：0 纯拼音，1 纯五笔，2 混输，-1 未知。
static int ReadSchemaModeForMenu() {
  std::wstring userDir;
  if (RegGetStringValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                        L"RimeUserDir", userDir) != ERROR_SUCCESS ||
      userDir.empty()) {
    wchar_t appdata[MAX_PATH] = {0};
    if (GetEnvironmentVariableW(L"APPDATA", appdata, MAX_PATH) == 0)
      return -1;
    userDir = std::wstring(appdata) + L"\\HRime";
  }
  std::wstring path = userDir + L"\\default.custom.yaml";
  HANDLE hFile = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
                             NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
  if (hFile == INVALID_HANDLE_VALUE)
    return -1;
  std::string content;
  char buf[4096];
  DWORD readBytes = 0;
  while (content.size() < 256 * 1024 &&
         ReadFile(hFile, buf, sizeof(buf), &readBytes, NULL) && readBytes > 0) {
    content.append(buf, readBytes);
  }
  CloseHandle(hFile);

  size_t listPos = content.find("schema_list:");
  if (listPos == std::string::npos)
    return -1;
  size_t lineStart = content.rfind('\n', listPos);
  lineStart = (lineStart == std::string::npos) ? 0 : lineStart + 1;
  size_t schemaIndent = listPos - lineStart;
  size_t pos = content.find('\n', listPos);
  pos = (pos == std::string::npos) ? content.size() : pos + 1;
  bool hasWubi = false, hasOther = false, any = false;
  while (pos < content.size()) {
    size_t end = content.find('\n', pos);
    if (end == std::string::npos)
      end = content.size();
    std::string line = content.substr(pos, end - pos);
    pos = end + 1;
    if (!line.empty() && line.back() == '\r')
      line.pop_back();
    size_t ind = 0;
    while (ind < line.size() && line[ind] == ' ')
      ind++;
    std::string trim = line.substr(ind);
    if (trim.empty() || trim[0] == '#')
      continue;
    if (ind <= schemaIndent && trim[0] != '-')
      break;
    if (trim[0] != '-')
      continue;
    size_t s = trim.find("schema:");
    if (s == std::string::npos)
      continue;
    s += 7;
    while (s < trim.size() && (trim[s] == ' ' || trim[s] == '\t'))
      s++;
    std::string id;
    while (s < trim.size() && trim[s] != ' ' && trim[s] != '\t' &&
           trim[s] != '\r' && trim[s] != '#' && trim[s] != ',') {
      if (trim[s] != '\'' && trim[s] != '"' && trim[s] != ']')
        id.push_back(trim[s]);
      s++;
    }
    if (!id.empty()) {
      any = true;
      if (id == "wubi86_jidian")
        hasWubi = true;
      else
        hasOther = true;
    }
  }
  if (!any)
    return -1;
  if (hasWubi && hasOther)
    return 2;
  return hasWubi ? 1 : 0;
}

static bool FileExistsNormal(const std::wstring& path) {
  DWORD attr = GetFileAttributesW(path.c_str());
  return attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY) == 0;
}

static void AddDriveRoot(std::vector<std::wstring>& roots, const std::wstring& dir) {
  if (dir.size() < 2 || dir[1] != L':')
    return;
  std::wstring root = dir.substr(0, 2) + L"\\";
  for (const auto& r : roots) {
    if (_wcsicmp(r.c_str(), root.c_str()) == 0)
      return;
  }
  roots.push_back(root);
}

static bool LaunchExe(const std::wstring& path,
                      const std::wstring& workDir,
                      long& detail) {
  HINSTANCE h = ShellExecuteW(NULL, L"open", path.c_str(), NULL,
                              workDir.empty() ? NULL : workDir.c_str(),
                              SW_SHOWNORMAL);
  if (reinterpret_cast<INT_PTR>(h) > 32) {
    detail = 0;
    return true;
  }
  // 精简系统 ShellExecute 失败时用 CreateProcess 兜底。
  std::vector<wchar_t> cmd(path.begin(), path.end());
  cmd.push_back(0);
  STARTUPINFOW si = {};
  si.cb = sizeof(si);
  PROCESS_INFORMATION pi = {};
  if (CreateProcessW(NULL, cmd.data(), NULL, NULL, FALSE, 0, NULL,
                     workDir.empty() ? NULL : workDir.c_str(), &si, &pi)) {
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    detail = 1;
    return true;
  }
  detail = (long)GetLastError();
  return false;
}

// 优先 KuerPE 固定路径，再查各固定盘常见工具目录。
static std::wstring FindFreeVkExe() {
  const std::wstring fixed =
      L"X:\\Program Files\\SOFT\\FreeVK\\FreeVK.exe";
  if (FileExistsNormal(fixed))
    return fixed;

  std::vector<std::wstring> roots;
  wchar_t sysDrive[16] = {0};
  if (GetEnvironmentVariableW(L"SystemDrive", sysDrive, 16) > 0)
    AddDriveRoot(roots, sysDrive);
  wchar_t winDir[MAX_PATH] = {0};
  if (GetWindowsDirectoryW(winDir, MAX_PATH) > 0)
    AddDriveRoot(roots, winDir);
  AddDriveRoot(roots, L"C:\\");

  DWORD mask = GetLogicalDrives();
  for (int i = 0; i < 26; i++) {
    if (!(mask & (1u << i)))
      continue;
    wchar_t r[4] = {(wchar_t)(L'A' + i), L':', L'\\', 0};
    if (GetDriveTypeW(r) == DRIVE_FIXED)
      AddDriveRoot(roots, r);
  }

  static const wchar_t* relPaths[] = {
      L"FreeVK.exe",
      L"Tools\\FreeVK.exe",
      L"Tool\\FreeVK.exe",
      L"Program Files\\FreeVK.exe",
      L"Program Files\\FreeVK\\FreeVK.exe",
      L"Program Files\\SOFT\\FreeVK\\FreeVK.exe",
      L"Program Files (x86)\\FreeVK.exe",
      L"Program Files (x86)\\FreeVK\\FreeVK.exe",
      L"Windows\\FreeVK.exe",
  };
  for (const auto& root : roots) {
    for (const wchar_t* rel : relPaths) {
      std::wstring candidate = root + rel;
      if (FileExistsNormal(candidate))
        return candidate;
    }
    static const wchar_t* parentDirs[] = {
        L"", L"Tools", L"Tool", L"Program Files", L"Program Files (x86)"};
    for (const wchar_t* sub : parentDirs) {
      std::wstring base = root + sub;
      std::wstring pattern = base + L"\\*FreeVK*";
      WIN32_FIND_DATAW fd = {};
      HANDLE hFind = FindFirstFileW(pattern.c_str(), &fd);
      if (hFind == INVALID_HANDLE_VALUE)
        continue;
      do {
        if (!(fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY))
          continue;
        if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0)
          continue;
        std::wstring candidate = base + L"\\" + fd.cFileName + L"\\FreeVK.exe";
        if (FileExistsNormal(candidate)) {
          FindClose(hFind);
          return candidate;
        }
      } while (FindNextFileW(hFind, &fd));
      FindClose(hFind);
    }
  }
  return L"";
}

void HRimeTSF::_ShowToolbarContextMenu() {
  HMENU menu = CreatePopupMenu();
  HMENU quickMenu = CreatePopupMenu();
  HMENU helpMenu = CreatePopupMenu();
  if (!menu || !quickMenu || !helpMenu) {
    if (menu)
      DestroyMenu(menu);
    if (quickMenu)
      DestroyMenu(quickMenu);
    if (helpMenu)
      DestroyMenu(helpMenu);
    return;
  }

  MenuAppendItem(menu, ID_HRIMETRAY_SETTINGS, L"设置属性(&P)", false);
  MenuAppendSep(menu);

  MenuAppendItem(quickMenu, ID_HRIMETRAY_HALF_SHAPE, L"半角(&B)", !_status.full_shape);
  MenuAppendItem(quickMenu, ID_HRIMETRAY_FULL_SHAPE, L"全角(&Y)", _status.full_shape);
  MenuAppendSep(quickMenu);
  MenuAppendItem(quickMenu, ID_HRIMETRAY_CHINESE_PUNCT, L"中文标点", !_status.ascii_punct);
  MenuAppendItem(quickMenu, ID_HRIMETRAY_ENGLISH_PUNCT, L"英文标点", _status.ascii_punct);
  MenuAppendSubmenu(menu, quickMenu, L"快速切换(&K)");

  MenuAppendItem(menu, ID_TOOLBAR_LOCAL_HIDE, L"隐藏状态栏(&Y)", false);
  MenuAppendSep(menu);

  int mode = ReadSchemaModeForMenu();
  MenuAppendItem(menu, ID_HRIMETRAY_MODE_WUBI, L"纯五笔(&W)", mode == 1);
  MenuAppendItem(menu, ID_HRIMETRAY_MODE_MIXED, L"五笔拼音混输(&X)", mode == 2);
  MenuAppendItem(menu, ID_HRIMETRAY_MODE_PINYIN, L"纯拼音(&Q)", mode == 0);
  MenuAppendSep(menu);

  MenuAppendItem(helpMenu, ID_HRIMETRAY_ABOUT, L"关于(&A)", false);
  MenuAppendSubmenu(menu, helpMenu, L"帮助(&H)");

  HWND owner = _GetFocusedContextWindow();
  if (!owner || !IsWindow(owner))
    owner = GetForegroundWindow();
  if (!owner)
    owner = GetDesktopWindow();

  POINT pt = {0, 0};
  GetCursorPos(&pt);
  SetForegroundWindow(owner);
  UINT cmd = TrackPopupMenuEx(
      menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
      pt.x, pt.y, owner, NULL);
  PostMessageW(owner, WM_NULL, 0, 0);
  DestroyMenu(menu);

  TSFLog("toolbar context menu cmd=%u", (unsigned)cmd);
  if (cmd != 0)
    _HandleToolbarMenuCommand(cmd);
}

void HRimeTSF::_HandleToolbarMenuCommand(UINT wID) {
  if (wID == ID_TOOLBAR_LOCAL_HIDE) {
    _toolbar_hidden_by_user = true;
    if (_toolbar)
      _toolbar->Hide();
    if (_pLangBarButton)
      _pLangBarButton->Show(TRUE);
    return;
  }
  _HandleLangBarMenuSelect(wID);
}

void HRimeTSF::_HandleToolbarAction(int action) {
  TSFLog("toolbar action=%d ascii=%d punct=%d full=%d", action,
         (int)_status.ascii_mode, (int)_status.ascii_punct, (int)_status.full_shape);
  if (action < 1 || action > 6)
    return;
  switch (action) {
    case 1:
      _HandleLangBarMenuSelect(
          _status.ascii_mode ? ID_HRIMETRAY_DISABLE_ASCII : ID_HRIMETRAY_ENABLE_ASCII);
      break;
    case 2:
      _HandleLangBarMenuSelect(ID_HRIMETRAY_TOGGLE_ASCII_PUNCT);
      break;
    case 3:
      _HandleLangBarMenuSelect(ID_HRIMETRAY_TOGGLE_FULL_SHAPE);
      break;
    case 4:
      _HandleLangBarMenuSelect(ID_HRIMETRAY_SETTINGS);
      break;
    case 5: {
      std::wstring root = _GetRootDir();
      while (!root.empty() && (root.back() == L'\\' || root.back() == L'/'))
        root.pop_back();
      std::thread([root]() {
        bool launched = false;
        long detail = 0;
        if (!root.empty()) {
          std::wstring hkPath = root + L"\\HKeyboard.exe";
          if (FileExistsNormal(hkPath))
            launched = LaunchExe(hkPath, root, detail);
          TSFLog("soft keyboard HKeyboard ok=%d detail=%ld", (int)launched, detail);
        }
        if (!launched) {
          std::wstring freeVk = FindFreeVkExe();
          if (!freeVk.empty()) {
            std::wstring workDir = freeVk.substr(0, freeVk.find_last_of(L"\\/"));
            launched = LaunchExe(freeVk, workDir, detail);
            TSFLog("soft keyboard FreeVK path=%ls ok=%d detail=%ld",
                   freeVk.c_str(), (int)launched, detail);
          } else {
            TSFLog("soft keyboard FreeVK not found");
          }
        }
        if (!launched) {
          wchar_t sysDir[MAX_PATH] = {0};
          std::wstring oskPath = L"osk.exe";
          if (GetSystemDirectoryW(sysDir, MAX_PATH) > 0)
            oskPath = std::wstring(sysDir) + L"\\osk.exe";
          launched = LaunchExe(oskPath, L"", detail);
          TSFLog("soft keyboard OSK ok=%d detail=%ld", (int)launched, detail);
        }
      }).detach();
      break;
    }
    case 6:
      _ShowToolbarContextMenu();
      break;
    default:
      break;
  }
}

void HRimeTSF::_ShowLanguageBar(BOOL show) {
  if (!_pLangBarButton)
    return;
  if (_UseToolbar() && !_toolbar_hidden_by_user)
    show = FALSE;
  _pLangBarButton->Show(show);
}

void HRimeTSF::_EnableLanguageBar(BOOL enable) {
  if (!_pLangBarButton)
    return;
  _pLangBarButton->SetLangbarStatus(TF_LBI_STATUS_DISABLED, !enable);
}
