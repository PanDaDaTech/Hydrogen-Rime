#include "stdafx.h"
#include "HRimeIPC.h"
#include "HRimeTSF.h"
#include <KeyEvent.h>
#include "CandidateList.h"

static hrime::KeyEvent prevKeyEvent;
static BOOL prevfEaten = FALSE;
static int keyCountToSimulate = 0;
static WPARAM s_lastTestDownVk = 0;
static DWORD s_lastTestDownTick = 0;
static WPARAM s_lastTestUpVk = 0;
static DWORD s_lastTestUpTick = 0;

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
  if (fForeground)
    m_client.FocusIn();
  else {
    m_client.FocusOut();
    _AbortComposition();
  }

  return S_OK;
}

// 部分程序只发 OnKeyDown 或对同一按键发多次 OnTestKeyDown：
// 用 _fTestKeyDownPending 去重，保证同一按键只发给服务端一次。

STDMETHODIMP HRimeTSF::OnTestKeyDown(ITfContext* pContext,
                                     WPARAM wParam,
                                     LPARAM lParam,
                                     BOOL* pfEaten) {
  _fTestKeyUpPending = FALSE;
  if (!IsContextWritable(pContext)) {
    *pfEaten = FALSE;
    return S_OK;
  }
  if (_fTestKeyDownPending) {
    *pfEaten = TRUE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  s_lastTestDownVk = wParam;
  s_lastTestDownTick = GetTickCount();
  if (*pfEaten)
    _fTestKeyDownPending = TRUE;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyDown(ITfContext* pContext,
                                 WPARAM wParam,
                                 LPARAM lParam,
                                 BOOL* pfEaten) {
  _fTestKeyUpPending = FALSE;
  if (!IsContextWritable(pContext)) {
    _fTestKeyDownPending = FALSE;
    *pfEaten = FALSE;
    return S_OK;
  }
  if (_fTestKeyDownPending) {
    _fTestKeyDownPending = FALSE;
    *pfEaten = TRUE;
  } else if (s_lastTestDownVk == wParam &&
             GetTickCount() - s_lastTestDownTick < 500) {
    // 同一按键刚在 OnTestKeyDown 处理过且未被吞，不再二次发给服务端。
    *pfEaten = FALSE;
  } else {
    _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  }
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnTestKeyUp(ITfContext* pContext,
                                   WPARAM wParam,
                                   LPARAM lParam,
                                   BOOL* pfEaten) {
  _fTestKeyDownPending = FALSE;
  if (!IsContextWritable(pContext)) {
    *pfEaten = FALSE;
    return S_OK;
  }
  if (_fTestKeyUpPending) {
    *pfEaten = TRUE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  s_lastTestUpVk = wParam;
  s_lastTestUpTick = GetTickCount();
  if (*pfEaten)
    _fTestKeyUpPending = TRUE;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyUp(ITfContext* pContext,
                               WPARAM wParam,
                               LPARAM lParam,
                               BOOL* pfEaten) {
  _fTestKeyDownPending = FALSE;
  if (!IsContextWritable(pContext)) {
    _fTestKeyUpPending = FALSE;
    *pfEaten = FALSE;
    return S_OK;
  }
  if (_fTestKeyUpPending) {
    _fTestKeyUpPending = FALSE;
    *pfEaten = TRUE;
  } else if (s_lastTestUpVk == wParam &&
             GetTickCount() - s_lastTestUpTick < 500) {
    *pfEaten = FALSE;
  } else {
    _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  }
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
