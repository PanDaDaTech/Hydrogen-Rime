#include "stdafx.h"
#include "HRimeTSF.h"
#include "EditSession.h"
#include "ResponseParser.h"
#include "CandidateList.h"

#include <cstdio>

namespace {
void LogCompositionFailure(const char* what, HRESULT hr) {
  static DWORD last = 0;
  const DWORD now = GetTickCount();
  if (last != 0 && now - last < 2000)
    return;
  last = now;
  TSFLog("%s failed hr=0x%08lx", what, (unsigned long)hr);
}
}  // namespace

/* Start Composition */
class CStartCompositionEditSession : public CEditSession {
 public:
  CStartCompositionEditSession(com_ptr<HRimeTSF> pTextService,
                               com_ptr<ITfContext> pContext,
                               BOOL fCUASWorkaroundEnabled)
      : CEditSession(pTextService, pContext) {
    _fCUASWorkaroundEnabled = fCUASWorkaroundEnabled;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  BOOL _fCUASWorkaroundEnabled;
};

STDMETHODIMP CStartCompositionEditSession::DoEditSession(TfEditCookie ec) {
  HRESULT hr = E_FAIL;
  com_ptr<ITfInsertAtSelection> pInsertAtSelection;
  com_ptr<ITfRange> pRangeComposition;
  hr = _pContext->QueryInterface(IID_ITfInsertAtSelection,
                                 (LPVOID*)&pInsertAtSelection);
  if (hr != S_OK) {
    LogCompositionFailure("start: ITfInsertAtSelection", hr);
    return hr;
  }
  hr = pInsertAtSelection->InsertTextAtSelection(ec, TF_IAS_QUERYONLY, NULL, 0,
                                                &pRangeComposition);
  if (hr != S_OK) {
    LogCompositionFailure("start: InsertTextAtSelection", hr);
    return hr;
  }

  com_ptr<ITfContextComposition> pContextComposition;
  com_ptr<ITfComposition> pComposition;
  hr = _pContext->QueryInterface(IID_ITfContextComposition,
                                 (LPVOID*)&pContextComposition);
  if (hr != S_OK) {
    LogCompositionFailure("start: ITfContextComposition", hr);
    return hr;
  }
  hr = pContextComposition->StartComposition(ec, pRangeComposition,
                                             _pTextService, &pComposition);
  if (hr != S_OK || pComposition == NULL) {
    LogCompositionFailure("start: StartComposition", hr);
    return hr;
  }
  {
    _pTextService->_SetComposition(pComposition);

    /* set selection */
    TF_SELECTION tfSelection;
    pRangeComposition->Collapse(ec, TF_ANCHOR_END);
    tfSelection.range = pRangeComposition;
    tfSelection.style.ase = TF_AE_NONE;
    tfSelection.style.fInterimChar = FALSE;
    _pContext->SetSelection(ec, 1, &tfSelection);

    // The old composition's range is still visible while its asynchronous
    // end session is pending. Position only after the new composition has
    // actually been created, not from the response handler's stale range.
    _pTextService->_UpdateCompositionWindow(_pContext);
  }

  return hr;
}

void HRimeTSF::_StartComposition(com_ptr<ITfContext> pContext,
                                 BOOL fCUASWorkaroundEnabled) {
  com_ptr<CStartCompositionEditSession> pStartCompositionEditSession;
  pStartCompositionEditSession.Attach(
      new CStartCompositionEditSession(this, pContext, fCUASWorkaroundEnabled));
  _cand->StartUI();
  if (pStartCompositionEditSession != nullptr) {
    HRESULT hr;
    pContext->RequestEditSession(_tfClientId, pStartCompositionEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
  }
}

/* End Composition */
class CEndCompositionEditSession : public CEditSession {
 public:
  CEndCompositionEditSession(com_ptr<HRimeTSF> pTextService,
                             com_ptr<ITfContext> pContext,
                             com_ptr<ITfComposition> pComposition,
                             BOOL clear = TRUE)
      : CEditSession(pTextService, pContext), _clear(clear) {
    _pComposition = pComposition;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfComposition> _pComposition;
  BOOL _clear;
};

STDMETHODIMP CEndCompositionEditSession::DoEditSession(TfEditCookie ec) {
  /* Clear the dummy text we set before, if any. */
  if (_pComposition == nullptr)
    return S_OK;
  // Avoid null pointer dereference
  if (!_pTextService || !_pContext)
    return S_OK;

  _pTextService->_ClearCompositionDisplayAttributes(ec, _pContext);

  com_ptr<ITfRange> pCompositionRange;
  if (_clear && _pComposition->GetRange(&pCompositionRange) == S_OK)
    pCompositionRange->SetText(ec, 0, L"", 0);

  // Drop ownership before EndComposition(). Some applications notify
  // OnCompositionTerminated synchronously while the old composition ends.
  // Keeping it as the current composition makes that normal notification
  // look like an external abort and can clear a new Rime composition during
  // auto-commit.
  if (_pTextService && _pTextService->_IsCurrentComposition(_pComposition))
    _pTextService->_FinalizeComposition();
  _pComposition->EndComposition(ec);
  return S_OK;
}

void HRimeTSF::_EndComposition(com_ptr<ITfContext> pContext,
                               BOOL clear,
                               BOOL endUI) {
  CEndCompositionEditSession* pEditSession;
  HRESULT hr;
  com_ptr<ITfComposition> pComposition = _pComposition;

  if (endUI)
    _cand->EndUI();
  if ((pEditSession = new CEndCompositionEditSession(
           this, pContext, pComposition, clear)) != NULL) {
    pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
    pEditSession->Release();
  }
}

/* Get Text Extent */
class CGetTextExtentEditSession : public CEditSession {
 public:
  CGetTextExtentEditSession(com_ptr<HRimeTSF> pTextService,
                            com_ptr<ITfContext> pContext,
                            com_ptr<ITfContextView> pContextView,
                            com_ptr<ITfComposition> pComposition,
                            bool enhancedPosition)
      : CEditSession(pTextService, pContext) {
    _pContextView = pContextView;
    _pComposition = pComposition;
    _enhancedPosition = enhancedPosition;
  }

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfContextView> _pContextView;
  com_ptr<ITfComposition> _pComposition;
  bool _enhancedPosition;
};

namespace {
void LogTextExtFailure() {
  static DWORD last = 0;
  const DWORD now = GetTickCount();
  if (last != 0 && now - last < 2000)
    return;
  last = now;
  TSFLog("text_ext failed: keep previous position");
}

RECT PhysicalTextRect(ITfContextView* view, RECT rc) {
  HWND wnd = NULL;
  if (FAILED(view->GetWnd(&wnd)) || wnd == NULL)
    return rc;
  HWND root = ::GetAncestor(wnd, GA_ROOT);
  if (root == NULL)
    root = wnd;
  POINT start = {rc.left, rc.top};
  POINT end = {rc.right, rc.bottom};
  if (!::LogicalToPhysicalPointForPerMonitorDPI(root, &start) ||
      !::LogicalToPhysicalPointForPerMonitorDPI(root, &end))
    return rc;
  rc.left = start.x;
  rc.top = start.y;
  rc.right = end.x;
  rc.bottom = end.y;
  return rc;
}
}  // namespace

STDMETHODIMP CGetTextExtentEditSession::DoEditSession(TfEditCookie ec) {
  com_ptr<ITfRange> pRange;
  TF_SELECTION selection = {};
  ULONG nSelection = 0;
  if (FAILED(_pContext->GetSelection(ec, TF_DEFAULT_SELECTION, 1, &selection,
                                     &nSelection)))
    return E_FAIL;
  com_ptr<ITfRange> selectionRange;
  if (selection.range != nullptr)
    selectionRange.Attach(selection.range);

  if (_pComposition != nullptr &&
      _pComposition->GetRange(&pRange) == S_OK && pRange != nullptr) {
    pRange->Collapse(ec, TF_ANCHOR_START);
    BOOL empty = TRUE;
    if (SUCCEEDED(pRange->IsEmpty(ec, &empty)) && !empty) {
      LONG shifted = 0;
      pRange->ShiftEnd(ec, 1, &shifted, NULL);
    }
  } else {
    pRange = selectionRange;
  }
  if (pRange == nullptr) {
    _pTextService->_FlushPendingUI();
    return S_OK;
  }

  RECT rc = {0, 0, 0, 0};
  BOOL clipped = FALSE;
  if (_pContextView == nullptr ||
      _pContextView->GetTextExt(ec, pRange, &rc, &clipped) != S_OK) {
    LogTextExtFailure();
    _pTextService->_FlushPendingUI();
    return S_OK;
  }

  const bool point = !clipped && rc.left == rc.right && rc.top == rc.bottom;
  if (point) {
    RECT doc = {0, 0, 0, 0};
    const bool valid =
        SUCCEEDED(_pContextView->GetScreenExt(&doc)) && doc.right > doc.left &&
        doc.bottom > doc.top && rc.left >= doc.left && rc.left < doc.right &&
        rc.top >= doc.top && rc.top < doc.bottom;
    if (!valid) {
      LogTextExtFailure();
      _pTextService->_FlushPendingUI();
      return S_OK;
    }
  }
  rc = PhysicalTextRect(_pContextView, rc);
  if (point) {
    rc.bottom = rc.top + 1;
  } else {
    if (rc.right < rc.left)
      rc.right = rc.left;
    if (rc.bottom <= rc.top)
      rc.bottom = rc.top + 24;
  }

  if (_enhancedPosition) {
    const HWND hwnd = ::GetForegroundWindow();
    RECT fg = {0};
    if (hwnd != NULL && ::GetWindowRect(hwnd, &fg)) {
      if (rc.left < fg.left || rc.left > fg.right || rc.top < fg.top ||
          rc.top > fg.bottom) {
        POINT pt = {0, 0};
        const bool hasCaret = ::GetCaretPos(&pt) != FALSE;
        const int dx = fg.left - rc.left + (hasCaret ? pt.x : 0);
        const int dy = fg.top - rc.top + (hasCaret ? pt.y : 0);
        rc.left += dx;
        rc.right += dx;
        rc.top += dy;
        rc.bottom += dy;
      }
    }
  }
  _pTextService->_SetCompositionPosition(rc);
  return S_OK;
}

/* Composition Window Handling */
BOOL HRimeTSF::_UpdateCompositionWindow(com_ptr<ITfContext> pContext) {
  com_ptr<ITfContextView> pContextView;
  if (pContext->GetActiveView(&pContextView) != S_OK) {
    _FlushPendingUI();
    return FALSE;
  }
  com_ptr<CGetTextExtentEditSession> pEditSession;
  pEditSession.Attach(
      new CGetTextExtentEditSession(this, pContext, pContextView, _pComposition,
                                    _cand->style().enhanced_position));
  if (pEditSession == NULL) {
    return FALSE;
  }
  HRESULT hr;
  pContext->RequestEditSession(_tfClientId, pEditSession,
                               TF_ES_ASYNCDONTCARE | TF_ES_READ, &hr);
  return SUCCEEDED(hr);
}

void HRimeTSF::_SetCompositionPosition(const RECT& rc) {
  if (!_fCUASWorkaroundTested) {
    _fCUASWorkaroundTested = TRUE;
    if (rc.top == rc.bottom)
      _fCUASWorkaroundEnabled = TRUE;
  }
  // 候选窗现在在 TSF 进程内由 hrime_ui 绘制，位置只需交给本地窗口；
  // 不再每帧同步发 UPDATE_INPUT_POS 给算法服务（那会卡住 TSF 回调线程）。
  _cand->UpdateInputPosition(rc);
  _FlushPendingUI();
}

void HRimeTSF::_FlushPendingUI() {
  if (!_hasPendingUI || !_pendingUIContext)
    return;
  auto context = std::move(_pendingUIContext);
  auto status = _pendingUIStatus;
  _hasPendingUI = false;
  _UpdateUI(*context, status);
}

/* Inline Preedit */
class CInlinePreeditEditSession : public CEditSession {
 public:
  CInlinePreeditEditSession(com_ptr<HRimeTSF> pTextService,
                            com_ptr<ITfContext> pContext,
                            com_ptr<ITfComposition> pComposition,
                            const std::shared_ptr<hrime::Context> context)
      : CEditSession(pTextService, pContext),
        _pComposition(pComposition),
        _context(context) {}

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  com_ptr<ITfComposition> _pComposition;
  const std::shared_ptr<hrime::Context> _context;
};

STDMETHODIMP CInlinePreeditEditSession::DoEditSession(TfEditCookie ec) {
  std::wstring preedit = _context->preedit.str;

  com_ptr<ITfRange> pRangeComposition;
  if (_pComposition == nullptr) {
    LogCompositionFailure("preedit: no composition", E_FAIL);
    return E_FAIL;
  }
  HRESULT range_hr = _pComposition->GetRange(&pRangeComposition);
  if (range_hr != S_OK) {
    LogCompositionFailure("preedit: GetRange", range_hr);
    return E_FAIL;
  }

  HRESULT set_hr = pRangeComposition->SetText(
      ec, 0, preedit.c_str(), static_cast<LONG>(preedit.length()));
  if (set_hr != S_OK) {
    LogCompositionFailure("preedit: SetText", set_hr);
    return E_FAIL;
  }

  /* TODO: Check the availability and correctness of these values */
  int sel_cursor = -1;
  for (size_t i = 0; i < _context->preedit.attributes.size(); i++) {
    if (_context->preedit.attributes.at(i).type == hrime::HIGHLIGHTED) {
      sel_cursor = _context->preedit.attributes.at(i).range.cursor;
      break;
    }
  }

  _pTextService->_SetCompositionDisplayAttributes(ec, _pContext,
                                                  pRangeComposition);

  /* Set caret */
  LONG cch;
  TF_SELECTION tfSelection;
  if (sel_cursor < 0) {
    pRangeComposition->Collapse(ec, TF_ANCHOR_END);
  } else {
    pRangeComposition->Collapse(ec, TF_ANCHOR_START);
    pRangeComposition->ShiftStart(ec, sel_cursor, &cch, NULL);
  }
  tfSelection.range = pRangeComposition;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;
  _pContext->SetSelection(ec, 1, &tfSelection);

  return S_OK;
}

BOOL HRimeTSF::_ShowInlinePreedit(
    com_ptr<ITfContext> pContext,
    const std::shared_ptr<hrime::Context> context) {
  com_ptr<CInlinePreeditEditSession> pEditSession;
  pEditSession.Attach(
      new CInlinePreeditEditSession(this, pContext, _pComposition, context));
  if (pEditSession != NULL) {
    HRESULT hr;
    pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
  }
  return TRUE;
}

/* Update Composition */
class CInsertTextEditSession : public CEditSession {
 public:
  CInsertTextEditSession(com_ptr<HRimeTSF> pTextService,
                         com_ptr<ITfContext> pContext,
                         com_ptr<ITfComposition> pComposition,
                         const std::wstring& text,
                         bool auto_pair)
      : CEditSession(pTextService, pContext),
        _text(text),
        _pComposition(pComposition),
        _auto_pair(auto_pair) {}

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

 private:
  // 读到插入点前面那个字符，用来判断「这个右括号是补出来的还是用户手打的」。
  bool _PreviousChar(TfEditCookie ec, ITfRange* range, wchar_t* out);

  std::wstring _text;
  com_ptr<ITfComposition> _pComposition;
  bool _auto_pair;
};

namespace {

// 全角、半角两套都配，中文引号用直引号成对。
struct AutoPairEntry {
  wchar_t open;
  wchar_t close;
};

constexpr AutoPairEntry kAutoPairs[] = {
    {L'（', L'）'}, {L'【', L'】'}, {L'「', L'」'}, {L'『', L'』'},
    {L'《', L'》'}, {L'〈', L'〉'}, {L'“', L'”'},   {L'‘', L'’'},
    {L'〔', L'〕'}, {L'〖', L'〗'}, {L'(', L')'},   {L'[', L']'},
    {L'{', L'}'},   {L'"', L'"'},   {L'\'', L'\''},
};

// 开符号对应的闭字符；不是开符号返回 0。
wchar_t AutoPairCloseOf(wchar_t ch) {
  for (const auto& pair : kAutoPairs) {
    if (pair.open == ch)
      return pair.close;
  }
  return 0;
}

// 闭字符对应的开符号。引号这种同一个字符既开又闭的，返回自己。
wchar_t AutoPairOpenOf(wchar_t ch) {
  wchar_t fallback = 0;
  for (const auto& pair : kAutoPairs) {
    if (pair.close != ch)
      continue;
    if (pair.open != pair.close)
      return pair.open;
    fallback = pair.open;
  }
  return fallback;
}

bool IsAutoPairClose(wchar_t ch) {
  return AutoPairOpenOf(ch) != 0;
}

}  // namespace

bool CInsertTextEditSession::_PreviousChar(TfEditCookie ec,
                                           ITfRange* range,
                                           wchar_t* out) {
  com_ptr<ITfRange> before;
  if (FAILED(range->Clone(&before)))
    return false;
  if (FAILED(before->Collapse(ec, TF_ANCHOR_START)))
    return false;
  LONG shifted = 0;
  if (FAILED(before->ShiftStart(ec, -1, &shifted, NULL)) || shifted != -1)
    return false;
  wchar_t buffer[2] = {0};
  ULONG got = 0;
  if (FAILED(before->GetText(ec, 1, buffer, 2, &got)) || got != 1)
    return false;
  *out = buffer[0];
  return true;
}

STDMETHODIMP CInsertTextEditSession::DoEditSession(TfEditCookie ec) {
  com_ptr<ITfRange> pRange;
  TF_SELECTION tfSelection;
  HRESULT hRet = S_OK;

  if (_pComposition == nullptr)
    return E_FAIL;
  if (FAILED(_pComposition->GetRange(&pRange))) {
    LogCompositionFailure("commit: GetRange", E_FAIL);
    return E_FAIL;
  }

  std::wstring text = _text;
  bool caret_between = false;  // 光标要停在补出来的这一对中间
  bool eat_close = false;  // 这个右括号是补出来的，不该再插一个

  // 只在单字符上做：选词、整句上屏一律按原样写。
  if (_auto_pair && text.length() == 1) {
    const wchar_t ch = text[0];
    const wchar_t close = AutoPairCloseOf(ch);
    if (close) {
      text.append(1, close);
      caret_between = true;
      _pTextService->_SetAutoPairPending(close);
    } else if (IsAutoPairClose(ch)) {
      wchar_t previous = 0;
      if (_pTextService->_TakeAutoPairPending(ch) &&
          _PreviousChar(ec, pRange, &previous) &&
          previous == AutoPairOpenOf(ch)) {
        // 用户就是要闭合刚才补出来的那一对：不插字符，光标原地不动。
        eat_close = true;
        text.clear();
      }
    }
  }
  if (!caret_between && !eat_close)
    _pTextService->_ClearAutoPairPending();

  if (!text.empty()) {
    const HRESULT set_hr = pRange->SetText(ec, 0, text.c_str(),
                                           static_cast<LONG>(text.length()));
    if (FAILED(set_hr)) {
      LogCompositionFailure("commit: SetText", set_hr);
      return E_FAIL;
    }
  }

  if (caret_between) {
    // 往前挪一个字符，光标停在「（|）」中间。
    com_ptr<ITfRange> inner;
    LONG shifted = 0;
    if (SUCCEEDED(pRange->Clone(&inner)) &&
        SUCCEEDED(inner->Collapse(ec, TF_ANCHOR_START)) &&
        SUCCEEDED(inner->ShiftEnd(ec, 1, &shifted, NULL)) && shifted == 1) {
      pRange = inner;
    }
  } else {
    pRange->Collapse(ec, TF_ANCHOR_END);
  }

  tfSelection.range = pRange;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;

  _pContext->SetSelection(ec, 1, &tfSelection);

  return hRet;
}

bool HRimeTSF::_IsPairBlockedApp() {
  // 每个按键都查一次进程太浪费，一秒内的结果直接复用；切窗口最多慢一个键。
  static DWORD cached_tick = 0;
  static bool cached_blocked = false;
  const DWORD now = GetTickCount();
  if (cached_tick != 0 && now - cached_tick < 1000)
    return cached_blocked;
  cached_tick = now;
  cached_blocked = false;

  HWND hwnd = _GetFocusedContextWindow();
  if (!hwnd)
    hwnd = GetForegroundWindow();
  if (!hwnd)
    return false;
  DWORD pid = 0;
  GetWindowThreadProcessId(hwnd, &pid);
  if (!pid)
    return false;
  HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  if (!process)
    return false;
  wchar_t path[MAX_PATH] = {0};
  DWORD size = MAX_PATH;
  if (QueryFullProcessImageNameW(process, 0, path, &size)) {
    const wchar_t* name = wcsrchr(path, L'\\');
    name = name ? name + 1 : path;
    static const wchar_t* kBlocked[] = {L"EXCEL.EXE", L"et.exe", L"scalc.exe",
                                        L"soffice.exe"};
    for (const wchar_t* item : kBlocked) {
      if (!_wcsicmp(name, item)) {
        cached_blocked = true;
        break;
      }
    }
  }
  CloseHandle(process);
  return cached_blocked;
}

BOOL HRimeTSF::_InsertText(com_ptr<ITfContext> pContext,
                           const std::wstring& text) {
  CInsertTextEditSession* pEditSession;
  HRESULT hr;

  const bool auto_pair =
      _cand && _cand->style().auto_pair && !_IsPairBlockedApp();
  if ((pEditSession = new CInsertTextEditSession(this, pContext, _pComposition,
                                                 text, auto_pair)) != NULL) {
    pContext->RequestEditSession(_tfClientId, pEditSession,
                                 TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
    pEditSession->Release();
  }

  return TRUE;
}

// 自动补出来的那一对只认「紧接着的下一次提交」，超过一分钟就当过期，
// 否则半天后用户手打一个右括号会被莫名其妙吃掉。
void HRimeTSF::_SetAutoPairPending(wchar_t close) {
  _autoPairPending = close;
  _autoPairTick = GetTickCount();
}

void HRimeTSF::_ClearAutoPairPending() {
  _autoPairPending = 0;
  _autoPairTick = 0;
}

bool HRimeTSF::_TakeAutoPairPending(wchar_t close) {
  const bool matched = _autoPairPending != 0 && _autoPairPending == close &&
                       GetTickCount() - _autoPairTick < 60000;
  _ClearAutoPairPending();
  return matched;
}

void HRimeTSF::_UpdateComposition(com_ptr<ITfContext> pContext) {
  HRESULT hr;

  _pEditSessionContext = pContext;

  _pEditSessionContext->RequestEditSession(
      _tfClientId, this, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &hr);
  _async_edit = !!(hr == TF_S_ASYNC);
}

/* Composition State */
STDMETHODIMP HRimeTSF::OnCompositionTerminated(TfEditCookie ecWrite,
                                               ITfComposition* pComposition) {
  // NOTE:
  // This will be called when an edit session ended up with an empty composition
  // string, Even if it is closed normally. Silly M$.

  // EndComposition() may generate this callback for the composition we just
  // closed. Only an active, matching composition is an external termination.
  if (!_IsCurrentComposition(pComposition))
    return S_OK;
  TSFLog("composition terminated by host composing=%d", _status.composing ? 1 : 0);

  // A host may terminate the empty TSF composition used for a non-inline
  // preedit. Keep Rime's composing state; the next key will create a fresh
  // TSF composition. Only an inactive Rime session should be aborted here.
  if (_status.composing) {
    _FinalizeComposition();
    return S_OK;
  }

  _AbortComposition();
  return S_OK;
}

void HRimeTSF::_AbortComposition(bool clear) {
  m_client.ClearComposition();
  if (_IsComposing()) {
    _EndComposition(_pEditSessionContext, clear);
  } else {
    // The host may terminate the TSF composition before focus-loss cleanup.
    // End the candidate UI even when the composition pointer is already gone.
    _cand->EndUI();
  }
  _committed = TRUE;
  _cand->Destroy();
}

void HRimeTSF::_FinalizeComposition() {
  _pComposition = nullptr;
}

void HRimeTSF::_SetComposition(com_ptr<ITfComposition> pComposition) {
  _pComposition = pComposition;
}

BOOL HRimeTSF::_IsComposing() {
  return _pComposition != NULL;
}

BOOL HRimeTSF::_IsCurrentComposition(ITfComposition* pComposition) {
  return _pComposition != nullptr && _pComposition == pComposition;
}
