#include "stdafx.h"
#include "HRimeTSF.h"
#include "CandidateList.h"
#include "ResponseParser.h"

STDMETHODIMP HRimeTSF::DoEditSession(TfEditCookie ec) {
  // get commit string from server
  std::wstring commit;
  hrime::Config config;
  auto context = std::make_shared<hrime::Context>();
  hrime::ResponseParser parser(&commit, context.get(), &_status, &config,
                               &_cand->style());

  bool ok = m_client.GetResponseData(std::ref(parser));
  char commit8[64] = {0};
  if (!commit.empty()) {
    std::wstring cut = commit.substr(0, 16);
    WideCharToMultiByte(CP_UTF8, 0, cut.c_str(), (int)cut.size(), commit8,
                        (int)sizeof(commit8) - 1, nullptr, nullptr);
  }
  TSFLog("DoEditSession this=%p ok=%d comp=%d commit=%s cands=%u",
         (void*)this, ok ? 1 : 0, (int)_status.composing, commit8,
         (unsigned)context->cinfo.candies.size());

  if (!config.toolbar_mode.empty())
    _toolbar_mode = config.toolbar_mode;
  _UpdateLanguageBar(_status);

  bool compositionEnded = false;
  if (ok && _status.composing) {
    _pendingUIContext = context;
    _pendingUIStatus = _status;
    _hasPendingUI = true;
  }
  if (ok) {
    compositionEnded = false;
    if (!commit.empty()) {
      // For auto-selecting, commit and preedit can both exist.
      // Commit the old TSF composition. If Rime immediately has a new
      // preedit (top-word input), _EndComposition() drops the local pointer
      // synchronously, so the following state check starts a new TSF
      // composition instead of observing the old one.
      if (!_IsComposing()) {
        _StartComposition(_pEditSessionContext,
                          _fCUASWorkaroundEnabled && !config.inline_preedit);
      }
      _InsertText(_pEditSessionContext, commit);
      // Keep the candidate UI alive while the replacement composition is
      // being created; otherwise the key-down path destroys the old window
      // and the new one cannot be positioned until key-up.
      _EndComposition(_pEditSessionContext, false, !_status.composing);
      compositionEnded = true;
      _committed = TRUE;
    } else {
      _committed = FALSE;
    }
    if (_status.composing && (compositionEnded || !_IsComposing())) {
      _StartComposition(_pEditSessionContext,
                        _fCUASWorkaroundEnabled && !config.inline_preedit);
    } else if (!_status.composing && _IsComposing()) {
      _EndComposition(_pEditSessionContext, true);
    }
    if (_IsComposing() && config.inline_preedit) {
      _ShowInlinePreedit(_pEditSessionContext, context);
    }
  }

  // For a normal update, position the panel before publishing new candidates.
  // After a commit, the replacement composition's extent session flushes the
  // pending UI from _SetCompositionPosition().
  if (ok && _IsComposing() && !compositionEnded)
    _UpdateCompositionWindow(_pEditSessionContext);

  // Wait for the current composition's real text extent before painting new
  // candidates. This avoids one frame at the previous caret position.
  if (!(_status.composing && _IsComposing())) {
    _UpdateUI(*context, _status);
  }

  return TRUE;
}
