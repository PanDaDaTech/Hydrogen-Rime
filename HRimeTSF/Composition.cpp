#include "stdafx.h"
#include "HRimeTSF.h"
#include "EditSession.h"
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

wchar_t AutoPairCloseOf(wchar_t ch) {
  for (const auto& pair : kAutoPairs) {
    if (pair.open == ch)
      return pair.close;
  }
  return 0;
}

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

bool PreviousChar(TfEditCookie ec, ITfRange* range, wchar_t* out) {
  com_ptr<ITfRange> before;
  if (FAILED(range->Clone(&before)) || before == nullptr)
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

}  // namespace

/* 在当前编辑会话内取组合起点/选区的屏幕矩形（物理像素），供候选窗定位。 */
bool HRimeTSF::_QueryTextExtent(TfEditCookie ec,
                                ITfContext* pContext,
                                RECT& outRc) {
  if (pContext == NULL)
    return false;
  TF_SELECTION selection = {};
  ULONG nSelection = 0;
  if (FAILED(pContext->GetSelection(ec, TF_DEFAULT_SELECTION, 1, &selection,
                                    &nSelection)) ||
      nSelection == 0)
    return false;
  com_ptr<ITfRange> selectionRange;
  if (selection.range != nullptr)
    selectionRange.Attach(selection.range);

  com_ptr<ITfRange> pRange;
  if (_pComposition != nullptr &&
      SUCCEEDED(_pComposition->GetRange(&pRange)) && pRange != nullptr) {
    pRange->Collapse(ec, TF_ANCHOR_START);
    BOOL empty = TRUE;
    if (SUCCEEDED(pRange->IsEmpty(ec, &empty)) && !empty) {
      LONG shifted = 0;
      pRange->ShiftEnd(ec, 1, &shifted, NULL);
    }
  } else {
    pRange = selectionRange;
  }
  if (pRange == nullptr)
    return false;

  com_ptr<ITfContextView> pContextView;
  if (FAILED(pContext->GetActiveView(&pContextView)) || pContextView == nullptr)
    return false;

  RECT rc = {0, 0, 0, 0};
  BOOL clipped = FALSE;
  if (pContextView->GetTextExt(ec, pRange, &rc, &clipped) != S_OK)
    return false;

  const bool point = !clipped && rc.left == rc.right && rc.top == rc.bottom;
  if (point) {
    RECT doc = {0, 0, 0, 0};
    const bool valid =
        SUCCEEDED(pContextView->GetScreenExt(&doc)) && doc.right > doc.left &&
        doc.bottom > doc.top && rc.left >= doc.left && rc.left < doc.right &&
        rc.top >= doc.top && rc.top < doc.bottom;
    if (!valid)
      return false;
  }
  rc = PhysicalTextRect(pContextView, rc);
  if (point) {
    rc.bottom = rc.top + 1;
  } else {
    if (rc.right < rc.left)
      rc.right = rc.left;
    if (rc.bottom <= rc.top)
      rc.bottom = rc.top + 24;
  }

  // 组合刚建立/布局尚未更新时，Edit 控件的 GetTextExt 偶发返回远在控件之外的旧坐标
  // （实测地址栏首键返回 y=223..253，而地址栏实际在 y=369..422，导致候选窗飞到窗口上方桌面）。
  // 结果必须落在当前 view 的 GetScreenExt 可视区域附近；越界时依次用选区矩形和系统光标矩形兜底。
  RECT viewScreen = {0, 0, 0, 0};
  const bool hasViewScreen =
      SUCCEEDED(pContextView->GetScreenExt(&viewScreen)) &&
      viewScreen.right > viewScreen.left && viewScreen.bottom > viewScreen.top;
  auto insideView = [&viewScreen, hasViewScreen](const RECT& r) -> bool {
    if (!hasViewScreen)
      return true;
    return r.left >= viewScreen.left - 32 && r.right <= viewScreen.right + 64 &&
           r.top >= viewScreen.top - 12 && r.bottom <= viewScreen.bottom + 32;
  };
  if (!insideView(rc)) {
    const RECT badRc = rc;
    bool fixed = false;
    if (selectionRange != nullptr) {
      RECT selRc = {0, 0, 0, 0};
      BOOL selClipped = FALSE;
      if (SUCCEEDED(pContextView->GetTextExt(ec, selectionRange, &selRc,
                                            &selClipped))) {
        selRc = PhysicalTextRect(pContextView, selRc);
        if (selRc.right <= selRc.left)
          selRc.right = selRc.left + 2;
        if (selRc.bottom <= selRc.top)
          selRc.bottom = selRc.top + 24;
        if (insideView(selRc)) {
          rc = selRc;
          fixed = true;
        }
      }
    }
    if (!fixed) {
      GUITHREADINFO gti = {};
      gti.cbSize = sizeof(gti);
      if (::GetGUIThreadInfo(::GetCurrentThreadId(), &gti) != FALSE &&
          gti.hwndCaret != NULL) {
        POINT pt = {gti.rcCaret.left, gti.rcCaret.top};
        if (::ClientToScreen(gti.hwndCaret, &pt)) {
          ::LogicalToPhysicalPointForPerMonitorDPI(gti.hwndCaret, &pt);
          RECT caretRc = {pt.x, pt.y, pt.x + 2,
                          pt.y + (gti.rcCaret.bottom > gti.rcCaret.top
                                      ? gti.rcCaret.bottom - gti.rcCaret.top
                                      : 24)};
          if (insideView(caretRc)) {
            rc = caretRc;
            fixed = true;
          }
        }
      }
    }
    TSFLog("extent fallback fixed=%d raw=[%ld,%ld,%ld,%ld] view=[%ld,%ld,%ld,%ld] "
           "new=[%ld,%ld,%ld,%ld]",
           fixed ? 1 : 0, badRc.left, badRc.top, badRc.right, badRc.bottom,
           viewScreen.left, viewScreen.top, viewScreen.right, viewScreen.bottom,
           rc.left, rc.top, rc.right, rc.bottom);
  }

  if (_cand && _cand->style().enhanced_position) {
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
  outRc = rc;
  return true;
}

/* 布局变化时只刷新光标矩形，不卡候选内容刷新。 */
class CGetTextExtentEditSession : public CEditSession {
 public:
  CGetTextExtentEditSession(com_ptr<HRimeTSF> pTextService,
                            com_ptr<ITfContext> pContext)
      : CEditSession(pTextService, pContext) {}

  STDMETHODIMP DoEditSession(TfEditCookie ec) {
    RECT rc = {0, 0, 0, 0};
    if (_pTextService && _pTextService->_QueryTextExtent(ec, _pContext, rc))
      _pTextService->_SetCompositionPosition(rc);
    return S_OK;
  }
};

BOOL HRimeTSF::_UpdateCompositionWindow(com_ptr<ITfContext> pContext) {
  if (!pContext)
    return FALSE;
  com_ptr<CGetTextExtentEditSession> pEditSession;
  pEditSession.Attach(new CGetTextExtentEditSession(this, pContext));
  if (pEditSession == NULL)
    return FALSE;
  HRESULT hr = E_FAIL;
  HRESULT req = pContext->RequestEditSession(
      _tfClientId, pEditSession, TF_ES_ASYNC | TF_ES_READ, &hr);
  return SUCCEEDED(req) && SUCCEEDED(hr);
}

void HRimeTSF::_SetCompositionPosition(const RECT& rc) {
  if (!_fCUASWorkaroundTested) {
    _fCUASWorkaroundTested = TRUE;
    if (rc.top == rc.bottom)
      _fCUASWorkaroundEnabled = TRUE;
  }
  if (_cand)
    _cand->UpdateInputPosition(rc);
}

/* 以下 Inline 系列必须在已持有 pContext 写锁 ec 的 DoEditSession 内调用。 */

BOOL HRimeTSF::_StartCompositionInline(TfEditCookie ec, ITfContext* pContext) {
  if (pContext == NULL)
    return FALSE;
  if (_pComposition != nullptr)
    return TRUE;

  com_ptr<ITfInsertAtSelection> pInsertAtSelection;
  if (FAILED(pContext->QueryInterface(IID_ITfInsertAtSelection,
                                     (LPVOID*)&pInsertAtSelection)) ||
      pInsertAtSelection == nullptr) {
    LogCompositionFailure("start: ITfInsertAtSelection", E_NOINTERFACE);
    return FALSE;
  }
  com_ptr<ITfRange> pRangeComposition;
  HRESULT hr = pInsertAtSelection->InsertTextAtSelection(
      ec, TF_IAS_QUERYONLY, NULL, 0, &pRangeComposition);
  if (FAILED(hr) || pRangeComposition == nullptr) {
    LogCompositionFailure("start: InsertTextAtSelection", hr);
    return FALSE;
  }

  com_ptr<ITfContextComposition> pContextComposition;
  if (FAILED(pContext->QueryInterface(IID_ITfContextComposition,
                                     (LPVOID*)&pContextComposition)) ||
      pContextComposition == nullptr)
    return FALSE;
  com_ptr<ITfComposition> pComposition;
  hr = pContextComposition->StartComposition(ec, pRangeComposition, this,
                                             &pComposition);
  if (FAILED(hr) || pComposition == nullptr) {
    LogCompositionFailure("start: StartComposition", hr);
    return FALSE;
  }

  _SetComposition(pComposition);
  _pCompositionContext = pContext;
  TF_SELECTION tfSelection = {};
  pRangeComposition->Collapse(ec, TF_ANCHOR_END);
  tfSelection.range = pRangeComposition;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;
  pContext->SetSelection(ec, 1, &tfSelection);
  return TRUE;
}

void HRimeTSF::_EndCompositionInline(TfEditCookie ec,
                                     ITfContext* pContext,
                                     BOOL clear,
                                     BOOL endUI) {
  com_ptr<ITfComposition> comp = _pComposition;
  if (endUI && _cand)
    _cand->EndUI();
  if (comp == nullptr)
    return;

  if (pContext)
    _ClearCompositionDisplayAttributes(ec, pContext);

  com_ptr<ITfRange> pCompositionRange;
  if (clear && SUCCEEDED(comp->GetRange(&pCompositionRange)) &&
      pCompositionRange != nullptr) {
    pCompositionRange->SetText(ec, 0, L"", 0);
  }

  // 先摘除本地指针再 EndComposition：宿主同步回调 OnCompositionTerminated
  // 时不会把它当成外部异常终止。
  if (_IsCurrentComposition(comp))
    _FinalizeComposition();
  comp->EndComposition(ec);
}

BOOL HRimeTSF::_ShowInlinePreeditInline(TfEditCookie ec,
                                        ITfContext* pContext,
                                        const hrime::Context& context) {
  if (_pComposition == nullptr || pContext == NULL)
    return FALSE;
  com_ptr<ITfRange> pRangeComposition;
  if (FAILED(_pComposition->GetRange(&pRangeComposition)) ||
      pRangeComposition == nullptr)
    return FALSE;

  const std::wstring& preedit = context.preedit.str;
  if (FAILED(pRangeComposition->SetText(
          ec, 0, preedit.c_str(), static_cast<LONG>(preedit.length())))) {
    LogCompositionFailure("preedit: SetText", E_FAIL);
    return FALSE;
  }

  int sel_cursor = -1;
  for (size_t i = 0; i < context.preedit.attributes.size(); i++) {
    if (context.preedit.attributes[i].type == hrime::HIGHLIGHTED) {
      sel_cursor = context.preedit.attributes[i].range.cursor;
      break;
    }
  }

  _SetCompositionDisplayAttributes(ec, pContext, pRangeComposition);

  LONG cch = 0;
  TF_SELECTION tfSelection = {};
  if (sel_cursor <= 0) {
    if (sel_cursor < 0)
      pRangeComposition->Collapse(ec, TF_ANCHOR_END);
    else
      pRangeComposition->Collapse(ec, TF_ANCHOR_START);
  } else {
    pRangeComposition->Collapse(ec, TF_ANCHOR_START);
    pRangeComposition->ShiftStart(ec, sel_cursor, &cch, NULL);
  }
  tfSelection.range = pRangeComposition;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;
  pContext->SetSelection(ec, 1, &tfSelection);
  return TRUE;
}

BOOL HRimeTSF::_InsertTextInline(TfEditCookie ec,
                                 ITfContext* pContext,
                                 const std::wstring& rawText) {
  if (_pComposition == nullptr || pContext == NULL)
    return FALSE;
  com_ptr<ITfRange> pRange;
  if (FAILED(_pComposition->GetRange(&pRange)) || pRange == nullptr)
    return FALSE;

  const bool auto_pair =
      _cand && _cand->style().auto_pair && !_IsPairBlockedApp();
  std::wstring text = rawText;
  bool caret_between = false;
  bool eat_close = false;

  if (auto_pair && text.length() == 1) {
    const wchar_t ch = text[0];
    const wchar_t close = AutoPairCloseOf(ch);
    if (close) {
      text.append(1, close);
      caret_between = true;
      _SetAutoPairPending(close);
    } else if (IsAutoPairClose(ch)) {
      wchar_t previous = 0;
      if (_TakeAutoPairPending(ch) &&
          PreviousChar(ec, pRange, &previous) &&
          previous == AutoPairOpenOf(ch)) {
        eat_close = true;
        text.clear();
      }
    }
  }
  if (!caret_between && !eat_close)
    _ClearAutoPairPending();

  if (!text.empty()) {
    if (FAILED(pRange->SetText(ec, 0, text.c_str(),
                               static_cast<LONG>(text.length())))) {
      LogCompositionFailure("commit: SetText", E_FAIL);
      return FALSE;
    }
  }

  if (caret_between) {
    com_ptr<ITfRange> inner;
    LONG shifted = 0;
    if (SUCCEEDED(pRange->Clone(&inner)) && inner != nullptr &&
        SUCCEEDED(inner->Collapse(ec, TF_ANCHOR_START)) &&
        SUCCEEDED(inner->ShiftEnd(ec, 1, &shifted, NULL)) && shifted == 1) {
      pRange = inner;
    }
  } else {
    pRange->Collapse(ec, TF_ANCHOR_END);
  }

  TF_SELECTION tfSelection = {};
  tfSelection.range = pRange;
  tfSelection.style.ase = TF_AE_NONE;
  tfSelection.style.fInterimChar = FALSE;
  pContext->SetSelection(ec, 1, &tfSelection);
  return TRUE;
}

BOOL HRimeTSF::_InsertCommittedText(TfEditCookie ec,
                                    ITfContext* pContext,
                                    const std::wstring& text) {
  if (pContext == NULL || text.empty())
    return FALSE;
  com_ptr<ITfInsertAtSelection> pInsertAtSelection;
  if (FAILED(pContext->QueryInterface(IID_ITfInsertAtSelection,
                                      (LPVOID*)&pInsertAtSelection)) ||
      pInsertAtSelection == nullptr) {
    LogCompositionFailure("commit: ITfInsertAtSelection", E_NOINTERFACE);
    return FALSE;
  }
  com_ptr<ITfRange> pRange;
  // 直接按已提交文本插入（flags=0 非 QUERYONLY），不包一层 ITfComposition，
  // 避免 Explorer 搜索框把空/临时组合当成异常编辑清掉。
  HRESULT hr = pInsertAtSelection->InsertTextAtSelection(
      ec, 0, text.c_str(), static_cast<LONG>(text.length()), &pRange);
  if (FAILED(hr)) {
    LogCompositionFailure("commit: InsertTextAtSelection", hr);
    return FALSE;
  }
  if (pRange != nullptr) {
    pRange->Collapse(ec, TF_ANCHOR_END);
    TF_SELECTION tfSelection = {};
    tfSelection.range = pRange;
    tfSelection.style.ase = TF_AE_NONE;
    tfSelection.style.fInterimChar = FALSE;
    pContext->SetSelection(ec, 1, &tfSelection);
  }
  return TRUE;
}

bool HRimeTSF::_IsInlinePreeditActive(const hrime::UIStyle& style,
                                      bool config_inline_preedit) const {
  return config_inline_preedit && style.inline_preedit &&
         style.layout_type != hrime::UIStyle::LAYOUT_VERTICAL_FULLSCREEN &&
         style.layout_type != hrime::UIStyle::LAYOUT_HORIZONTAL_FULLSCREEN &&
         style.layout_type != hrime::UIStyle::LAYOUT_VERTICAL_TEXT_FULLSCREEN;
}

void HRimeTSF::_FinalizeComposition() {
  _pComposition = nullptr;
  _pCompositionContext = nullptr;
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

// 自动补出来的那一对只认紧接着的下一次提交，超过一分钟当过期。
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
