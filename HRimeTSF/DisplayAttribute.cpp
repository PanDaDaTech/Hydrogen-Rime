#include "stdafx.h"

#include "HRimeTSF.h"

void HRimeTSF::_ClearCompositionDisplayAttributes(TfEditCookie ec,
                                                  _In_ ITfContext* pContext) {
  if (pContext == nullptr || _pComposition == nullptr)
    return;

  com_ptr<ITfRange> pRangeComposition;
  if (FAILED(_pComposition->GetRange(&pRangeComposition)) ||
      pRangeComposition == nullptr)
    return;

  com_ptr<ITfProperty> pDisplayAttributeProperty;
  if (SUCCEEDED(pContext->GetProperty(GUID_PROP_ATTRIBUTE,
                                      &pDisplayAttributeProperty)) &&
      pDisplayAttributeProperty != nullptr) {
    pDisplayAttributeProperty->Clear(ec, pRangeComposition);
  }
}

BOOL HRimeTSF::_SetCompositionDisplayAttributes(TfEditCookie ec,
                                                _In_ ITfContext* pContext,
                                                ITfRange* pRangeComposition) {
  if (pContext == nullptr)
    return FALSE;

  com_ptr<ITfRange> ownRange;
  if (pRangeComposition == nullptr) {
    if (_pComposition == nullptr ||
        FAILED(_pComposition->GetRange(&ownRange)) || ownRange == nullptr)
      return FALSE;
    pRangeComposition = ownRange;
  }

  com_ptr<ITfProperty> pDisplayAttributeProperty;
  if (FAILED(pContext->GetProperty(GUID_PROP_ATTRIBUTE,
                                   &pDisplayAttributeProperty)) ||
      pDisplayAttributeProperty == nullptr)
    return FALSE;

  VARIANT var;
  VariantInit(&var);
  var.vt = VT_I4;  // we're going to set a TfGuidAtom
  var.lVal = _gaDisplayAttributeInput;
  HRESULT hr = pDisplayAttributeProperty->SetValue(ec, pRangeComposition, &var);
  VariantClear(&var);
  return (hr == S_OK);
}

BOOL HRimeTSF::_InitDisplayAttributeGuidAtom() {
  ITfCategoryMgr* pCategoryMgr = nullptr;
  HRESULT hr =
      CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                       IID_ITfCategoryMgr, (void**)&pCategoryMgr);

  if (FAILED(hr)) {
    return FALSE;
  }

  hr = pCategoryMgr->RegisterGUID(c_guidDisplayAttributeInput,
                                  &_gaDisplayAttributeInput);
  if (FAILED(hr)) {
    goto Exit;
  }

Exit:
  pCategoryMgr->Release();

  return (hr == S_OK);
}
