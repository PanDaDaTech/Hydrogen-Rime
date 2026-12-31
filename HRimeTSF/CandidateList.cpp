#include "stdafx.h"

#include "HRimeTSF.h"
#include "CandidateList.h"
#include <KeyEvent.h>
#include <math.h>

using namespace std;
using namespace hrime;

CCandidateList::CCandidateList(com_ptr<HRimeTSF> pTextService)
    : _ui(make_unique<UI>()), _tsf(pTextService), _pbShow(TRUE) {
  _cRef = 1;
}

CCandidateList::~CCandidateList() {}

STDMETHODIMP CCandidateList::QueryInterface(REFIID riid, void** ppvObj) {
  if (ppvObj == nullptr) {
    return E_INVALIDARG;
  }

  *ppvObj = nullptr;
  auto pBehavior = static_cast<ITfCandidateListUIElementBehavior*>(this);
  if (IsEqualIID(riid, IID_IUnknown)) {
    *ppvObj = static_cast<IUnknown*>(pBehavior);
  } else if (IsEqualIID(riid, IID_ITfUIElement)) {
    *ppvObj = static_cast<ITfUIElement*>(pBehavior);
  } else if (IsEqualIID(riid, IID_ITfCandidateListUIElement)) {
    *ppvObj = static_cast<ITfCandidateListUIElement*>(pBehavior);
  } else if (IsEqualIID(riid, IID_ITfCandidateListUIElementBehavior)) {
    *ppvObj = pBehavior;
  } else if (IsEqualIID(riid,
                        __uuidof(ITfIntegratableCandidateListUIElement))) {
    *ppvObj = static_cast<ITfIntegratableCandidateListUIElement*>(this);
  }

  if (*ppvObj) {
    AddRef();
    return S_OK;
  }

  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) CCandidateList::AddRef(void) {
  return ++_cRef;
}

STDMETHODIMP_(ULONG) CCandidateList::Release(void) {
  LONG cr = --_cRef;

  assert(_cRef >= 0);

  if (_cRef == 0) {
    delete this;
  }

  return cr;
}

STDMETHODIMP CCandidateList::GetDescription(BSTR* pbstr) {
  if (!pbstr)
    return E_INVALIDARG;
  *pbstr = SysAllocString(L"Candidate List");
  return *pbstr ? S_OK : E_OUTOFMEMORY;
}

STDMETHODIMP CCandidateList::GetGUID(GUID* pguid) {
  if (!pguid)
    return E_INVALIDARG;
  /// 36c3c795-7159-45aa-ab12-30229a51dbd3
  *pguid = {0x36c3c795,
            0x7159,
            0x45aa,
            {0xab, 0x12, 0x30, 0x22, 0x9a, 0x51, 0xdb, 0xd3}};
  return S_OK;
}

STDMETHODIMP CCandidateList::Show(BOOL showCandidateWindow) {
  if (showCandidateWindow)
    _ui->Show();
  else
    _ui->Hide();
  return S_OK;
}

STDMETHODIMP CCandidateList::IsShown(BOOL* pIsShow) {
  *pIsShow = _ui->IsShown();
  return S_OK;
}

STDMETHODIMP CCandidateList::GetUpdatedFlags(DWORD* pdwFlags) {
  if (!pdwFlags)
    return E_INVALIDARG;

  *pdwFlags = TF_CLUIE_DOCUMENTMGR | TF_CLUIE_COUNT | TF_CLUIE_SELECTION |
              TF_CLUIE_STRING | TF_CLUIE_CURRENTPAGE;
  return S_OK;
}

STDMETHODIMP CCandidateList::GetDocumentMgr(ITfDocumentMgr** ppdim) {
  *ppdim = nullptr;
  auto pThreadMgr = _tsf->_GetThreadMgr();
  if (pThreadMgr == nullptr) {
    return E_FAIL;
  }
  if (FAILED(pThreadMgr->GetFocus(ppdim)) || (*ppdim == nullptr)) {
    return E_FAIL;
  }
  return S_OK;
}

STDMETHODIMP CCandidateList::GetCount(UINT* pCandidateCount) {
  *pCandidateCount = static_cast<UINT>(_ui->ctx().cinfo.candies.size());
  return S_OK;
}

STDMETHODIMP CCandidateList::GetSelection(UINT* pSelectedCandidateIndex) {
  *pSelectedCandidateIndex = _ui->ctx().cinfo.highlighted;
  return S_OK;
}

STDMETHODIMP CCandidateList::GetString(UINT uIndex, BSTR* pbstr) {
  if (!pbstr)
    return E_INVALIDARG;
  *pbstr = nullptr;
  auto& cinfo = _ui->ctx().cinfo;
  if (uIndex >= cinfo.candies.size())
    return E_INVALIDARG;

  auto& str = cinfo.candies[uIndex].str;
  *pbstr = SysAllocStringLen(str.c_str(), static_cast<UINT>(str.size()));
  return *pbstr ? S_OK : E_OUTOFMEMORY;
}

STDMETHODIMP CCandidateList::GetPageIndex(UINT* pIndex,
                                          UINT uSize,
                                          UINT* puPageCnt) {
  if (!puPageCnt)
    return E_INVALIDARG;
  *puPageCnt = 1;
  if (pIndex) {
    if (uSize < *puPageCnt) {
      return E_INVALIDARG;
    }
    *pIndex = 0;
  }
  return S_OK;
}

STDMETHODIMP CCandidateList::SetPageIndex(UINT* pIndex, UINT uPageCnt) {
  if (!pIndex)
    return E_INVALIDARG;
  return S_OK;
}

STDMETHODIMP CCandidateList::GetCurrentPage(UINT* puPage) {
  if (!puPage)
    return E_INVALIDARG;
  *puPage = static_cast<UINT>(_ui->ctx().cinfo.currentPage);
  return S_OK;
}

STDMETHODIMP CCandidateList::SetSelection(UINT nIndex) {
  if (nIndex >= _ui->ctx().cinfo.candies.size())
    return E_INVALIDARG;
  _tsf->_HandleMouseHoverEvent(nIndex);
  return S_OK;
}

STDMETHODIMP CCandidateList::Finalize(void) {
  Destroy();
  return S_OK;
}

STDMETHODIMP CCandidateList::Abort(void) {
  _tsf->_AbortComposition(true);
  Destroy();
  return S_OK;
}

STDMETHODIMP CCandidateList::SetIntegrationStyle(GUID guidIntegrationStyle) {
  return S_OK;
}

STDMETHODIMP CCandidateList::GetSelectionStyle(
    TfIntegratableCandidateListSelectionStyle* ptfSelectionStyle) {
  *ptfSelectionStyle = _selectionStyle;
  return S_OK;
}

STDMETHODIMP CCandidateList::OnKeyDown(WPARAM /*wParam*/,
                                       LPARAM /*lParam*/,
                                       BOOL* pIsEaten) {
  // 按键统一交给 ITfKeyEventSink 处理，这里绝不吞键。
  if (pIsEaten)
    *pIsEaten = FALSE;
  return S_OK;
}

STDMETHODIMP CCandidateList::ShowCandidateNumbers(BOOL* pIsShow) {
  *pIsShow = TRUE;
  return S_OK;
}

STDMETHODIMP CCandidateList::FinalizeExactCompositionString() {
  _tsf->_AbortComposition(false);
  return E_NOTIMPL;
}

void CCandidateList::UpdateUI(const Context& ctx, const Status& status) {
  _ui->style().client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
  _ui->Update(ctx, status);

  // 非内联预编辑只有在组合中且确有拼音时才允许无候选先弹窗，避免弹出
  // cands=0 preedit=0 的空白小框。
  const bool hasNonInlinePreedit =
      status.composing && !ctx.preedit.str.empty() &&
      !_ui->style().inline_preedit;
  const bool hasContent = !ctx.cinfo.candies.empty() ||
                          !ctx.aux.str.empty() || hasNonInlinePreedit;
  Show(status.composing && _pbShow && hasContent ? TRUE : FALSE);
}

void CCandidateList::UpdateStyle(const UIStyle& sty) {
  _ui->style() = sty;
  _ui->style().client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
}

void CCandidateList::UpdateInputPosition(RECT const& rc) {
  _ui->UpdateInputPosition(rc);
}

void CCandidateList::Destroy() {
  // EndUI();
  Show(FALSE);
  _DisposeUIWindow();
}

void CCandidateList::DestroyAll() {
  // EndUI();
  Show(FALSE);
  _DisposeUIWindowAll();
}
UIStyle& CCandidateList::style() {
  return _ui->style();
}

HWND CCandidateList::_GetActiveWnd() {
  com_ptr<ITfDocumentMgr> pDocumentMgr;
  com_ptr<ITfContext> pContext;
  com_ptr<ITfContextView> pContextView;
  com_ptr<ITfThreadMgr> pThreadMgr = _tsf->_GetThreadMgr();

  HWND w = NULL;

  // Reset current context
  _pContextDocument = nullptr;

  if (pThreadMgr != nullptr && SUCCEEDED(pThreadMgr->GetFocus(&pDocumentMgr)) &&
      SUCCEEDED(pDocumentMgr->GetTop(&pContext)) &&
      SUCCEEDED(pContext->GetActiveView(&pContextView))) {
    // Set current context
    _pContextDocument = pContext;
    pContextView->GetWnd(&w);
  }

  if (w == NULL)
    w = ::GetFocus();
  if (w == NULL)
    w = ::GetForegroundWindow();
  return w;
}

void CCandidateList::StartUI() {
  if (_uiStarted)
    return;

  if (!_ui->uiCallback())
    _ui->SetUICallBack([this](size_t* const sel, size_t* const hov,
                              bool* const next, bool* const scroll_next) {
      _tsf->HandleUICallback(sel, hov, next, scroll_next);
    });
  // 自绘候选窗不经 ITfUIElementMgr 注册：避免宿主候选列表集成回调
  // Abort/Finalize 清掉 Rime 组合，或与自绘窗抢焦点。按键统一走 KeyEventSink。
  _pbShow = TRUE;
  _ui->style().client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
  _MakeUIWindow();
  _uiStarted = true;
}

void CCandidateList::EndUI() {
  if (!_uiStarted)
    return;
  _uiStarted = false;
  Show(FALSE);
}

com_ptr<ITfContext> CCandidateList::GetContextDocument() {
  return _pContextDocument;
}

void CCandidateList::_DisposeUIWindow() {
  if (_ui == nullptr) {
    return;
  }

  _ui->Destroy();
}

void CCandidateList::_DisposeUIWindowAll() {
  if (_ui == nullptr) {
    return;
  }

  // call _ui->Destroy(true) to clean resources
  _ui->Destroy(true);
}

void CCandidateList::_MakeUIWindow() {
  HWND p = _GetActiveWnd();
  _ui->Create(p);
}

void HRimeTSF::_UpdateUI(const Context& ctx, const Status& status) {
  _cand->UpdateUI(ctx, status);
}

void HRimeTSF::_StartUI() {
  _cand->StartUI();
}

void HRimeTSF::_EndUI() {
  _cand->EndUI();
}

void HRimeTSF::_ShowUI() {
  _cand->Show(TRUE);
}

void HRimeTSF::_HideUI() {
  _cand->Show(FALSE);
}

com_ptr<ITfContext> HRimeTSF::_GetUIContextDocument() {
  return _cand->GetContextDocument();
}

void HRimeTSF::_DeleteCandidateList() {
  _cand->Destroy();
}

void HRimeTSF::_SelectCandidateOnCurrentPage(size_t index) {
  m_client.SelectCandidateOnCurrentPage(index);
  if (_CaptureResponse(nullptr))
    _UpdateComposition(_pEditSessionContext);
}

void HRimeTSF::_HandleMousePageEvent(bool* const nextPage,
                                     bool* const scrollNextPage) {
  // from scrolling event
  if (scrollNextPage) {
    if (_cand->style().paging_on_scroll)
      m_client.ChangePage(!(*scrollNextPage));
    else {
      UINT current_select = 0, cand_count = 0;
      _cand->GetSelection(&current_select);
      _cand->GetCount(&cand_count);
      bool is_reposition = _cand->GetIsReposition();
      int offset = *scrollNextPage ? 1 : -1;
      offset = offset * (is_reposition ? -1 : 1);
      int index = (int)current_select + offset;
      if (index >= 0 && index < (int)cand_count)
        m_client.HighlightCandidateOnCurrentPage((size_t)index);
      else {
        KeyEvent ke{0, 0};
        ke.keycode = (index < 0) ? ibus::Up : ibus::Down;
        m_client.ProcessKeyEvent(ke);
      }
    }
  } else if (nextPage) {  // from click event
    m_client.ChangePage(!(*nextPage));
  }
  if (_CaptureResponse(nullptr))
    _UpdateComposition(_pEditSessionContext);
}

void HRimeTSF::_HandleMouseHoverEvent(const size_t index) {
  UINT current_select = 0;
  _cand->GetSelection(&current_select);

  if (index != current_select) {
    m_client.HighlightCandidateOnCurrentPage(index);
    if (_CaptureResponse(nullptr))
      _UpdateComposition(_pEditSessionContext);
  }
}

void HRimeTSF::HandleUICallback(size_t* const sel,
                                size_t* const hov,
                                bool* const next,
                                bool* const scroll_next) {
  if (sel)
    _SelectCandidateOnCurrentPage(*sel);
  else if (hov)
    _HandleMouseHoverEvent(*hov);
  else if (next || scroll_next)
    _HandleMousePageEvent(next, scroll_next);
}
