#include "stdafx.h"

#include <HRimeIPCData.h>
#include <chrono>
#include <mutex>
#include <thread>
#include <shellapi.h>
#include <tlhelp32.h>
#include "HRimeTSF.h"
#include "CandidateList.h"
#include "LanguageBar.h"
#include "Compartment.h"
#include "ResponseParser.h"
#include <cstdarg>
#include <cstdio>
#include <vector>

// 追加写 %TEMP%\hrime_tsf.log。
void TSFLog(const char* fmt, ...) {
  char msg[512];
  va_list args;
  va_start(args, fmt);
  vsnprintf(msg, sizeof(msg), fmt, args);
  va_end(args);
  SYSTEMTIME st;
  GetLocalTime(&st);
  char line[700];
  int n = snprintf(line, sizeof(line), "[%02u:%02u:%02u.%03u] [%lu] %s\r\n",
                   st.wHour, st.wMinute, st.wSecond, st.wMilliseconds,
                   (unsigned long)GetCurrentProcessId(), msg);
  if (n <= 0)
    return;
  if (n >= (int)sizeof(line))
    n = (int)sizeof(line) - 1;
  // 句柄常开复用。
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

// 服务不可达时的退避。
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

STDMETHODIMP HRimeTSF::Deactivate() {
  TSFLog("deactivate tid=%lu", (unsigned long)GetCurrentThreadId());
  _testDownValid = false;
  _lastUpValid = false;
  _ClearPendingResponses();
  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    _editSessionQueued = false;
    _sessionContext = nullptr;
  }
  _pEditSessionContext = nullptr;
  _status.composing = false;
  _pComposition = nullptr;
  _pCompositionContext = nullptr;

  m_client.EndSession();

  _InitTextEditSink(com_ptr<ITfDocumentMgr>());

  _UninitThreadMgrEventSink();

  _UninitKeyEventSink();
  _UninitPreservedKey();

  _UninitLanguageBar();

  _UninitCompartment();

  _UninitThreadFocusSink();

  _pThreadMgr = NULL;

  _tfClientId = TF_CLIENTID_NULL;

  _cand->DestroyAll();

  return S_OK;
}

STDMETHODIMP HRimeTSF::ActivateEx(ITfThreadMgr* pThreadMgr,
                                  TfClientId tfClientId,
                                  DWORD dwFlags) {
  {
    wchar_t mod[MAX_PATH] = {0};
    wchar_t exe[MAX_PATH] = {0};
    GetModuleFileNameW(g_hInst, mod, MAX_PATH);
    GetModuleFileNameW(NULL, exe, MAX_PATH);
    TSFLog("activate tsfdiag1 flags=%lu module=%ls exe=%ls",
           (unsigned long)dwFlags, mod, exe);
  }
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

  if (!_InitLanguageBar())
    goto ExitError;

  if (!_IsKeyboardOpen())
    _SetKeyboardOpen(TRUE);

  if (!_InitCompartment())
    goto ExitError;
  if (!_InitThreadFocusSink())
    goto ExitError;

  _EnsureServerConnected();

  return S_OK;

ExitError:
  Deactivate();
  return E_FAIL;
}

STDMETHODIMP HRimeTSF::OnSetThreadFocus() {
  std::wstring _ToggleImeOnOpenClose{};
  RegGetStringValue(HKEY_CURRENT_USER, L"Software\\Rime\\HRime",
                    L"ToggleImeOnOpenClose", _ToggleImeOnOpenClose);
  _isToOpenClose = (_ToggleImeOnOpenClose == L"yes");
  if (InServerBackoff())
    return S_OK;
  if (!m_client.Echo()) {
    _Reconnect();
    if (!m_client.Echo()) {
      EnterServerBackoff(2);
      _EnsureServerRunning();
      return S_OK;
    }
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
  if (_pThreadMgr == nullptr || _dwThreadFocusSinkCookie == TF_INVALID_COOKIE)
    return;
  if (FAILED(_pThreadMgr->QueryInterface(&pSource)))
    return;
  if (FAILED(pSource->UnadviseSink(_dwThreadFocusSinkCookie)))
    return;
  _dwThreadFocusSinkCookie = TF_INVALID_COOKIE;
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
  TSFLog("reconnect: response_ok=%d", ok ? 1 : 0);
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
  int servers = CountServerProcess();
  if (servers > 0) {
    TSFLog("ensure_server: %d HRimeServer process(es) exist but pipe unreachable; skip spawn",
           servers);
    return;
  }
  HANDLE hMutex = OpenMutexW(SYNCHRONIZE, FALSE, L"HRimeDeployerMutex");
  bool deployer_running = (hMutex != NULL);
  if (hMutex)
    CloseHandle(hMutex);
  if (deployer_running) {
    TSFLog("ensure_server: deployer running, skip spawn");
    return;
  }
  std::wstring dir = _GetRootDir();
  std::wstring exe = dir + L"\\HRimeServer.exe";
  TSFLog("ensure_server: spawning %ls", exe.c_str());
  std::thread th([exe, dir]() {
    std::vector<wchar_t> cmd(exe.begin(), exe.end());
    cmd.push_back(0);
    STARTUPINFOW si = {0};
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_HIDE;
    PROCESS_INFORMATION pi = {0};
    if (CreateProcessW(exe.c_str(), cmd.data(), NULL, NULL, FALSE, 0, NULL,
                       dir.c_str(), &si, &pi)) {
      CloseHandle(pi.hThread);
      CloseHandle(pi.hProcess);
    }
  });
  th.detach();
}

bool HRimeTSF::_EnsureServerConnected() {
  // 会话与管道都在就直接发按键，省掉每键一次 Echo 往返。
  if (m_client.IsSessionActive())
    return true;

  if (InServerBackoff())
    return false;

  if (m_client.IsConnected()) {
    m_client.StartSession();
    if (m_client.Echo())
      return true;
  }

  _Reconnect();
  if (m_client.Echo()) {
    TSFLog("ensure: connected after reconnect");
    return true;
  }

  TSFLog("ensure: unreachable after reconnect, backoff 1s");
  EnterServerBackoff(1);
  _EnsureServerRunning();
  return false;
}
