#include "stdafx.h"
#include "HRimeTSF.h"
#include "CandidateList.h"
#include "ResponseParser.h"
#include <HRimeUtility.h>

#include <cwchar>
#include <cwctype>
#include <string>
#include <vector>

namespace {

bool IsExplorerProcess() {
  static int cached = -1;
  if (cached >= 0)
    return cached != 0;
  wchar_t exe[MAX_PATH] = {0};
  ::GetModuleFileNameW(NULL, exe, MAX_PATH);
  for (wchar_t* p = exe; *p; ++p)
    *p = static_cast<wchar_t>(towlower(*p));
  cached = wcsstr(exe, L"explorer.exe") != nullptr ? 1 : 0;
  return cached != 0;
}

// 沿窗口父链拼类名并查找带 search 的容器：Explorer 搜索框容器类名含 Search，
// 而地址栏位于 ToolbarWindow32 / ComboBoxEx32 下，父链不含 Search。
bool MatchWindowChain(HWND hwnd, std::wstring& chain, std::wstring& searchCls) {
  if (!hwnd)
    return false;
  bool found = false;
  for (int depth = 0; hwnd && depth < 10; ++depth) {
    wchar_t cls[64] = {0};
    if (::GetClassNameW(hwnd, cls, 64) == 0)
      break;
    std::wstring lower(cls);
    for (auto& ch : lower)
      ch = static_cast<wchar_t>(towlower(ch));
    if (lower.find(L"search") != std::wstring::npos && !found) {
      found = true;
      searchCls = cls;
    }
    if (!chain.empty())
      chain += L'>';
    chain += cls;
    hwnd = ::GetParent(hwnd);
  }
  return found;
}

}  // namespace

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

bool HRimeTSF::_IsExplorerSearchContext(ITfContext* pContext) {
  if (!IsExplorerProcess() || pContext == nullptr)
    return false;

  HWND wnds[3] = {NULL, NULL, NULL};
  com_ptr<ITfContextView> view;
  if (SUCCEEDED(pContext->GetActiveView(&view)) && view != nullptr)
    view->GetWnd(&wnds[0]);
  wnds[1] = ::GetFocus();
  GUITHREADINFO gti = {};
  gti.cbSize = sizeof(gti);
  if (::GetGUIThreadInfo(::GetCurrentThreadId(), &gti) != FALSE)
    wnds[2] = gti.hwndFocus;

  bool isSearch = false;
  std::wstring chain;
  std::wstring searchCls;
  for (int i = 0; i < 3; ++i) {
    std::wstring curChain;
    std::wstring curSearchCls;
    const bool hit = MatchWindowChain(wnds[i], curChain, curSearchCls);
    if (i == 0 || curChain.size() > chain.size())
      chain = curChain;
    if (hit && !isSearch) {
      isSearch = true;
      searchCls = curSearchCls;
      if (!curChain.empty())
        chain = curChain;
    }
  }

  static ITfContext* seen[16] = {};
  static size_t seenIndex = 0;
  bool logged = false;
  for (auto item : seen) {
    if (item == pContext) {
      logged = true;
      break;
    }
  }
  if (!logged) {
    seen[seenIndex] = pContext;
    seenIndex = (seenIndex + 1) % 16;
    TSFLog("explorer ctx=%p search=%d cls=%ls chain=%ls", (void*)pContext,
           isSearch ? 1 : 0, searchCls.c_str(), chain.c_str());
  }
  return isSearch;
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
    // 上屏或组合开始时必记一笔（带方案 id、ascii 开关、首个候选与上屏词），
    // 平时 500ms 节流，避免排查“混输为什么上屏这个词”时日志被节流吞掉。
    if (s_firstSnap == 0 || !item.commit.empty() ||
        (item.status.composing && now - s_lastSnapLog >= 500)) {
      s_firstSnap = 1;
      s_lastSnapLog = now;
      // 转 UTF-8 用 %s 输出：MSVC 默认 C locale 下 %ls 遇到中文会转换失败。
      const std::string sSchema = wtou8(item.status.schema_id.substr(0, 32));
      const std::string sPre = wtou8(item.context->preedit.str.substr(0, 24));
      const std::string sCommit = wtou8(item.commit.substr(0, 16));
      const std::string sC0 =
          item.context->cinfo.candies.empty()
              ? std::string()
              : wtou8(item.context->cinfo.candies[0].str.substr(0, 8));
      TSFLog(
          "snap schema=%s ascii=%d comp=%d pre=%s commit=%s cands=%u c0=%s",
          sSchema.c_str(), item.status.ascii_mode ? 1 : 0,
          item.status.composing ? 1 : 0, sPre.c_str(), sCommit.c_str(),
          (unsigned)item.context->cinfo.candies.size(), sC0.c_str());
    }
  }

  item.inline_preedit = config.inline_preedit;
  if (!pContext)
    pContext = _pEditSessionContext ? _pEditSessionContext : _GetFocusContext();
  item.tsf_context = pContext;
  item.non_inline_ui_preedit = _IsExplorerSearchContext(item.tsf_context.p);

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

  {
    std::lock_guard<std::mutex> lock(_pendingMutex);
    if (_editSessionQueued)
      return;
    _editSessionQueued = true;
    _sessionContext = pContext;
  }

  // 不用 TF_ES_ASYNCDONTCARE：DONTCARE 会话允许被 TSF 合并/丢弃，会导致上屏或
  // 结束组合丢失。异步（TF_ES_ASYNC）会话按顺序执行且一定回调。
  HRESULT hrSession = E_FAIL;
  HRESULT hrReq = pContext->RequestEditSession(
      _tfClientId, this, TF_ES_ASYNC | TF_ES_READWRITE, &hrSession);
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

  // 相邻「非上屏、非强制结束、同内联模式」的拼音快照只落最后一条：
  // 避免在一把写锁内把一串过期拼音状态逐个 SetText 到宿主文本框（搜索建议/撤销栈
  // 会因此打乱组合范围，留下漏字或空格分隔的裸字母）。
  {
    std::vector<PendingResponse> coalesced;
    coalesced.reserve(batch.size());
    for (size_t i = 0; i < batch.size(); ++i) {
      const auto& cur = batch[i];
      if (!cur.force_end && cur.commit.empty() && i + 1 < batch.size()) {
        const auto& nxt = batch[i + 1];
        if (!nxt.force_end && nxt.commit.empty() &&
            nxt.non_inline_ui_preedit == cur.non_inline_ui_preedit) {
          continue;
        }
      }
      coalesced.push_back(std::move(batch[i]));
    }
    batch.swap(coalesced);
  }

  // 跨输入框（如地址栏 -> 搜索栏）残留的 TSF 组合不可直接复用，先丢弃本地引用，
  // 避免拿旧 context 的 range 到新 context 里 SetText / GetTextExt。
  if (ctx && _IsComposing() && _pCompositionContext != nullptr &&
      _pCompositionContext.p != ctx.p) {
    _FinalizeComposition();
  }

  std::shared_ptr<hrime::Context> uiContext;
  bool nonInlineActive = false;
  if (ctx) {
    for (const auto& item : batch) {
      ITfContext* pContext = ctx;

      if (item.force_end) {
        _EndCompositionInline(ec, pContext, item.clear_text, TRUE);
        _status.composing = false;
        _committed = TRUE;
        nonInlineActive = false;
        uiContext = item.context;
        continue;
      }

      _status = item.status;

      if (item.non_inline_ui_preedit) {
        // Explorer 搜索框：不建 TSF 组合、不往宿主文本存储写拼音，避免搜索框文本模型
        // 与 TSF 内联组合冲突导致漏英文或清掉组合；拼音画在候选窗顶部，选词直接上屏中文。
        if (_IsComposing())
          _EndCompositionInline(ec, pContext, FALSE, FALSE);
        hrime::UIStyle uiStyle = item.style;
        uiStyle.inline_preedit = false;
        if (_cand)
          _cand->UpdateStyle(uiStyle);

        if (!item.commit.empty()) {
          if (!_InsertCommittedText(ec, pContext, item.commit)) {
            if (!_IsComposing())
              _StartCompositionInline(ec, pContext);
            _InsertTextInline(ec, pContext, item.commit);
            _EndCompositionInline(ec, pContext, FALSE, !_status.composing);
          }
          _committed = TRUE;
        } else {
          _committed = FALSE;
        }

        if (_status.composing && _cand)
          _cand->StartUI();

        static int s_nonInlineLogCount = 0;
        if (s_nonInlineLogCount < 12) {
          ++s_nonInlineLogCount;
          TSFLog("search non-inline apply composing=%d cands=%u preedit=%u commit=%u",
                 _status.composing ? 1 : 0,
                 (unsigned)item.context->cinfo.candies.size(),
                 (unsigned)item.context->preedit.str.length(),
                 (unsigned)item.commit.length());
        }

        nonInlineActive = true;
        uiContext = item.context;
        continue;
      }
      nonInlineActive = false;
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

    // 组合（或候选窗内联预编辑）仍在时，直接在当前写锁内取一次光标矩形刷新候选窗位置。
    if (_status.composing && (_IsComposing() || nonInlineActive)) {
      RECT rc = {0, 0, 0, 0};
      if (_QueryTextExtent(ec, ctx, rc))
        _SetCompositionPosition(rc);
    }
    if (uiContext)
      _UpdateUI(*uiContext, _status);
  }

  _lastInternalEditTick = GetTickCount();
  _UpdateLanguageBar(_status);

  if (leftoverCtx)
    _UpdateComposition(leftoverCtx);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnCompositionTerminated(TfEditCookie /*ecWrite*/,
                                               ITfComposition* pComposition) {
  if (!_IsCurrentComposition(pComposition))
    return S_OK;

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
