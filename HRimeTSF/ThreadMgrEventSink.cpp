#include "stdafx.h"
#include "HRimeTSF.h"

STDMETHODIMP HRimeTSF::OnInitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnUninitDocumentMgr(ITfDocumentMgr* pDocMgr) {
  return S_OK;
}

static std::wstring ContextWndChain(ITfDocumentMgr* pDocMgr) {
  std::wstring chain;
  if (!pDocMgr)
    return chain;
  com_ptr<ITfContext> pContext;
  if (FAILED(pDocMgr->GetTop(&pContext)) || !pContext)
    return chain;
  com_ptr<ITfContextView> view;
  if (FAILED(pContext->GetActiveView(&view)) || !view)
    return chain;
  HWND wnd = NULL;
  if (FAILED(view->GetWnd(&wnd)) || !wnd)
    return chain;
  for (int depth = 0; wnd && depth < 8; ++depth) {
    wchar_t cls[128] = {0};
    ::GetClassNameW(wnd, cls, 128);
    if (!chain.empty())
      chain += L">";
    chain += cls;
    wnd = ::GetParent(wnd);
  }
  return chain;
}

STDMETHODIMP HRimeTSF::OnSetFocus(ITfDocumentMgr* pDocMgrFocus,
                                  ITfDocumentMgr* pDocMgrPrevFocus) {
  com_ptr<ITfContext> topCtx;
  ITfContext* topPtr = nullptr;
  if (pDocMgrFocus) {
    if (SUCCEEDED(pDocMgrFocus->GetTop(&topCtx)) && topCtx != nullptr)
      topPtr = topCtx.p;
  }
  const bool sameAsEditSession =
      (topPtr != nullptr && _pEditSessionContext != nullptr &&
       topPtr == _pEditSessionContext.p);
  const std::wstring chain = ContextWndChain(pDocMgrFocus);
  TSFLog("doc focus ctx=%p edit_ctx=%p same=%d comp=%d chain=%ls tid=%lu",
         (void*)topPtr, (void*)_pEditSessionContext.p,
         sameAsEditSession ? 1 : 0, _status.composing ? 1 : 0, chain.c_str(),
         (unsigned long)GetCurrentThreadId());

  _InitTextEditSink(pDocMgrFocus);

  com_ptr<ITfDocumentMgr> pCandidateListDocumentMgr;
  com_ptr<ITfContext> pTfContext = _GetUIContextDocument();
  if ((nullptr != pTfContext) &&
      SUCCEEDED(pTfContext->GetDocumentMgr(&pCandidateListDocumentMgr))) {
    if (pCandidateListDocumentMgr != pDocMgrFocus) {
      // 组合正在当前文档上下文上显示时，不因宿主临时 document 切换误隐藏候选窗。
      if (!sameAsEditSession)
        _HideUI();
    } else if (_status.composing) {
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
