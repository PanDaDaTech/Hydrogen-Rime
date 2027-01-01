#pragma once
#include <ResponseParser.h>
#include <functional>

namespace hrime {

// 在宿主 TSF 回调线程里绝不弹模态框；失败返回 false 由调用方丢弃本次数据。
template <typename T>
bool TryDeserialize(boost::archive::text_wiarchive& ia, T& t) {
  try {
    ia >> t;
    return true;
  } catch (...) {
    return false;
  }
}
class Deserializer {
 public:
  typedef std::vector<std::wstring> KeyType;
  typedef std::shared_ptr<Deserializer> Ptr;
  typedef std::function<Ptr(ResponseParser* pTarget)> Factory;

  Deserializer(ResponseParser* pTarget) : m_pTarget(pTarget) {}
  virtual ~Deserializer() {}
  virtual void Store(KeyType const& key, std::wstring const& value) {}

  static void Initialize(ResponseParser* pTarget);
  static void Define(std::wstring const& action, Factory factory);
  static bool Require(std::wstring const& action, ResponseParser* pTarget);

 protected:
  ResponseParser* m_pTarget;

 private:
  static std::map<std::wstring, Factory> s_factories;
};

}  // namespace hrime
