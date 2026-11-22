#pragma once
#include "Deserializer.h"

class Committer : public hrime::Deserializer {
 public:
  Committer(hrime::ResponseParser* pTarget);
  virtual ~Committer();
  // store data
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);
  // factory method
  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};
