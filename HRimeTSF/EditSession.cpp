#include "stdafx.h"
#include "HRimeTSF.h"
#include "CandidateList.h"
#include "ResponseParser.h"

#include <vector>

com_ptr<ITfContext> HRimeTSF::_GetFocusContext() {
  com_ptr<ITfDocumentMgr> doc;
  if (_pThreadMgr != nullptr &&
      SUCCEEDED(_pThreadMgr->GetFocus(&doc)) && doc != nullptr) {
    com_ptr<ITfContext> ctx;
    if (SUCCEEDED(doc->GetTop(&ctx)) && ctx != nullptr)
      return ctx;
  }
  return _pEditSessionContext;
}

bool HRimeTSF::_CaptureResponse(com_ptr<ITfContext> pContext) {
  PendingResponse item;
  item.context = std::make_shared<hrime::Context>();
  item.status = _status;
  item.style = _cand->style();
  hrime::Config config;
  config.inline_preedit = item.style.inline_preedit;

  hrime::ResponseParser parser(&item.commit, item.context.get(), &item.status,
                               &config, &item.style);
  bool ok = m_client.GetResponseData(std::ref(parser));
  if (!ok) {
    TSFLog("capture response failed");
    return false;
  }

  {
    static DWORD s_firstSnap = 0;
    static DWORD s_lastSnapLog = 0;
    const DWORD now = GetTickCount();
    if (s_firstSnap == 0 || now - s_lastSnapLog >= 3000) {
      s_firstSnap = 1;
      s_lastSnapLog = now;
      TSFLog(
          "snap composing=%d preedit_chars=%u cands=%u style_inline=%d pt=%d "
          "cfg_inline=%d",
          item.status.composing ? 1 : 0,
          (unsigned)item.context->preedit.str.length(),
          (unsigned)item.context->cinfo.candies.size(),
          item.style.inline_preedit ? 1 : 0, item.style.font_point,
          config.inline_preedit ? 1 : 0);
    }
  }

  item.inline_preedit = config.inline_preedit;
  if (!pContext)
    pContext = _pEditSessionContext ? _pEditSessionContext : _GetFocusContext();
  item.tsf_context = pContext;

  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    if (_pendingResponses.size() >= 128)
      _pendingResponses.pop_front();
    _pendingResponses.push_back(std::move(item));
  }
  return true;
}

void HRimeTSF::_EnqueueForceEnd(com_ptr<ITfContext> pContext, bool clearText) {
  PendingResponse item;
  item.context = std::make_shared<hrime::Context>();
  item.status = _status;
  item.status.composing = false;
  item.style = _cand->style();
  item.force_end = true;
  item.clear_text = clearText;
  item.tsf_context = pContext ? pContext : _pEditSessionContext;
  if (!item.tsf_context)
    item.tsf_context = _GetFocusContext();

  com_ptr<ITfContext> targetCtx = item.tsf_context;
  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    _pendingResponses.push_back(std::move(item));
  }
  _UpdateComposition(targetCtx);
}

void HRimeTSF::_ClearPendingResponses() {
  std::lock_guard<std::mutex> lock(_pendingMutex);
  _pendingResponses.clear();
}

void HRimeTSF::_EndComposition(com_ptr<ITfContext> pContext,
                               BOOL clear,
                               BOOL /*endUI*/) {
  _EnqueueForceEnd(pContext, clear != FALSE);
}

void HRimeTSF::_UpdateComposition(com_ptr<ITfContext> pContext) {
  if (!pContext)
    pContext = _pEditSessionContext;
  if (!pContext)
    pContext = _GetFocusContext();
  if (!pContext) {
    _HideUI();
    return;
  }
  _pEditSessionContext = pContext;

  const DWORD now = GetTickCount();
  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    if (_editSessionQueued) {
      // Explorer 搜索栏等宿主会丢弃尚未执行的异步会话且不再回调 DoEditSession；
      // 一旦丢失绝不能把 _editSessionQueued 永久卡死（否则后续上屏/候选全停）。
      if (now - _editSessionQueuedTick < 200)
        return;
      TSFLog("edit session dropped by host, requeue after %lu ms",
             (unsigned long)(now - _editSessionQueuedTick));
      _editSessionQueued = false;
      _sessionContext = nullptr;
    }
    _editSessionQueued = true;
    _editSessionQueuedTick = now;
    _sessionContext = pContext;
  }

  // TF_ES_ASYNCDONTCARE 在写锁空闲时于 RequestEditSession 内同步执行 DoEditSession，
  // 让内联预编辑与候选窗在宿主处理按键/触发搜索建议前就已落到文档里；
  // 锁被占用时才走 TF_S_ASYNC 排队（配合上方 200ms 看门狗与批量合并）。
  HRESULT hrSession = E_FAIL;
  HRESULT hrReq = pContext->RequestEditSession(
      _tfClientId, this, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hrSession);
  if (FAILED(hrReq) || FAILED(hrSession)) {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    _editSessionQueued = false;
    _sessionContext = nullptr;
    TSFLog("RequestEditSession failed req=0x%08lx session=0x%08lx",
           (unsigned long)hrReq, (unsigned long)hrSession);
  }
}

STDMETHODIMP HRimeTSF::DoEditSession(TfEditCookie ec) {
  com_ptr<ITfContext> ctx;
  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    ctx = _sessionContext;
    _sessionContext = nullptr;
    _editSessionQueued = false;
  }

  std::vector<PendingResponse> batch;
  com_ptr<ITfContext> leftoverCtx;
  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    for (auto it = _pendingResponses.begin(); it != _pendingResponses.end();) {
      bool match = !ctx || !it->tsf_context || it->tsf_context.p == ctx.p;
      if (match) {
        batch.push_back(std::move(*it));
        it = _pendingResponses.erase(it);
      } else {
        if (!leftoverCtx)
          leftoverCtx = it->tsf_context;
        ++it;
      }
    }
  }

  std::shared_ptr<hrime::Context> uiContext;
  if (ctx) {
    // 把相邻的非上屏状态合并成该段最后一条再落文档：不丢任何 commit，
    // 也避免一段排队的中间拼音反复 SetText/SetSelection 触发 Explorer 搜索建议重入。
    std::vector<size_t> indices;
    indices.reserve(batch.size());
    for (size_t i = 0; i < batch.size();) {
      const PendingResponse& cur = batch[i];
      if (cur.force_end || !cur.commit.empty()) {
        indices.push_back(i);
        ++i;
        continue;
      }
      size_t last = i;
      size_t j = i + 1;
      for (; j < batch.size(); ++j) {
        if (batch[j].force_end || !batch[j].commit.empty())
          break;
        last = j;
      }
      indices.push_back(last);
      i = j;
    }

    for (size_t idx : indices) {
      const PendingResponse& item = batch[idx];
      ITfContext* pContext = ctx;

      if (item.force_end) {
        _EndCompositionInline(ec, pContext, item.clear_text, TRUE);
        _status.composing = false;
        _committed = TRUE;
        uiContext = item.context;
        continue;
      }

      _status = item.status;
      if (_cand)
        _cand->UpdateStyle(item.style);

      const bool inline_preedit =
          _IsInlinePreeditActive(item.style, item.inline_preedit);

      if (!item.commit.empty()) {
        if (!_IsComposing())
          _StartCompositionInline(ec, pContext);
        _InsertTextInline(ec, pContext, item.commit);
        _EndCompositionInline(ec, pContext, FALSE, !_status.composing);
        _committed = TRUE;
      } else {
        _committed = FALSE;
      }

      if (_status.composing) {
        if (!_IsComposing())
          _StartCompositionInline(ec, pContext);
        if (_IsComposing()) {
          if (_cand)
            _cand->StartUI();
          if (inline_preedit)
            _ShowInlinePreeditInline(ec, pContext, *item.context);
        }
      } else if (_IsComposing()) {
        _EndCompositionInline(ec, pContext, TRUE, TRUE);
      }
      uiContext = item.context;
    }

    // 组合仍在时直接在当前写锁内取一次光标矩形并立即刷新候选窗，
    // 不再依赖外部 CGetTextExtent 会话决定是否发布 UI。
    if (_status.composing && _IsComposing()) {
      RECT rc = {0, 0, 0, 0};
      if (_QueryTextExtent(ec, ctx, rc))
        _SetCompositionPosition(rc);
    }
    if (uiContext)
      _UpdateUI(*uiContext, _status);
  }

  _UpdateLanguageBar(_status);

  if (leftoverCtx)
    _UpdateComposition(leftoverCtx);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnCompositionTerminated(TfEditCookie /*ecWrite*/,
                                               ITfComposition* pComposition) {
  if (!_IsCurrentComposition(pComposition))
    return S_OK;

  TSFLog("comp terminated by host, rime_composing=%d", _status.composing ? 1 : 0);

  // 非内联预编辑的 TSF 空组合可能被宿主主动结束：保留 Rime 组合态，
  // 下次按键重建 TSF 组合即可；Rime 未在组合时才视为外部中止。
  if (_status.composing) {
    _FinalizeComposition();
    return S_OK;
  }

  _AbortComposition();
  return S_OK;
}

void HRimeTSF::_AbortComposition(bool clear) {
  m_client.ClearComposition();
  _status.composing = false;
  _committed = TRUE;
  _ClearAutoPairPending();
  com_ptr<ITfContext> ctx = _pEditSessionContext ? _pEditSessionContext
                                                 : _GetFocusContext();
  _EnqueueForceEnd(ctx, clear);
  if (_cand)
    _cand->EndUI();
  _HideUI();
}
