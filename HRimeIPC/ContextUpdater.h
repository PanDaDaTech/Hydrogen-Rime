#pragma once
#include "Deserializer.h"

class ContextUpdater : public hrime::Deserializer {
 public:
  ContextUpdater(hrime::ResponseParser* pTarget);
  virtual ~ContextUpdater();
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);

  void _StoreText(hrime::Text& target,
                  Deserializer::KeyType k,
                  std::wstring const& value);
  void _StoreCand(Deserializer::KeyType k, std::wstring const& value);

  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};

class StatusUpdater : public hrime::Deserializer {
 public:
  StatusUpdater(hrime::ResponseParser* pTarget);
  virtual ~StatusUpdater();
  virtual void Store(hrime::Deserializer::KeyType const& key,
                     std::wstring const& value);

  static hrime::Deserializer::Ptr Create(hrime::ResponseParser* pTarget);
};
