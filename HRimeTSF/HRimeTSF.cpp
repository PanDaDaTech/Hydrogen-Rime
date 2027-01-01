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
  static bool opened = false;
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
  }
  if (handle != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(handle, line, (DWORD)n, &written, NULL);
  }
  ReleaseSRWLockExclusive(&lock);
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
      TSFLog("hkl-watch tid=%lu hkl=0x%08I64x focus=%p first=%d",
             (unsigned long)p->tid, (unsigned long long)(uintptr_t)h, (void*)fw,
             first ? 1 : 0);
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

  return S_OK;

ExitError:
  TSFLog("activate-exit-error this=%p", (void*)this);
  Deactivate();
  return E_FAIL;
}

STDMETHODIMP HRimeTSF::OnSetThreadFocus() {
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
  std::wstring _ToggleImeOnOpenClose{};
  RegGetStringValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                    L"ToggleImeOnOpenClose", _ToggleImeOnOpenClose);
  _isToOpenClose = (_ToggleImeOnOpenClose == L"yes");
  if (InServerBackoff())
    return S_OK;
  if (!m_client.Echo()) {
    // Server unreachable: back off and try to bring one up, instead of
    // stalling this (UI) thread on every focus change.
    EnterServerBackoff(2);
    _EnsureServerRunning();
    return S_OK;
  }
  m_client.ProcessKeyEvent(0);
  hrime::ResponseParser parser(NULL, NULL, &_status, NULL, &_cand->style());
  bool ok = m_client.GetResponseData(std::ref(parser));
  if (ok)
    _UpdateLanguageBar(_status);
  return S_OK;
}
STDMETHODIMP HRimeTSF::OnKillThreadFocus() {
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
    _DeleteCandidateList();
    _ShowLanguageBar(FALSE);
  }
  return S_OK;
}

void HRimeTSF::_Reconnect() {
  m_client.Disconnect();
  m_client.Connect(NULL);
  m_client.StartSession();
  hrime::ResponseParser parser(NULL, NULL, &_status, NULL, &_cand->style());
  bool ok = m_client.GetResponseData(std::ref(parser));
  if (ok) {
    _UpdateLanguageBar(_status);
  }
}

static int CountServerProcess() {
  int count = 0;
  HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snap == INVALID_HANDLE_VALUE)
    return 0;
  PROCESSENTRY32 pe;
  pe.dwSize = sizeof(pe);
  if (Process32First(snap, &pe)) {
    do {
      if (_wcsicmp(pe.szExeFile, L"HRimeServer.exe") == 0)
        count++;
    } while (Process32Next(snap, &pe));
  }
  CloseHandle(snap);
  return count;
}

// Make sure a HRimeServer process exists, spawning one at most every few
// seconds. Performs no pipe I/O, so it is safe on any thread.
void HRimeTSF::_EnsureServerRunning() {
  static std::mutex spawn_mutex;
  static std::chrono::steady_clock::time_point last_attempt{};
  std::lock_guard<std::mutex> guard(spawn_mutex);
  auto now = std::chrono::steady_clock::now();
  if (last_attempt.time_since_epoch().count() != 0 &&
      now - last_attempt < std::chrono::seconds(5)) {
    return;
  }
  last_attempt = now;
  // A running-but-busy server cannot be helped by spawning another one
  // (the server is single-instance anyway).
  if (CountServerProcess() > 0)
    return;
  HANDLE hMutex = CreateMutex(NULL, TRUE, L"HRimeDeployerExclusiveMutex");
  bool deployer_running = (GetLastError() == ERROR_ALREADY_EXISTS);
  if (hMutex)
    CloseHandle(hMutex);
  if (deployer_running)
    return;
  std::wstring dir = _GetRootDir();
  std::thread th([dir]() {
    ShellExecuteW(NULL, L"open", (dir + L"\\start_service.bat").c_str(), NULL,
                  dir.c_str(), SW_HIDE);
  });
  th.detach();
}

bool HRimeTSF::_EnsureServerConnected() {
  if (InServerBackoff())
    return false;

  if (m_client.Echo())
    return true;
  _Reconnect();
  if (m_client.Echo())
    return true;

  // Server unreachable: back off briefly, then try to bring one up.
  EnterServerBackoff(2);
  _EnsureServerRunning();
  return false;
}
