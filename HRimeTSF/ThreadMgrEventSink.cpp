#include "stdafx.h"
#include "HRimeTSF.h"
#include <cwchar>

STDMETHODIMP HRimeTSF::OnInitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnUninitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  return S_OK;
}

// 只读诊断：打印 Win32 真实键盘焦点窗口的类名链、所在线程与键盘布局 HKL。
// 之前只看 ITfContextView::GetWnd 会拿到外层 CabinetWClass/DefView 或 NULL，
// 看不到搜索框真实焦点窗口；这里每 250ms 最多记一条，不影响打字。
static void LogWin32FocusDetail(ITfDocumentMgr* pDocMgrFocus) {
  static DWORD last_log = 0;
  DWORD now = GetTickCount();
  if (last_log != 0 && now - last_log < 250)
    return;
  last_log = now;

  HWND w = ::GetFocus();
  DWORD ftid = 0;
  if (w) {
    ftid = ::GetWindowThreadProcessId(w, nullptr);
  } else {
    GUITHREADINFO gti = {sizeof(gti)};
    if (::GetGUIThreadInfo(0, &gti) && gti.hwndFocus) {
      w = gti.hwndFocus;
      ftid = ::GetWindowThreadProcessId(w, nullptr);
    }
  }
  wchar_t chain[256] = {0};
  int depth = 0;
  for (HWND cur = w; cur && depth < 7; ++depth) {
    wchar_t cls[64] = {0};
    ::GetClassNameW(cur, cls, 64);
    if (depth)
      ::wcsncat_s(chain, 256, L">", _TRUNCATE);
    ::wcsncat_s(chain, 256, cls, _TRUNCATE);
    cur = ::GetParent(cur);
  }
  char chain8[300] = {0};
  ::WideCharToMultiByte(CP_UTF8, 0, chain, -1, chain8, (int)sizeof(chain8) - 1,
                        nullptr, nullptr);
  unsigned long long hklFocus = (unsigned long long)(::GetKeyboardLayout(ftid));
  unsigned long long hklSelf = (unsigned long long)(::GetKeyboardLayout(0));
  TSFLog("focus detail tdim=%p w=%p wt=%lu self=%lu hklF=0x%08I64x hkl0=0x%08I64x chain=%s",
         (void*)pDocMgrFocus, (void*)w, (unsigned long)ftid,
         (unsigned long)GetCurrentThreadId(), hklFocus, hklSelf, chain8);
}

STDMETHODIMP HRimeTSF::OnSetFocus(ITfDocumentMgr* pDocMgrFocus,
                                  ITfDocumentMgr* pDocMgrPrevFocus) {
  LogWin32FocusDetail(pDocMgrFocus);
  _InitTextEditSink(pDocMgrFocus);

  com_ptr<ITfDocumentMgr> pCandidateListDocumentMgr;
  com_ptr<ITfContext> pTfContext = _GetUIContextDocument();
  if ((nullptr != pTfContext) &&
      SUCCEEDED(pTfContext->GetDocumentMgr(&pCandidateListDocumentMgr))) {
    if (pCandidateListDocumentMgr != pDocMgrFocus) {
      _HideUI();
    } else {
      _ShowUI();
    }
  }

  return S_OK;
}

STDMETHODIMP HRimeTSF::OnPushContext(ITfContext* pContext) {
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnPopContext(ITfContext* pContext) {
  return S_OK;
}

BOOL HRimeTSF::_InitThreadMgrEventSink() {
  ITfSource* pSource;
  if (_pThreadMgr->QueryInterface(IID_ITfSource, (void**)&pSource) != S_OK)
    return FALSE;
  if (pSource->AdviseSink(IID_ITfThreadMgrEventSink,
                          (ITfThreadMgrEventSink*)this,
                          &_dwThreadMgrEventSinkCookie) != S_OK) {
    _dwThreadMgrEventSinkCookie = TF_INVALID_COOKIE;
    pSource->Release();
    return FALSE;
  }
  pSource->Release();
  return TRUE;
}

void HRimeTSF::_UninitThreadMgrEventSink() {
  ITfSource* pSource;
  if (_dwThreadMgrEventSinkCookie == TF_INVALID_COOKIE || !_pThreadMgr)
    return;
  if (SUCCEEDED(_pThreadMgr->QueryInterface(IID_ITfSource, (void**)&pSource))) {
    pSource->UnadviseSink(_dwThreadMgrEventSinkCookie);
    pSource->Release();
  }
  _dwThreadMgrEventSinkCookie = TF_INVALID_COOKIE;
}
