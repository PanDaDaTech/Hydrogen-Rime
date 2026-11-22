#pragma once
#include "Deserializer.h"

class Configurator : public hrime::Deserializer {
 public:
  Configurator(hrime::ResponseParser* pTarget);
  virtual ~Configurator();
  // store data
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);
  // factory method
  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};
