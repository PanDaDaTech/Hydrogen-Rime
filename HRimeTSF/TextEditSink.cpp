#include "stdafx.h"
#include "HRimeTSF.h"

static BOOL IsRangeCovered(TfEditCookie ec,
                           ITfRange* pRangeTest,
                           ITfRange* pRangeCover) {
  LONG lResult;

  if (pRangeCover->CompareStart(ec, pRangeTest, TF_ANCHOR_START, &lResult) !=
          S_OK ||
      lResult > 0)
    return FALSE;
  if (pRangeCover->CompareEnd(ec, pRangeTest, TF_ANCHOR_END, &lResult) !=
          S_OK ||
      lResult < 0)
    return FALSE;
  return TRUE;
}

STDMETHODIMP HRimeTSF::OnEndEdit(ITfContext* pContext,
                                 TfEditCookie ecReadOnly,
                                 ITfEditRecord* pEditRecord) {
  BOOL fSelectionChanged;
  IEnumTfRanges* pEnumTextChanges;
  ITfRange* pRange;

  if (!pContext || !pEditRecord)
    return S_OK;

  /* did the selection change? */
  if (pEditRecord->GetSelectionStatus(&fSelectionChanged) == S_OK &&
      fSelectionChanged) {
    // DoEditSession 刚写完内联拼音/设好光标后的 120ms 内，宿主同步派发的
    // OnEndEdit 可能反映宿主重排后的临时光标位置：绝不可当成「用户把光标移出
    // 组合」去 ClearComposition + 清空文本 + 隐藏候选窗（曾导致窗口 create 后
    // 一帧未画就被 hide，内联拼音也被抹掉）。用户手动点走光标间隔远大于此窗口。
    if (_IsComposing() && GetTickCount() - _lastInternalEditTick >= 120 &&
        (_pCompositionContext == nullptr ||
         _pCompositionContext.p == pContext)) {
      /* if the caret moves out of composition range, stop the composition */
      TF_SELECTION tfSelection = {};
      ULONG cFetched = 0;

      if (pContext->GetSelection(ecReadOnly, TF_DEFAULT_SELECTION, 1,
                                 &tfSelection, &cFetched) == S_OK &&
          cFetched == 1) {
        com_ptr<ITfRange> selectionRange;
        if (tfSelection.range != nullptr)
          selectionRange.Attach(tfSelection.range);
        com_ptr<ITfRange> pRangeComposition;
        if (_pComposition->GetRange(&pRangeComposition) == S_OK &&
            pRangeComposition != nullptr && selectionRange != nullptr) {
          if (!IsRangeCovered(ecReadOnly, selectionRange, pRangeComposition))
            _AbortComposition(true);
        }
      }
    }
  }

  /* text modification? */
  if (pEditRecord->GetTextAndPropertyUpdates(TF_GTP_INCL_TEXT, NULL, 0,
                                             &pEnumTextChanges) == S_OK) {
    if (pEnumTextChanges->Next(1, &pRange, NULL) == S_OK) {
      pRange->Release();
    }
    pEnumTextChanges->Release();
  }
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnLayoutChange(ITfContext* pContext,
                                      TfLayoutCode lcode,
                                      ITfContextView* pContextView) {
  if (!_IsComposing())
    return S_OK;

  if (pContext != _pTextEditSinkContext.p)
    return S_OK;

  if (lcode == TF_LC_CHANGE)
    _UpdateCompositionWindow(pContext);
  return S_OK;
}

BOOL HRimeTSF::_InitTextEditSink(com_ptr<ITfDocumentMgr> pDocMgr) {
  com_ptr<ITfSource> pSource;
  BOOL fRet;

  /* clear out any previous sink first */
  if (_dwTextEditSinkCookie != TF_INVALID_COOKIE) {
    _pTextEditSinkContext->QueryInterface(&pSource);
    if (pSource != nullptr) {
      pSource->UnadviseSink(_dwTextEditSinkCookie);
      pSource->UnadviseSink(_dwTextLayoutSinkCookie);
    }
    _pTextEditSinkContext = nullptr;
    _dwTextEditSinkCookie = TF_INVALID_COOKIE;
  }
  if (pDocMgr == NULL)
    return TRUE;

  if (pDocMgr->GetTop(&_pTextEditSinkContext) != S_OK)
    return FALSE;

  if (_pTextEditSinkContext == NULL)
    return TRUE;

  fRet = FALSE;

  pSource.Release();

  if (_pTextEditSinkContext->QueryInterface(IID_ITfSource, (void**)&pSource) ==
      S_OK) {
    if (pSource->AdviseSink(IID_ITfTextEditSink, (ITfTextEditSink*)this,
                            &_dwTextEditSinkCookie) == S_OK)
      fRet = TRUE;
    else
      _dwTextEditSinkCookie = TF_INVALID_COOKIE;
    if (pSource->AdviseSink(IID_ITfTextLayoutSink, (ITfTextLayoutSink*)this,
                            &_dwTextLayoutSinkCookie) == S_OK) {
      fRet = TRUE;
    } else
      _dwTextLayoutSinkCookie = TF_INVALID_COOKIE;
  }
  if (fRet == FALSE) {
    _pTextEditSinkContext = nullptr;
  }

  return fRet;
}
