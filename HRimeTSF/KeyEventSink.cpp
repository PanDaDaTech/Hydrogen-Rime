#include "stdafx.h"
#include "HRimeIPC.h"
#include "HRimeTSF.h"
#include <KeyEvent.h>
#include "CandidateList.h"

static hrime::KeyEvent prevKeyEvent;
static BOOL prevfEaten = FALSE;
static int keyCountToSimulate = 0;

static bool IsContextWritable(ITfContext* context) {
  if (!context)
    return false;
  TF_STATUS status = {};
  if (FAILED(context->GetStatus(&status)))
    return false;
  return (status.dwDynamicFlags & TF_SD_READONLY) == 0;
}

// 按键诊断日志限流：每个宿主进程最多每 2 秒记一条。
static void LogKeyEvent(WPARAM wParam, int state) {
  static DWORD last_log = 0;
  DWORD now = GetTickCount();
  if (last_log != 0 && now - last_log < 2000)
    return;
  last_log = now;
  TSFLog("key w=0x%x state=%d", (unsigned)wParam, state);
}

void HRimeTSF::_ProcessKeyEvent(ITfContext* pContext,
                                WPARAM wParam,
                                LPARAM lParam,
                                BOOL* pfEaten) {
  // when _IsKeyboardDisabled don't eat the key,
  // when keyboard closable and keyboard closed, don't eat the key
  if ((_isToOpenClose && !_IsKeyboardOpen()) || _IsKeyboardDisabled()) {
    *pfEaten = FALSE;
    LogKeyEvent(wParam, 0);
    return;
  }

  // if server connection is Not OK, don't eat it.
  if (!_EnsureServerConnected()) {
    *pfEaten = FALSE;
    LogKeyEvent(wParam, 1);
    return;
  }
  hrime::KeyEvent ke;
  GetKeyboardState(_lpbKeyState);
  if (!ConvertKeyEvent(static_cast<UINT>(wParam), lParam, _lpbKeyState, ke)) {
    /* Unknown key event */
    *pfEaten = FALSE;
  } else {
    // cheet key code when vertical auto reverse happened, swap up and down
    if (_cand->GetIsReposition()) {
      if (ke.keycode == ibus::Up)
        ke.keycode = ibus::Down;
      else if (ke.keycode == ibus::Down)
        ke.keycode = ibus::Up;
    }
    bool sentKey = false;
    if (!keyCountToSimulate) {
      *pfEaten = (BOOL)m_client.ProcessKeyEvent(ke);
      sentKey = true;
    }

    if (ke.keycode == ibus::Caps_Lock) {
      if (prevKeyEvent.keycode == ibus::Caps_Lock && prevfEaten == TRUE &&
          (ke.mask & ibus::RELEASE_MASK) && (!keyCountToSimulate)) {
        if ((GetKeyState(VK_CAPITAL) & 0x01)) {
          if (_committed || (!*pfEaten && _status.composing)) {
            keyCountToSimulate = 2;
            INPUT inputs[2];
            inputs[0].type = INPUT_KEYBOARD;
            inputs[0].ki = {VK_CAPITAL, 0, 0, 0, 0};
            inputs[1].type = INPUT_KEYBOARD;
            inputs[1].ki = {VK_CAPITAL, 0, KEYEVENTF_KEYUP, 0, 0};
            ::SendInput(sizeof(inputs) / sizeof(INPUT), inputs, sizeof(INPUT));
          }
        }
        *pfEaten = TRUE;
      }
      if (keyCountToSimulate)
        keyCountToSimulate--;
    }

    if (sentKey && _CaptureResponse(pContext))
      _UpdateComposition(pContext);

    prevfEaten = *pfEaten;
    prevKeyEvent = ke;
    LogKeyEvent(wParam, *pfEaten ? 2 : 3);
  }
}

STDMETHODIMP HRimeTSF::OnSetFocus(BOOL fForeground) {
  static DWORD s_lastFocusLog = 0;
  const DWORD now = GetTickCount();
  if (now - s_lastFocusLog >= 2000) {
    s_lastFocusLog = now;
    TSFLog("tsf focus fg=%d composing=%d", fForeground ? 1 : 0,
           _status.composing ? 1 : 0);
  }
  if (fForeground) {
    m_client.FocusIn();
  } else {
    _lastTestDownValid = FALSE;
    _lastTestUpValid = FALSE;
    m_client.FocusOut();
    _AbortComposition();
  }

  return S_OK;
}

// 部分宿主只发 OnTestKeyDown（不发 OnKeyDown），部分只发 OnKeyDown，
// 也有同一物理按键连发多次 OnTestKeyDown（如 Word）。
// 因此不能靠“OnKeyDown 一定会来清 pending 标志”去重，否则会连吞后续按键。
// 这里按实例记录最近一次 TestKeyDown 的 (vk, lParam, tick, eaten)：
// - 15ms 内同 (vk, lParam) 的重复 TestKeyDown 视为同一次事件的重入查询，直接复用结果；
// - 随后的 OnKeyDown 若与刚消费的 TestKeyDown 对应（200ms 内同 vk+lParam），
//   沿用同一次处理结果（包括未吞 FALSE），避免二次发给服务端；
// - 其它情况一律正常处理，绝不因前一个按键未配对而吞掉新按键或 rollover 输入。

STDMETHODIMP HRimeTSF::OnTestKeyDown(ITfContext* pContext,
                                     WPARAM wParam,
                                     LPARAM lParam,
                                     BOOL* pfEaten) {
  if (!IsContextWritable(pContext)) {
    _lastTestDownValid = FALSE;
    *pfEaten = FALSE;
    return S_OK;
  }
  const DWORD now = GetTickCount();
  if (_lastTestDownValid && _lastTestDownVk == wParam &&
      _lastTestDownLParam == lParam && now - _lastTestDownTick < 15) {
    *pfEaten = _lastTestDownEaten;
    return S_OK;
  }
  _lastTestUpValid = FALSE;
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _lastTestDownVk = wParam;
  _lastTestDownLParam = lParam;
  _lastTestDownTick = now;
  _lastTestDownEaten = *pfEaten;
  _lastTestDownValid = TRUE;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyDown(ITfContext* pContext,
                                 WPARAM wParam,
                                 LPARAM lParam,
                                 BOOL* pfEaten) {
  if (!IsContextWritable(pContext)) {
    *pfEaten = FALSE;
    return S_OK;
  }
  const DWORD now = GetTickCount();
  if (_lastTestDownValid && _lastTestDownVk == wParam &&
      _lastTestDownLParam == lParam && now - _lastTestDownTick < 200) {
    *pfEaten = _lastTestDownEaten;
    // 消费掉配对标记：长按自动重复的下一个 KeyDown 必须正常发给服务端。
    _lastTestDownValid = FALSE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnTestKeyUp(ITfContext* pContext,
                                   WPARAM wParam,
                                   LPARAM lParam,
                                   BOOL* pfEaten) {
  if (!IsContextWritable(pContext)) {
    _lastTestUpValid = FALSE;
    *pfEaten = FALSE;
    return S_OK;
  }
  const DWORD now = GetTickCount();
  if (_lastTestUpValid && _lastTestUpVk == wParam &&
      _lastTestUpLParam == lParam && now - _lastTestUpTick < 15) {
    *pfEaten = _lastTestUpEaten;
    return S_OK;
  }
  _lastTestDownValid = FALSE;
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _lastTestUpVk = wParam;
  _lastTestUpLParam = lParam;
  _lastTestUpTick = now;
  _lastTestUpEaten = *pfEaten;
  _lastTestUpValid = TRUE;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyUp(ITfContext* pContext,
                               WPARAM wParam,
                               LPARAM lParam,
                               BOOL* pfEaten) {
  if (!IsContextWritable(pContext)) {
    *pfEaten = FALSE;
    return S_OK;
  }
  const DWORD now = GetTickCount();
  if (_lastTestUpValid && _lastTestUpVk == wParam &&
      _lastTestUpLParam == lParam && now - _lastTestUpTick < 200) {
    *pfEaten = _lastTestUpEaten;
    _lastTestUpValid = FALSE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnPreservedKey(ITfContext* pContext,
                                      REFGUID rguid,
                                      BOOL* pfEaten) {
  *pfEaten = FALSE;
  return S_OK;
}

BOOL HRimeTSF::_InitKeyEventSink() {
  com_ptr<ITfKeystrokeMgr> pKeystrokeMgr;
  HRESULT hr;

  if (_pThreadMgr->QueryInterface(&pKeystrokeMgr) != S_OK)
    return FALSE;

  hr = pKeystrokeMgr->AdviseKeyEventSink(_tfClientId, (ITfKeyEventSink*)this,
                                         TRUE);

  return (hr == S_OK);
}

void HRimeTSF::_UninitKeyEventSink() {
  com_ptr<ITfKeystrokeMgr> pKeystrokeMgr;

  if (_pThreadMgr->QueryInterface(&pKeystrokeMgr) != S_OK)
    return;

  pKeystrokeMgr->UnadviseKeyEventSink(_tfClientId);
}

BOOL HRimeTSF::_InitPreservedKey() {
  return TRUE;
#if 0
	com_ptr<ITfKeystrokeMgr> pKeystrokeMgr;
	if (_pThreadMgr->QueryInterface(pKeystrokeMgr.GetAddressOf()) != S_OK)
	{
		return FALSE;
	}
	TF_PRESERVEDKEY preservedKeyImeMode;

	/* Define SHIFT ONLY for now */
	preservedKeyImeMode.uVKey = VK_SHIFT;
	preservedKeyImeMode.uModifiers = TF_MOD_ON_KEYUP;

	auto hr = pKeystrokeMgr->PreserveKey(
		_tfClientId,
		GUID_IME_MODE_PRESERVED_KEY,
		&preservedKeyImeMode, L"", 0);
	
	return SUCCEEDED(hr);
#endif
}

void HRimeTSF::_UninitPreservedKey() {}
