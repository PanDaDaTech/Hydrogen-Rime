#include "stdafx.h"
#include "Deserializer.h"
#include "Styler.h"

using namespace hrime;

Styler::Styler(hrime::ResponseParser* pTarget) : Deserializer(pTarget) {}

Styler::~Styler() {}

void Styler::Store(hrime::Deserializer::KeyType const& key,
                   std::wstring const& value) {
  if (!m_pTarget->p_style)
    return;

  std::wstringstream ss(value);
  boost::archive::text_wiarchive ia(ss);

  UIStyle sty;
  if (TryDeserialize(ia, sty))
    *m_pTarget->p_style = sty;
}

hrime::Deserializer::Ptr Styler::Create(hrime::ResponseParser* pTarget) {
  return Deserializer::Ptr(new Styler(pTarget));
}
