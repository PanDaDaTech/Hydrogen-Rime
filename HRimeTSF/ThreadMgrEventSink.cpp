#include "stdafx.h"
#include "HRimeTSF.h"

static void LogWin32FocusDetail(ITfDocumentMgr* pDocMgrFocus, const void* selfPtr) {
  static DWORD last_log = 0;
  DWORD now = GetTickCount();
  if (last_log != 0 && now - last_log < 200)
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
  TSFLog("focus this=%p tdim=%p w=%p wt=%lu self=%lu hklF=0x%08I64x chain=%s",
         selfPtr, (void*)pDocMgrFocus, (void*)w, (unsigned long)ftid,
         (unsigned long)GetCurrentThreadId(), hklFocus, chain8);
}

STDMETHODIMP HRimeTSF::OnInitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  TSFLog("init-doc this=%p dim=%p", (void*)this, (void*)pDocMgr);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnUninitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  TSFLog("uninit-doc this=%p dim=%p", (void*)this, (void*)pDocMgr);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnSetFocus(ITfDocumentMgr* pDocMgrFocus,
                                  ITfDocumentMgr* pDocMgrPrevFocus) {
  TSFLog("doc-focus this=%p cur=%p prev=%p", (void*)this,
         (void*)pDocMgrFocus, (void*)pDocMgrPrevFocus);
  LogWin32FocusDetail(pDocMgrFocus, (const void*)this);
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
  TSFLog("push-ctx this=%p ctx=%p", (void*)this, (void*)pContext);
  _LogInputState("push-ctx");
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnPopContext(ITfContext* pContext) {
  TSFLog("pop-ctx this=%p ctx=%p", (void*)this, (void*)pContext);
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
  if (_dwThreadMgrEventSinkCookie == TF_INVALID_COOKIE)
    return;
  if (SUCCEEDED(_pThreadMgr->QueryInterface(IID_ITfSource, (void**)&pSource))) {
    pSource->UnadviseSink(_dwThreadMgrEventSinkCookie);
    pSource->Release();
  }
  _dwThreadMgrEventSinkCookie = TF_INVALID_COOKIE;
}
