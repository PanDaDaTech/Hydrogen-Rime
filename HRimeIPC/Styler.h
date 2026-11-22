#pragma once

namespace hrime {
class Deserializr;
}

class Styler : public hrime::Deserializer {
 public:
  Styler(hrime::ResponseParser* pTarget);
  virtual ~Styler();
  // store data
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);
  // factory method
  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};
