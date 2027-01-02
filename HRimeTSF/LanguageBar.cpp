#include "stdafx.h"
#include <resource.h>
#include <thread>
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
  if (_toolbar_focus) {
    _toolbar->Show();
  } else {
    _toolbar->Hide();
  }
}

void HRimeTSF::_DestroyToolbar() {
  if (_toolbar) {
    _toolbar->Destroy();
    _toolbar.reset();
  }
}

void HRimeTSF::_HandleToolbarAction(int action) {
  TSFLog("toolbar action=%d ascii=%d punct=%d full=%d", action,
         (int)_status.ascii_mode, (int)_status.ascii_punct, (int)_status.full_shape);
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
      // 软键盘：优先程序目录下的 HKeyboard.exe（大小写不敏感），不存在或启动失败回退 OSK.exe。
      std::wstring root = _GetRootDir();
      while (!root.empty() && (root.back() == L'\\' || root.back() == L'/'))
        root.pop_back();
      std::thread([root]() {
        bool launched = false;
        if (!root.empty()) {
          std::wstring hkPath = root + L"\\HKeyboard.exe";
          DWORD attr = GetFileAttributesW(hkPath.c_str());
          if (attr != INVALID_FILE_ATTRIBUTES &&
              (attr & FILE_ATTRIBUTE_DIRECTORY) == 0) {
            HINSTANCE h = ShellExecuteW(NULL, L"open", hkPath.c_str(), NULL,
                                        root.c_str(), SW_SHOWNORMAL);
            if (reinterpret_cast<INT_PTR>(h) > 32) {
              launched = true;
            }
            TSFLog("soft keyboard HKeyboard launch=%d ret=%d", (int)launched,
                   (int)(INT_PTR)h);
          }
        }
        if (!launched) {
          wchar_t sysDir[MAX_PATH] = {0};
          std::wstring oskPath;
          if (GetSystemDirectoryW(sysDir, MAX_PATH) > 0)
            oskPath = std::wstring(sysDir) + L"\\osk.exe";
          HINSTANCE h = ShellExecuteW(NULL, L"open",
                                      oskPath.empty() ? L"osk.exe" : oskPath.c_str(),
                                      NULL, NULL, SW_SHOWNORMAL);
          TSFLog("soft keyboard fallback OSK ret=%d", (int)(INT_PTR)h);
          if (reinterpret_cast<INT_PTR>(h) <= 32)
            ShellExecuteW(NULL, L"open", L"osk.exe", NULL, NULL, SW_SHOWNORMAL);
        }
      }).detach();
      break;
    }
    default:
      break;
  }
}

void HRimeTSF::_ShowLanguageBar(BOOL show) {
  if (!_pLangBarButton)
    return;
  if (_UseToolbar())
    show = FALSE;
  _pLangBarButton->Show(show);
}

void HRimeTSF::_EnableLanguageBar(BOOL enable) {
  if (!_pLangBarButton)
    return;
  _pLangBarButton->SetLangbarStatus(TF_LBI_STATUS_DISABLED, !enable);
}
