#pragma once
#include "Deserializer.h"

class ActionLoader : public hrime::Deserializer {
 public:
  ActionLoader(hrime::ResponseParser* pTarget);
  virtual ~ActionLoader();
  // store data
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);
  // factory method
  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};
