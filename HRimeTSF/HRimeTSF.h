#pragma once

#include "Globals.h"
#include <HRimeIPC.h>
#include <HRimeIPCData.h>
#include <deque>
#include <mutex>

// 诊断日志（追加写 %TEMP%\\hrime_tsf.log），实现见 HRimeTSF.cpp。
void TSFLog(const char* fmt, ...);

class CCandidateList;
class CLangBarItemButton;
class CCompartmentEventSink;

class HRimeTSF : public ITfTextInputProcessorEx,
                 public ITfThreadMgrEventSink,
                 public ITfTextEditSink,
                 public ITfTextLayoutSink,
                 public ITfKeyEventSink,
                 public ITfCompositionSink,
                 public ITfThreadFocusSink,
                 public ITfActiveLanguageProfileNotifySink,
                 public ITfEditSession,
                 public ITfDisplayAttributeProvider {
 public:
  HRimeTSF();
  ~HRimeTSF();

  /* IUnknown */
  STDMETHODIMP QueryInterface(REFIID riid, void** ppvObject);
  STDMETHODIMP_(ULONG) AddRef();
  STDMETHODIMP_(ULONG) Release();

  /* ITfTextInputProcessor */
  STDMETHODIMP Activate(ITfThreadMgr* pThreadMgr, TfClientId tfClientId);
  STDMETHODIMP Deactivate();

  /* ITfTextInputProcessorEx */
  STDMETHODIMP ActivateEx(ITfThreadMgr* pThreadMgr,
                          TfClientId tfClientId,
                          DWORD dwFlags);

  /* ITfThreadMgrEventSink */
  STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr* pDocMgr);
  STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr* pDocMgr);
  STDMETHODIMP OnSetFocus(ITfDocumentMgr* pDocMgrFocus,
                          ITfDocumentMgr* pDocMgrPrevFocus);
  STDMETHODIMP OnPushContext(ITfContext* pContext);
  STDMETHODIMP OnPopContext(ITfContext* pContext);

  /* ITfTextEditSink */
  STDMETHODIMP OnEndEdit(ITfContext* pic,
                         TfEditCookie ecReadOnly,
                         ITfEditRecord* pEditRecord);

  /* ITfTextLayoutSink */
  STDMETHODIMP OnLayoutChange(ITfContext* pContext,
                              TfLayoutCode lcode,
                              ITfContextView* pContextView);

  /* ITfKeyEventSink */
  STDMETHODIMP OnSetFocus(BOOL fForeground);
  STDMETHODIMP OnTestKeyDown(ITfContext* pContext,
                             WPARAM wParam,
                             LPARAM lParam,
                             BOOL* pfEaten);
  STDMETHODIMP OnKeyDown(ITfContext* pContext,
                         WPARAM wParam,
                         LPARAM lParam,
                         BOOL* pfEaten);
  STDMETHODIMP OnTestKeyUp(ITfContext* pContext,
                           WPARAM wParam,
                           LPARAM lParam,
                           BOOL* pfEaten);
  STDMETHODIMP OnKeyUp(ITfContext* pContext,
                       WPARAM wParam,
                       LPARAM lParam,
                       BOOL* pfEaten);
  STDMETHODIMP OnPreservedKey(ITfContext* pContext,
                              REFGUID rguid,
                              BOOL* pfEaten);

  // ITfThreadFocusSink
  STDMETHODIMP OnSetThreadFocus();
  STDMETHODIMP OnKillThreadFocus();

  /* ITfCompositionSink */
  STDMETHODIMP OnCompositionTerminated(TfEditCookie ecWrite,
                                       ITfComposition* pComposition);

  /* ITfEditSession */
  STDMETHODIMP DoEditSession(TfEditCookie ec);

  /* ITfActiveLanguageProfileNotifySink */
  STDMETHODIMP OnActivated(REFCLSID clsid,
                           REFGUID guidProfile,
                           BOOL isActivated);

  // ITfDisplayAttributeProvider
  STDMETHODIMP EnumDisplayAttributeInfo(
      __RPC__deref_out_opt IEnumTfDisplayAttributeInfo** ppEnum);
  STDMETHODIMP GetDisplayAttributeInfo(
      __RPC__in REFGUID guidInfo,
      __RPC__deref_out_opt ITfDisplayAttributeInfo** ppInfo);

  ///* ITfCompartmentEventSink */
  // STDMETHODIMP OnChange(_In_ REFGUID guid);

  /* Compartments */
  BOOL _IsKeyboardDisabled();
  BOOL _IsKeyboardOpen();
  HRESULT _SetKeyboardOpen(BOOL fOpen);
  HRESULT _GetCompartmentDWORD(DWORD& value, const GUID guid);
  HRESULT _SetCompartmentDWORD(const DWORD& value, const GUID guid);

  /* Composition */
  // 通过队列提交一次结束本地 TSF 组合的请求（不在只读回调里直接写文本）。
  void _EndComposition(com_ptr<ITfContext> pContext,
                       BOOL clear,
                       BOOL endUI = TRUE);
  void _UpdateComposition(com_ptr<ITfContext> pContext);
  BOOL _IsComposing();
  BOOL _IsCurrentComposition(ITfComposition* pComposition);
  void _SetComposition(com_ptr<ITfComposition> pComposition);
  void _SetCompositionPosition(const RECT& rc);
  bool _QueryTextExtent(TfEditCookie ec, ITfContext* pContext, RECT& rc);

  /* 标点配对：插入会话写入前后各问一次，见 Composition.cpp */
  bool _TakeAutoPairPending(wchar_t close);
  void _SetAutoPairPending(wchar_t close);
  void _ClearAutoPairPending();
  BOOL _UpdateCompositionWindow(com_ptr<ITfContext> pContext);
  void _FinalizeComposition();
  void _AbortComposition(bool clear = true);

  /* Language bar */
  HWND _GetFocusedContextWindow();
  void _HandleLangBarMenuSelect(UINT wID);

  /* IPC */
  bool _EnsureServerConnected();
  /* Make sure a HRimeServer process exists (rate-limited, non-blocking) */
  void _EnsureServerRunning();

  /* UI */
  void _UpdateUI(const hrime::Context& ctx, const hrime::Status& status);
  void _StartUI();
  void _EndUI();
  void _ShowUI();
  void _HideUI();
  com_ptr<ITfContext> _GetUIContextDocument();

  /* Display Attribute */
  void _ClearCompositionDisplayAttributes(TfEditCookie ec,
                                          _In_ ITfContext* pContext);
  BOOL _SetCompositionDisplayAttributes(TfEditCookie ec,
                                        _In_ ITfContext* pContext,
                                        ITfRange* pRangeComposition);
  BOOL _InitDisplayAttributeGuidAtom();

  com_ptr<ITfThreadMgr> _GetThreadMgr() { return _pThreadMgr; }
  void HandleUICallback(size_t* const sel,
                        size_t* const hov,
                        bool* const next,
                        bool* const scroll_next);

 private:
  friend class CCandidateList;

  // 每次 IPC 后立即解析出的独立响应快照；写入会话只消费这里的快照，
  // 不再异步回读管道缓冲区（避免快速打字时多条响应互相覆盖）。
  struct PendingResponse {
    std::shared_ptr<hrime::Context> context;
    hrime::Status status;
    hrime::UIStyle style;
    bool inline_preedit = false;
    std::wstring commit;
    com_ptr<ITfContext> tsf_context;
    // Explorer 搜索框专用：拼音只画在候选窗顶部，不在宿主文本存储里建组合写拼音。
    bool non_inline_ui_preedit = false;
    bool force_end = false;
    bool clear_text = true;
  };

  bool _IsExplorerSearchContext(ITfContext* pContext);
  BOOL _InsertCommittedText(TfEditCookie ec,
                            ITfContext* pContext,
                            const std::wstring& text);
  bool _CaptureResponse(com_ptr<ITfContext> pContext);
  void _EnqueueForceEnd(com_ptr<ITfContext> pContext, bool clearText);
  void _ClearPendingResponses();
  com_ptr<ITfContext> _GetFocusContext();
  BOOL _StartCompositionInline(TfEditCookie ec, ITfContext* pContext);
  void _EndCompositionInline(TfEditCookie ec,
                             ITfContext* pContext,
                             BOOL clear,
                             BOOL endUI);
  BOOL _InsertTextInline(TfEditCookie ec,
                         ITfContext* pContext,
                         const std::wstring& text);
  BOOL _ShowInlinePreeditInline(TfEditCookie ec,
                                ITfContext* pContext,
                                const hrime::Context& context);
  bool _IsInlinePreeditActive(const hrime::UIStyle& style,
                              bool config_inline_preedit) const;

  /* ui callback functions private */
  void _SelectCandidateOnCurrentPage(const size_t index);
  void _HandleMouseHoverEvent(const size_t index);
  void _HandleMousePageEvent(bool* const nextPage, bool* const scrollNextPage);
  /* TSF Related */
  BOOL _InitThreadMgrEventSink();
  void _UninitThreadMgrEventSink();
  // ITfThreadFocusSink
  BOOL _InitThreadFocusSink();
  void _UninitThreadFocusSink();
  DWORD _dwThreadFocusSinkCookie;

  BOOL _InitTextEditSink(com_ptr<ITfDocumentMgr> pDocMgr);

  BOOL _InitKeyEventSink();
  void _UninitKeyEventSink();
  void _ProcessKeyEvent(ITfContext* pContext,
                        WPARAM wParam,
                        LPARAM lParam,
                        BOOL* pfEaten);

  BOOL _InitPreservedKey();
  void _UninitPreservedKey();

  BOOL _InitLanguageBar();
  void _UninitLanguageBar();
  void _UpdateLanguageBar(hrime::Status stat);
  void _ShowLanguageBar(BOOL show);
  void _EnableLanguageBar(BOOL enable);

  // 表格类程序里方向键是「确认并移动单元格」，配对后光标退不回中间，
  // 所以这些程序不做标点配对。
  bool _IsPairBlockedApp();

  // 上一次提交自动补了右括号，紧跟着再打同一个右括号时不该插第二个。
  wchar_t _autoPairPending = 0;
  DWORD _autoPairTick = 0;

  void _DeleteCandidateList();

  BOOL _InitCompartment();
  void _UninitCompartment();
  HRESULT _HandleCompartment(REFGUID guidCompartment);

  void _Reconnect();
  std::wstring _GetRootDir();

  bool isImmersive() const {
    return (_activateFlags & TF_TMF_IMMERSIVEMODE) != 0;
  }

  com_ptr<ITfThreadMgr> _pThreadMgr;
  TfClientId _tfClientId;
  DWORD _dwThreadMgrEventSinkCookie;

  com_ptr<ITfContext> _pTextEditSinkContext;
  DWORD _dwTextEditSinkCookie, _dwTextLayoutSinkCookie;
  BYTE _lpbKeyState[256];
  // 实例内物理按键配对去重：OnTestKeyDown 处理后记下 (vk, 结果)，随后的 OnKeyDown
  // 只复用结果而不再重发给 Rime（即使未吞键也不重发）；keyUp 到来或超时自动清除标记，
  // 宿主只发 OnTestKeyDown 也绝不会卡死吞后续键。
  WPARAM _testDownVk = 0;
  BOOL _testDownEaten = FALSE;
  DWORD _testDownTick = 0;
  bool _testDownValid = false;
  // keyup 重复回调去重（20ms 内同 vk 的重复抬起回调只送一次给 Rime）。
  WPARAM _lastUpVk = 0;
  DWORD _lastUpTick = 0;
  bool _lastUpValid = false;
  // 最近一次 DoEditSession 写完组合/光标的时间戳：豁免紧随其后的宿主 OnEndEdit 自触发中止。
  DWORD _lastInternalEditTick = 0;

  com_ptr<ITfContext> _pEditSessionContext;

  com_ptr<CCompartmentEventSink> _pKeyboardCompartmentSink;
  com_ptr<CCompartmentEventSink> _pConvertionCompartmentSink;

  com_ptr<ITfComposition> _pComposition;
  // 记录当前 TSF 组合所属的 ITfContext，避免跨输入框（地址栏/搜索栏）复用组合 range。
  com_ptr<ITfContext> _pCompositionContext;

  com_ptr<CLangBarItemButton> _pLangBarButton;

  com_ptr<CCandidateList> _cand;

  LONG _cRef;  // COM ref count

  /* CUAS Candidate Window Position Workaround */
  BOOL _fCUASWorkaroundTested, _fCUASWorkaroundEnabled;

  /* HRime Related */
  hrime::Client m_client;
  DWORD _activateFlags;

  /* IME status */
  hrime::Status _status;

  // guidatom for the display attibute.
  TfGuidAtom _gaDisplayAttributeInput;
  BOOL _committed = false;
  BOOL _isToOpenClose = false;

  std::mutex _pendingMutex;
  std::deque<PendingResponse> _pendingResponses;
  bool _editSessionQueued = false;
  com_ptr<ITfContext> _sessionContext;
};
