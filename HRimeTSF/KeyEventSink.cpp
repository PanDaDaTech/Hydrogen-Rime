#include "stdafx.h"
#include "HRimeIPC.h"
#include "HRimeTSF.h"
#include <KeyEvent.h>
#include "CandidateList.h"

static hrime::KeyEvent prevKeyEvent;
static BOOL prevfEaten = FALSE;
static int keyCountToSimulate = 0;
static long long NowMicroseconds() {
  static LARGE_INTEGER freq = []() {
    LARGE_INTEGER f = {};
    QueryPerformanceFrequency(&f);
    return f;
  }();
  LARGE_INTEGER counter = {};
  QueryPerformanceCounter(&counter);
  return (long long)((counter.QuadPart * 1000000LL) / freq.QuadPart);
}

// 同一物理按键的重复 TSF 回调（宿主在同一调用栈连调 OnTestKeyDown/OnKeyDown）
// 间隔在毫秒级以内；按住自动重复间隔 >=25~30ms。20ms 窗口既去重又不会误吞连发，
// 也不需要靠后续 OnKeyDown 清 pending 标志，宿主只发 OnTestKeyDown 也绝不卡死。
static bool DedupKeyCallback(long long& tickUs,
                             WPARAM& lastVk,
                             LPARAM& lastLp,
                             BOOL& lastEaten,
                             WPARAM wParam,
                             LPARAM lParam,
                             BOOL* pfEaten) {
  const long long now = NowMicroseconds();
  if (tickUs != 0 && now - tickUs < 20000 && lastVk == wParam &&
      lastLp == lParam) {
    *pfEaten = lastEaten;
    return true;
  }
  tickUs = now;
  lastVk = wParam;
  lastLp = lParam;
  lastEaten = *pfEaten;  // 先占位，_ProcessKeyEvent 后由调用方刷新
  return false;
}

// 按键诊断日志限流：250ms 一条，带线程 ID 便于区分 Explorer 多实例回调。
static void LogKeyEvent(WPARAM wParam, int state) {
  static DWORD last_log = 0;
  DWORD now = GetTickCount();
  if (last_log != 0 && now - last_log < 250)
    return;
  last_log = now;
  TSFLog("key w=0x%x state=%d tid=%lu", (unsigned)wParam, state,
         (unsigned long)GetCurrentThreadId());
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

// 宿主回调去重：20ms 内同 (vk, lParam) 的重复回调复用首次处理结果。

STDMETHODIMP HRimeTSF::OnTestKeyDown(ITfContext* pContext,
                                     WPARAM wParam,
                                     LPARAM lParam,
                                     BOOL* pfEaten) {
  if (DedupKeyCallback(_dedupDown.tick_us, _dedupDown.vk, _dedupDown.lp, _dedupDown.eaten, wParam, lParam, pfEaten)) {
    LogKeyEvent(wParam, 4);
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _dedupDown.eaten = *pfEaten;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyDown(ITfContext* pContext,
                                 WPARAM wParam,
                                 LPARAM lParam,
                                 BOOL* pfEaten) {
  if (DedupKeyCallback(_dedupDown.tick_us, _dedupDown.vk, _dedupDown.lp, _dedupDown.eaten, wParam, lParam, pfEaten)) {
    LogKeyEvent(wParam, 5);
    return S_OK;
  }
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _dedupDown.eaten = *pfEaten;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnTestKeyUp(ITfContext* pContext,
                                   WPARAM wParam,
                                   LPARAM lParam,
                                   BOOL* pfEaten) {
  if (DedupKeyCallback(_dedupUp.tick_us, _dedupUp.vk, _dedupUp.lp, _dedupUp.eaten, wParam, lParam, pfEaten))
    return S_OK;
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _dedupUp.eaten = *pfEaten;
  return S_OK;
}

STDMETHODIMP HRimeTSF::OnKeyUp(ITfContext* pContext,
                               WPARAM wParam,
                               LPARAM lParam,
                               BOOL* pfEaten) {
  if (DedupKeyCallback(_dedupUp.tick_us, _dedupUp.vk, _dedupUp.lp, _dedupUp.eaten, wParam, lParam, pfEaten))
    return S_OK;
  _ProcessKeyEvent(pContext, wParam, lParam, pfEaten);
  _dedupUp.eaten = *pfEaten;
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
