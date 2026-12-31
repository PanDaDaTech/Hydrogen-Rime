#include "stdafx.h"
#include "HRimeIPC.h"
#include "HRimeTSF.h"
#include <KeyEvent.h>
#include "CandidateList.h"

static hrime::KeyEvent prevKeyEvent;
static BOOL prevfEaten = FALSE;
static int keyCountToSimulate = 0;
static void LogCallback(const char* tag, WPARAM wParam, LPARAM lParam,
                        ITfContext* pContext, BOOL eaten) {
  TSFLog("cb %s vk=0x%x lp=0x%lx ctx=%p eat=%d tid=%lu", tag, (unsigned)wParam,
         (unsigned long)lParam, (void*)pContext, (int)eaten,
         (unsigned long)GetCurrentThreadId());
}

static bool IsModifierKey(WPARAM wParam) {
  return wParam == VK_SHIFT || wParam == VK_CONTROL || wParam == VK_MENU ||
         wParam == VK_CAPITAL || wParam == VK_LSHIFT || wParam == VK_RSHIFT ||
         wParam == VK_LCONTROL || wParam == VK_RCONTROL || wParam == VK_LMENU ||
         wParam == VK_RMENU;
}

void HRimeTSF::_ProcessKeyEvent(ITfContext* pContext,
                                WPARAM wParam,
                                LPARAM lParam,
                                BOOL* pfEaten) {
  // when _IsKeyboardDisabled don't eat the key,
  // when keyboard closable and keyboard closed, don't eat the key
  if ((_isToOpenClose && !_IsKeyboardOpen()) || _IsKeyboardDisabled()) {
    *pfEaten = FALSE;
    TSFLog("skip kbd-disabled/closed vk=0x%x", (unsigned)wParam);
    return;
  }

  // if server connection is Not OK, don't eat it.
  if (!_EnsureServerConnected()) {
    *pfEaten = FALSE;
    TSFLog("skip server-unreachable vk=0x%x", (unsigned)wParam);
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

    // 普通字母抬起 Rime 返回未处理且组合无变化：不再 GetResponseData/入队刷新 UI，
    // 避免每次按键附带一串 keyup 触发的重复 SetText 与候选窗 show/hide 抖动。
    const bool isKeyUp = (KeyInfo(lParam).isKeyUp != 0);
    if (sentKey && (!isKeyUp || *pfEaten || IsModifierKey(wParam))) {
      if (_CaptureResponse(pContext))
        _UpdateComposition(pContext);
    }

    prevfEaten = *pfEaten;
    prevKeyEvent = ke;
    TSFLog("key res vk=0x%x eaten=%d comp=%d tid=%lu", (unsigned)wParam,
           *pfEaten ? 1 : 0, _status.composing ? 1 : 0,
           (unsigned long)GetCurrentThreadId());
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

// 宿主回调去重（上游 _fTestKeyDownPending 的防卡死改进版）：
// - OnTestKeyDown 处理一次后标记已处理（无论 eaten 真假），紧随的 OnKeyDown 直接复用结果，
//   绝不把同一个字母再发给 Rime 一次；
// - 重复 OnTestKeyDown（非自动重复）在 250ms 内复用结果；
// - OnTestKeyUp/OnKeyUp 到来立即清除标记，并设 500ms 兜底超时，永不卡死。

STDMETHODIMP HRimeTSF::OnTestKeyDown(ITfContext* pContext,
                                     WPARAM wParam,
                                     LPARAM lParam,
                                     BOOL* pfEaten) {
  const bool prevDown = (lParam & 0x40000000) != 0;  // bit30=1 为长按自动重复
  LogCallback("td", wParam, lParam, pContext, 0);
  if (!prevDown && _testDownValid && _testDownVk == wParam &&
      GetTickCount() - _testDownTick < 250) {
    *pfEaten = _testDownEaten;
    LogCallback("td-dup", wParam, lParam, pContext, *pfEaten);
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _testDownValid = true;
  _testDownVk = wParam;
  _testDownEaten = *pfEaten;
  _testDownTick = GetTickCount();
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyDown(ITfContext* pContext,
                                 WPARAM wParam,
                                 LPARAM lParam,
                                 BOOL* pfEaten) {
  LogCallback("kd", wParam, lParam, pContext, 0);
  if (_testDownValid && _testDownVk == wParam &&
      GetTickCount() - _testDownTick < 500) {
    _testDownValid = false;
    *pfEaten = _testDownEaten;
    LogCallback("kd-pair", wParam, lParam, pContext, *pfEaten);
    return S_OK;
  }
  _testDownValid = false;
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnTestKeyUp(ITfContext* pContext,
                                   WPARAM wParam,
                                   LPARAM lParam,
                                   BOOL* pfEaten) {
  _testDownValid = false;
  LogCallback("tu", wParam, lParam, pContext, 0);
  if (_lastUpValid && _lastUpVk == wParam &&
      GetTickCount() - _lastUpTick < 20) {
    *pfEaten = FALSE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _lastUpValid = true;
  _lastUpVk = wParam;
  _lastUpTick = GetTickCount();
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyUp(ITfContext* pContext,
                               WPARAM wParam,
                               LPARAM lParam,
                               BOOL* pfEaten) {
  _testDownValid = false;
  LogCallback("ku", wParam, lParam, pContext, 0);
  if (_lastUpValid && _lastUpVk == wParam &&
      GetTickCount() - _lastUpTick < 20) {
    *pfEaten = FALSE;
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _lastUpValid = true;
  _lastUpVk = wParam;
  _lastUpTick = GetTickCount();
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
  TSFLog("AdviseKeyEventSink hr=0x%08lx tid=%lu", (unsigned long)hr,
         (unsigned long)GetCurrentThreadId());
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
