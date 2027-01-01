#include "stdafx.h"

#include <HRimeIPCData.h>
#include <chrono>
#include <mutex>
#include <thread>
#include <vector>
#include <shellapi.h>
#include <tlhelp32.h>
#include "Globals.h"
#include "HRimeTSF.h"
#include "CandidateList.h"
#include "LanguageBar.h"
#include "Compartment.h"
#include "ResponseParser.h"
#include <cstdarg>
#include <cstdio>

// 共享日志句柄的安全属性：低完整性标签 + Everyone / ALL APPLICATION PACKAGES
// 可写（AppContainer 受限令牌检查不包含 WD，必须显式给 AC），确保 UWP 搜索宿主
// （SearchApp 等）也能写入 C:\ProgramData\HRime。
#include <aclapi.h>
#pragma comment(lib, "advapi32.lib")
HANDLE OpenSharedTsfLog() {
  static PSECURITY_DESCRIPTOR s_sd = nullptr;
  static PACL s_dacl = nullptr;
  if (!s_sd) {
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorA(
            "D:(A;OICI;GA;;;WD)(A;OICI;GA;;;AC)(A;OICI;GA;;;SY)(A;OICI;GA;;;BA)"
            "S:(ML;;NW;;;LW)",
            1, &s_sd, nullptr)) {
      s_sd = nullptr;
    } else {
      BOOL present = FALSE, def = FALSE;
      if (!GetSecurityDescriptorDacl(s_sd, &present, &s_dacl, &def))
        s_dacl = nullptr;
    }
  }
  SECURITY_ATTRIBUTES sa = {sizeof(sa), s_sd, FALSE};
  const wchar_t* dir = L"C:\\ProgramData\\HRime";
  const wchar_t* file = L"C:\\ProgramData\\HRime\\hrime_tsf.log";
  CreateDirectoryW(dir, s_sd ? &sa : nullptr);
  // 目录或文件若已存在（旧版 ACL 只允许 WD），补齐 DACL 使 AC 可写。
  if (s_sd && s_dacl) {
    SetNamedSecurityInfoW(const_cast<LPWSTR>(dir), SE_FILE_OBJECT,
                          DACL_SECURITY_INFORMATION, nullptr, nullptr, s_dacl,
                          nullptr);
  }
  HANDLE h = CreateFileW(file, FILE_APPEND_DATA,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        s_sd ? &sa : nullptr, OPEN_ALWAYS,
                        FILE_ATTRIBUTE_NORMAL, NULL);
  if (h != INVALID_HANDLE_VALUE && s_sd && s_dacl) {
    SetNamedSecurityInfoW(const_cast<LPWSTR>(file), SE_FILE_OBJECT,
                          DACL_SECURITY_INFORMATION, nullptr, nullptr, s_dacl,
                          nullptr);
  }
  return h;
}

void TSFLog(const char* fmt, ...) {
  char msg[512];
  va_list args;
  va_start(args, fmt);
  vsnprintf(msg, sizeof(msg), fmt, args);
  va_end(args);
  SYSTEMTIME st;
  GetLocalTime(&st);
  char line[700];
  int n = snprintf(line, sizeof(line), "[%02u:%02u:%02u.%03u] [%lu:%lu] %s\r\n",
                   st.wHour, st.wMinute, st.wSecond, st.wMilliseconds,
                   (unsigned long)GetCurrentProcessId(),
                   (unsigned long)GetCurrentThreadId(), msg);
  if (n <= 0)
    return;
  if (n >= (int)sizeof(line))
    n = (int)sizeof(line) - 1;
  static SRWLOCK lock = SRWLOCK_INIT;
  static HANDLE handle = INVALID_HANDLE_VALUE;
  static HANDLE sharedHandle = INVALID_HANDLE_VALUE;
  static bool opened = false;
  static DWORD lastSharedTry = 0;
  AcquireSRWLockExclusive(&lock);
  if (!opened) {
    opened = true;
    wchar_t temp[MAX_PATH] = {0};
    if (GetEnvironmentVariableW(L"TEMP", temp, MAX_PATH) != 0) {
      wchar_t path[MAX_PATH] = {0};
      swprintf(path, MAX_PATH, L"%ls\\hrime_tsf.log", temp);
      handle = CreateFileW(path, FILE_APPEND_DATA,
                           FILE_SHARE_READ | FILE_SHARE_WRITE, NULL,
                           OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    }
    sharedHandle = OpenSharedTsfLog();
    lastSharedTry = GetTickCount();
  } else if (sharedHandle == INVALID_HANDLE_VALUE &&
             GetTickCount() - lastSharedTry > 2000) {
    lastSharedTry = GetTickCount();
    sharedHandle = OpenSharedTsfLog();
  }
  if (handle != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(handle, line, (DWORD)n, &written, NULL);
  }
  if (sharedHandle != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(sharedHandle, line, (DWORD)n, &written, NULL);
  }
  ReleaseSRWLockExclusive(&lock);
}

// 焦点窗口属主简述："pid/tid:exe"，按 pid 缓存 exe 名避免每次 OpenProcess。
std::string WindowOwnerBrief(HWND w) {
  if (!w)
    return std::string("0:0:-");
  DWORD pid = 0;
  DWORD tid = ::GetWindowThreadProcessId(w, &pid);
  std::string base = "?";
  bool cached = false;
  if (pid) {
    static std::mutex s_mu;
    static std::map<DWORD, std::string> s_cache;
    {
      std::lock_guard<std::mutex> lk(s_mu);
      auto it = s_cache.find(pid);
      if (it != s_cache.end()) {
        base = it->second;
        cached = true;
      }
    }
    if (!cached) {
      wchar_t path[MAX_PATH] = {0};
      if (pid == ::GetCurrentProcessId()) {
        GetModuleFileNameW(NULL, path, MAX_PATH);
      } else {
        HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
        if (h) {
          DWORD sz = MAX_PATH;
          QueryFullProcessImageNameW(h, 0, path, &sz);
          CloseHandle(h);
        }
      }
      if (path[0]) {
        const wchar_t* name = wcsrchr(path, L'\\');
        name = name ? name + 1 : path;
        char u8[128] = {0};
        WideCharToMultiByte(CP_UTF8, 0, name, -1, u8, sizeof(u8) - 1, nullptr,
                            nullptr);
        base = u8;
      }
      std::lock_guard<std::mutex> lk(s_mu);
      if (s_cache.size() > 256)
        s_cache.clear();
      s_cache[pid] = base;
    }
  }
  return std::to_string(pid) + "/" + std::to_string(tid) + ":" + base;
}


static void error_message(const WCHAR* msg) {
  static DWORD next_tick = 0;
  DWORD now = GetTickCount();
  if (now > next_tick) {
    next_tick = now + 10000;  // (ms)
    MessageBox(NULL, msg, get_hrime_ime_name().c_str(), MB_ICONERROR | MB_OK);
  }
}

// Shared back-off state. Every pipe I/O call is time-bounded (see
// PipeChannel), so a slow or hung HRimeServer can no longer freeze a UI
// thread; the back-off additionally keeps repeated key presses / focus
// changes from each paying the full timeout again while it is unreachable.
static std::mutex g_connect_mutex;
static std::chrono::steady_clock::time_point g_backoff_until{};

static bool InServerBackoff() {
  std::lock_guard<std::mutex> guard(g_connect_mutex);
  return g_backoff_until.time_since_epoch().count() != 0 &&
         std::chrono::steady_clock::now() < g_backoff_until;
}

static void EnterServerBackoff(int seconds) {
  std::lock_guard<std::mutex> guard(g_connect_mutex);
  g_backoff_until =
      std::chrono::steady_clock::now() + std::chrono::seconds(seconds);
}

HRimeTSF::HRimeTSF() {
  _cRef = 1;

  _dwThreadMgrEventSinkCookie = TF_INVALID_COOKIE;

  _dwTextEditSinkCookie = TF_INVALID_COOKIE;
  _dwTextLayoutSinkCookie = TF_INVALID_COOKIE;
  _dwThreadFocusSinkCookie = TF_INVALID_COOKIE;
  _fTestKeyDownPending = FALSE;
  _fTestKeyUpPending = FALSE;

  _fCUASWorkaroundTested = _fCUASWorkaroundEnabled = FALSE;

  _cand = new CCandidateList(this);

  DllAddRef();
}

HRimeTSF::~HRimeTSF() {
  DllRelease();
}

STDMETHODIMP HRimeTSF::QueryInterface(REFIID riid, void** ppvObject) {
  if (ppvObject == NULL)
    return E_INVALIDARG;

  *ppvObject = NULL;

  if (IsEqualIID(riid, IID_IUnknown) ||
      IsEqualIID(riid, IID_ITfTextInputProcessor))
    *ppvObject = (ITfTextInputProcessor*)this;
  else if (IsEqualIID(riid, IID_ITfTextInputProcessorEx))
    *ppvObject = (ITfTextInputProcessorEx*)this;
  else if (IsEqualIID(riid, IID_ITfThreadMgrEventSink))
    *ppvObject = (ITfThreadMgrEventSink*)this;
  else if (IsEqualIID(riid, IID_ITfTextEditSink))
    *ppvObject = (ITfTextEditSink*)this;
  else if (IsEqualIID(riid, IID_ITfTextLayoutSink))
    *ppvObject = (ITfTextLayoutSink*)this;
  else if (IsEqualIID(riid, IID_ITfKeyEventSink))
    *ppvObject = (ITfKeyEventSink*)this;
  else if (IsEqualIID(riid, IID_ITfCompositionSink))
    *ppvObject = (ITfCompositionSink*)this;
  else if (IsEqualIID(riid, IID_ITfEditSession))
    *ppvObject = (ITfEditSession*)this;
  else if (IsEqualIID(riid, IID_ITfThreadFocusSink))
    *ppvObject = (ITfThreadFocusSink*)this;
  else if (IsEqualIID(riid, IID_ITfDisplayAttributeProvider))
    *ppvObject = (ITfDisplayAttributeProvider*)this;

  if (*ppvObject) {
    AddRef();
    return S_OK;
  }
  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) HRimeTSF::AddRef() {
  return ++_cRef;
}

STDMETHODIMP_(ULONG) HRimeTSF::Release() {
  LONG cr = --_cRef;

  assert(_cRef >= 0);

  if (_cRef == 0)
    delete this;

  return cr;
}

STDMETHODIMP HRimeTSF::Activate(ITfThreadMgr* pThreadMgr,
                                TfClientId tfClientId) {
  return ActivateEx(pThreadMgr, tfClientId, 0U);
}

namespace {

struct HklWatchParam {
  DWORD tid;
  HANDLE stop;
};

DWORD WINAPI HklWatchProc(LPVOID lpParam) {
  HklWatchParam* p = static_cast<HklWatchParam*>(lpParam);
  HKL lastHkl = NULL;
  HWND lastFocus = NULL;
  bool first = true;
  for (;;) {
    if (WaitForSingleObject(p->stop, 150) != WAIT_TIMEOUT)
      break;
    HKL h = ::GetKeyboardLayout(p->tid);
    GUITHREADINFO gti = {sizeof(gti)};
    HWND fw = NULL;
    if (::GetGUIThreadInfo(p->tid, &gti))
      fw = gti.hwndFocus;
    if (first || h != lastHkl || fw != lastFocus) {
      std::string owner = WindowOwnerBrief(fw);
      TSFLog("hkl-watch tid=%lu hkl=0x%08I64x focus=%p first=%d owner=%s",
             (unsigned long)p->tid, (unsigned long long)(uintptr_t)h, (void*)fw,
             first ? 1 : 0, owner.c_str());
      lastHkl = h;
      lastFocus = fw;
      first = false;
    }
  }
  delete p;
  return 0;
}

struct HklWatchEntry {
  DWORD tid;
  HANDLE stop;
  HANDLE thread;
};

std::mutex g_hklWatchMutex;
std::vector<HklWatchEntry> g_hklWatchList;

void StartHklWatch(DWORD tid) {
  std::lock_guard<std::mutex> lk(g_hklWatchMutex);
  for (const auto& e : g_hklWatchList) {
    if (e.tid == tid)
      return;
  }
  HANDLE stop = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (!stop)
    return;
  HklWatchParam* p = new HklWatchParam{tid, stop};
  HANDLE th = CreateThread(NULL, 0, HklWatchProc, p, 0, NULL);
  if (!th) {
    delete p;
    CloseHandle(stop);
    return;
  }
  g_hklWatchList.push_back(HklWatchEntry{tid, stop, th});
}

void StopHklWatch(DWORD tid) {
  HANDLE stop = NULL, th = NULL;
  {
    std::lock_guard<std::mutex> lk(g_hklWatchMutex);
    for (auto it = g_hklWatchList.begin(); it != g_hklWatchList.end(); ++it) {
      if (it->tid == tid) {
        stop = it->stop;
        th = it->thread;
        g_hklWatchList.erase(it);
        break;
      }
    }
  }
  if (stop)
    SetEvent(stop);
  if (th) {
    if (GetCurrentThreadId() != tid)
      WaitForSingleObject(th, 2000);
    CloseHandle(th);
  }
  if (stop)
    CloseHandle(stop);
}

int ReadCompVal(IUnknown* obj, const GUID& guid) {
  if (!obj)
    return -1;
  ITfCompartmentMgr* cm = nullptr;
  if (FAILED(obj->QueryInterface(__uuidof(ITfCompartmentMgr),
                                 reinterpret_cast<void**>(&cm))) || !cm)
    return -1;
  ITfCompartment* comp = nullptr;
  int val = -1;
  if (SUCCEEDED(cm->GetCompartment(guid, &comp)) && comp) {
    VARIANT var;
    var.vt = VT_EMPTY;
    var.lVal = 0;
    if (SUCCEEDED(comp->GetValue(&var)) && var.vt == VT_I4)
      val = (int)var.lVal;
    comp->Release();
  }
  cm->Release();
  return val;
}

}  // namespace

void HRimeTSF::_LogInputState(const char* tag) {
  com_ptr<ITfDocumentMgr> dim;
  com_ptr<ITfContext> topCtx;
  if (_pThreadMgr) {
    _pThreadMgr->GetFocus(&dim);
    if (dim)
      dim->GetTop(&topCtx);
  }
  int tDis = ReadCompVal((IUnknown*)_pThreadMgr, GUID_COMPARTMENT_KEYBOARD_DISABLED);
  int tEmpty = ReadCompVal((IUnknown*)_pThreadMgr, GUID_COMPARTMENT_EMPTYCONTEXT);
  int tOpen = ReadCompVal((IUnknown*)_pThreadMgr, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE);
  int cDis = ReadCompVal((IUnknown*)topCtx.p, GUID_COMPARTMENT_KEYBOARD_DISABLED);
  int cEmpty = ReadCompVal((IUnknown*)topCtx.p, GUID_COMPARTMENT_EMPTYCONTEXT);
  int cOpen = ReadCompVal((IUnknown*)topCtx.p, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE);

  HRESULT hrFg = E_FAIL;
  CLSID fgClsid = {};
  if (_pThreadMgr) {
    com_ptr<ITfKeystrokeMgr> ks;
    if (SUCCEEDED(_pThreadMgr->QueryInterface(__uuidof(ITfKeystrokeMgr),
                                              reinterpret_cast<void**>(&ks))) && ks)
      hrFg = ks->GetForeground(&fgClsid);
  }

  HRESULT hrProf = E_FAIL;
  TF_INPUTPROCESSORPROFILE prof = {};
  {
    CComPtr<ITfInputProcessorProfileMgr> pm;
    if (SUCCEEDED(pm.CoCreateInstance(CLSID_TF_InputProcessorProfiles, NULL,
                                      CLSCTX_ALL))) {
      hrProf = pm->GetActiveProfile(GUID_TFCAT_TIP_KEYBOARD, &prof);
    }
  }
  bool ours = (hrProf == S_OK) &&
              IsEqualGUID(prof.clsid, c_clsidTextService) &&
              IsEqualGUID(prof.guidProfile, c_guidProfile);
  TSFLog(
      "input-state %s this=%p my_client=%lu fg_hr=0x%08x fg_clsid=%08x-%04x-%04x "
      "fg_ours=%d dim=%p topctx=%p prof_hr=0x%08x prof_ours=%d clsid=%08x pguid=%08x lang=%04x "
      "tDis=%d tEmp=%d tOpen=%d cDis=%d cEmp=%d cOpen=%d",
      tag, (void*)this, (unsigned long)_tfClientId, (unsigned)hrFg,
      (unsigned)fgClsid.Data1, (unsigned)fgClsid.Data2, (unsigned)fgClsid.Data3,
      IsEqualGUID(fgClsid, c_clsidTextService) ? 1 : 0, (void*)dim.p, (void*)topCtx.p, (unsigned)hrProf,
      ours ? 1 : 0, (unsigned)prof.clsid.Data1, (unsigned)prof.guidProfile.Data1,
      (unsigned)prof.langid, tDis, tEmpty, tOpen, cDis, cEmpty, cOpen);
}

STDMETHODIMP HRimeTSF::Deactivate() {
  TSFLog("deactivate this=%p tm=%p", (void*)this, (void*)_pThreadMgr);
  StopHklWatch(GetCurrentThreadId());
  m_client.EndSession();

  _InitTextEditSink(com_ptr<ITfDocumentMgr>());

  _UninitThreadMgrEventSink();

  _UninitKeyEventSink();
  _UninitPreservedKey();

  _DestroyToolbar();
  _UninitLanguageBar();

  _UninitCompartment();

  _UninitThreadMgrEventSink();

  _pThreadMgr = NULL;

  _tfClientId = TF_CLIENTID_NULL;

  _cand->DestroyAll();

  return S_OK;
}

STDMETHODIMP HRimeTSF::ActivateEx(ITfThreadMgr* pThreadMgr,
                                  TfClientId tfClientId,
                                  DWORD dwFlags) {
  wchar_t exe[MAX_PATH] = {0};
  GetModuleFileNameW(NULL, exe, MAX_PATH);
  char exe8[260] = {0};
  WideCharToMultiByte(CP_UTF8, 0, exe, -1, exe8, 259, nullptr, nullptr);
  TSFLog("activate this=%p tm=%p client=%lu flags=%lu exe=%s",
         (void*)this, (void*)pThreadMgr, (unsigned long)tfClientId,
         (unsigned long)dwFlags, exe8);
  LoadHRimeLogLevelFromRegistry();
  com_ptr<ITfDocumentMgr> pDocMgrFocus;
  _activateFlags = dwFlags;

  _pThreadMgr = pThreadMgr;
  _tfClientId = tfClientId;

  if (!_InitThreadMgrEventSink())
    goto ExitError;

  if ((_pThreadMgr->GetFocus(&pDocMgrFocus) == S_OK) &&
      (pDocMgrFocus != NULL)) {
    _InitTextEditSink(pDocMgrFocus);
  }

  if (!_InitKeyEventSink())
    goto ExitError;

  // if (!_InitDisplayAttributeGuidAtom())
  //	goto ExitError;
  //	some app might init failed because it not provide DisplayAttributeInfo,
  // like some opengl stuff
  _InitDisplayAttributeGuidAtom();

  if (!_InitPreservedKey())
    goto ExitError;

  if (!_InitLanguageBar()) {
    TSFLog("activate-fail step=LanguageBar");
    goto ExitError;
  }

  if (!_IsKeyboardOpen())
    _SetKeyboardOpen(TRUE);

  if (!_InitCompartment()) {
    TSFLog("activate-fail step=Compartment");
    goto ExitError;
  }
  if (!_InitThreadFocusSink()) {
    TSFLog("activate-fail step=ThreadFocusSink");
    goto ExitError;
  }

  {
    com_ptr<ITfDocumentMgr> dim;
    HRESULT hrf = _pThreadMgr->GetFocus(&dim);
    TSFLog("activate-ok this=%p tmfocus_hr=0x%08x tmfocus=%p", (void*)this,
           (unsigned)hrf, (void*)dim.p);
  }
  StartHklWatch(GetCurrentThreadId());
  _LogInputState("activate");

  _EnsureServerConnected();
  _toolbar_focus = true;
  _SyncToolbar();

  return S_OK;

ExitError:
  TSFLog("activate-exit-error this=%p", (void*)this);
  Deactivate();
  return E_FAIL;
}

STDMETHODIMP HRimeTSF::OnSetThreadFocus() {
  DWORD _tfStartTick = GetTickCount();
  {
    com_ptr<ITfDocumentMgr> dim;
    HRESULT hrf = _pThreadMgr ? _pThreadMgr->GetFocus(&dim) : E_FAIL;
    HKL hkl = ::GetKeyboardLayout(0);
    wchar_t klid[16] = {0};
    ::GetKeyboardLayoutNameW(klid);
    char klid8[16] = {0};
    ::WideCharToMultiByte(CP_UTF8, 0, klid, -1, klid8, 15, nullptr, nullptr);
    wchar_t imefile[64] = {0};
    DWORD imefile_len = ::ImmGetIMEFileNameW(hkl, imefile, 64);
    HWND fw = ::GetFocus();
    HIMC himc = fw ? ::ImmGetContext(fw) : nullptr;
    BOOL open_st = himc ? ::ImmGetOpenStatus(himc) : FALSE;
    TSFLog("thread-focus this=%p tmfocus_hr=0x%08x tmfocus=%p hkl=0x%08I64x klid=%s imefile_len=%lu himc=%p open=%d",
           (void*)this, (unsigned)hrf, (void*)dim.p,
           (unsigned long long)hkl, klid8, (unsigned long)imefile_len,
           (void*)himc, (int)open_st);
  }
  _LogInputState("tmfocus");
  _toolbar_focus = true;
  _SyncToolbar();
  std::wstring _ToggleImeOnOpenClose{};
  RegGetStringValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                    L"ToggleImeOnOpenClose", _ToggleImeOnOpenClose);
  _isToOpenClose = (_ToggleImeOnOpenClose == L"yes");
  if (InServerBackoff()) {
    TSFLog("tmfocus-skip reason=backoff this=%p", (void*)this);
    return S_OK;
  }
  if (!m_client.Echo()) {
    // Server unreachable: back off and try to bring one up, instead of
    // stalling this (UI) thread on every focus change.
    TSFLog("tmfocus-echo-fail this=%p pipe=%d", (void*)this,
           (int)m_client.IsConnected());
    EnterServerBackoff(1);
    _EnsureServerRunning();
    return S_OK;
  }
  m_client.ProcessKeyEvent(0);
  hrime::ResponseParser parser(NULL, NULL, &_status, NULL, &_cand->style());
  bool ok = m_client.GetResponseData(std::ref(parser));
  if (ok)
    _UpdateLanguageBar(_status);
  DWORD _tfCost = GetTickCount() - _tfStartTick;
  if (_tfCost > 100)
    TSFLog("tmfocus-slow this=%p ms=%lu", (void*)this, (unsigned long)_tfCost);
  return S_OK;
}
STDMETHODIMP HRimeTSF::OnKillThreadFocus() {
  TSFLog("kill-thread-focus this=%p", (void*)this);
  _toolbar_focus = false;
  if (_toolbar)
    _toolbar->Hide();
  _AbortComposition();
  return S_OK;
}
BOOL HRimeTSF::_InitThreadFocusSink() {
  com_ptr<ITfSource> pSource;
  if (FAILED(_pThreadMgr->QueryInterface(&pSource)))
    return FALSE;
  if (FAILED(pSource->AdviseSink(IID_ITfThreadFocusSink,
                                 (ITfThreadFocusSink*)this,
                                 &_dwThreadFocusSinkCookie)))
    return FALSE;
  return TRUE;
}
void HRimeTSF::_UninitThreadFocusSink() {
  com_ptr<ITfSource> pSource;
  if (FAILED(_pThreadMgr->QueryInterface(&pSource)))
    return;
  if (FAILED(pSource->UnadviseSink(_dwThreadFocusSinkCookie)))
    return;
}

STDMETHODIMP HRimeTSF::OnActivated(REFCLSID clsid,
                                   REFGUID guidProfile,
                                   BOOL isActivated) {
  if (!IsEqualCLSID(clsid, c_clsidTextService)) {
    return S_OK;
  }

  if (isActivated) {
    _ShowLanguageBar(TRUE);
    _UpdateLanguageBar(_status);
  } else {
    if (_toolbar)
      _toolbar->Hide();
    _DeleteCandidateList();
    _ShowLanguageBar(FALSE);
  }
  return S_OK;
}

void HRimeTSF::_Reconnect() {
  // 只关本地管道句柄，不先向卡死/繁忙管道发 EndSession（否则又白等一次 IO 超时）。
  m_client.DisconnectPipe();
  bool conn = m_client.Connect(NULL);
  m_client.StartSession();
  hrime::ResponseParser parser(NULL, NULL, &_status, NULL, &_cand->style());
  bool ok = m_client.GetResponseData(std::ref(parser));
  TSFLog("reconnect this=%p conn=%d ok=%d pipe=%d sess=%d gle=%lu", (void*)this,
         conn ? 1 : 0, ok ? 1 : 0, (int)m_client.IsConnected(),
         (int)m_client.IsSessionActive(), (unsigned long)m_client.LastConnectError());
  if (ok) {
    _UpdateLanguageBar(_status);
  }
}

// Make sure a HRimeServer process listening on THIS user's pipe exists, spawning
// one at most every few seconds. Performs no blocking pipe I/O on the caller
// thread, so it is safe on any thread.
void HRimeTSF::_EnsureServerRunning() {
  // AppContainer / UWP 进程（如 SearchApp.exe）绝不能拉起服务端：子进程会继承
  // AppContainer 令牌，变成另一个隔离的沙箱服务，连不上正常桌面会话。
  {
    static int s_is_ac = -1;
    if (s_is_ac < 0) {
      HANDLE tok = NULL;
      DWORD isAc = 0, cb = sizeof(isAc);
      if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)) {
        if (GetTokenInformation(tok, TokenIsAppContainer, &isAc, cb, &cb))
          s_is_ac = (int)isAc;
        else
          s_is_ac = 0;
        CloseHandle(tok);
      } else {
        s_is_ac = 0;
      }
    }
    if (s_is_ac == 1)
      return;
  }
  static std::mutex spawn_mutex;
  static std::chrono::steady_clock::time_point last_attempt{};
  std::lock_guard<std::mutex> guard(spawn_mutex);
  auto now = std::chrono::steady_clock::now();
  if (last_attempt.time_since_epoch().count() != 0 &&
      now - last_attempt < std::chrono::seconds(5)) {
    return;
  }
  last_attempt = now;
  // 只按「当前用户命名空间下是否有管道在监听」判断，而不是数全系统进程数：
  // 在 WinPE 或多用户/跨会话场景下，可能已有其它用户（如 Administrator）的
  // HRimeServer.exe 在跑，但 SYSTEM 的命名管道 \.\pipe\SYSTEM\HRimeNamedPipe
  // 并没有监听者。若管道存在（含暂时繁忙）就不重复拉起，避免把在线服务挤掉。
  const std::wstring pipe_path = hrime::GetPipeName();
  HANDLE probe = CreateFileW(pipe_path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, NULL,
                             OPEN_EXISTING, 0, NULL);
  if (probe != INVALID_HANDLE_VALUE) {
    CloseHandle(probe);
    return;
  }
  if (GetLastError() != ERROR_FILE_NOT_FOUND)
    return;
  HANDLE hMutex = CreateMutex(NULL, TRUE, L"HRimeDeployerExclusiveMutex");
  bool deployer_running = (GetLastError() == ERROR_ALREADY_EXISTS);
  if (hMutex)
    CloseHandle(hMutex);
  if (deployer_running)
    return;
  std::wstring dir = _GetRootDir();
  std::wstring exe = dir.empty() ? L"" : dir + L"\\HRimeServer.exe";
  if (exe.empty() || GetFileAttributesW(exe.c_str()) == INVALID_FILE_ATTRIBUTES) {
    TSFLog("ensure-spawn skip: HRimeServer.exe missing in dir=%ls gle=%lu", dir.c_str(),
           (unsigned long)GetLastError());
    return;
  }
  TSFLog("ensure-spawn launching %ls pipe=%ls", exe.c_str(), pipe_path.c_str());
  std::thread th([exe, dir]() {
    // 直接以当前宿主进程的用户令牌拉起 HRimeServer.exe：不再经过不存在的
    // start_service.bat，也不依赖 PE 下常缺 explorer 的 ShellExecute/.bat 关联。
    // 服务端自己会按需降权（仅限同用户）并绑定当前用户名的管道。
    std::wstring cmd = L"\"" + exe + L"\"";
    STARTUPINFOW si = {0};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi = {0};
    BOOL ok = CreateProcessW(NULL, cmd.data(), NULL, NULL, FALSE,
                             CREATE_UNICODE_ENVIRONMENT, NULL, dir.c_str(), &si, &pi);
    DWORD gle = ok ? 0 : GetLastError();
    if (ok) {
      CloseHandle(pi.hThread);
      CloseHandle(pi.hProcess);
    }
    TSFLog("ensure-spawn result ok=%d pid=%lu gle=%lu", (int)ok,
           ok ? (unsigned long)pi.dwProcessId : 0UL, (unsigned long)gle);
  });
  th.detach();
}

bool HRimeTSF::_EnsureServerConnected() {
  if (InServerBackoff())
    return false;

  if (m_client.Echo())
    return true;
  TSFLog("ensure-echo-fail this=%p pipe=%d sess=%d gle=%lu", (void*)this,
         (int)m_client.IsConnected(), (int)m_client.IsSessionActive(),
         (unsigned long)m_client.LastConnectError());
  _Reconnect();
  if (m_client.Echo())
    return true;

  // Server unreachable: back off briefly, then try to bring one up.
  EnterServerBackoff(1);
  _EnsureServerRunning();
  return false;
}
