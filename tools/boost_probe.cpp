// 临时验证程序：用 Boost text archive 对照 Rust hrime-ipc::archive 的输出格式。
// 只用于 CI 一次性核对格式，核对完可删除。
#include <boost/archive/basic_archive.hpp>
#include <boost/archive/text_wiarchive.hpp>
#include <boost/archive/text_woarchive.hpp>
#include <boost/serialization/string.hpp>
#include <boost/serialization/vector.hpp>

#include <iostream>
#include <sstream>
#include <string>
#include <vector>

namespace hrime {
enum TextAttributeType { NONE = 0, HIGHLIGHTED, LAST_TYPE };
struct TextRange {
  int start, end, cursor;
  TextRange() : start(0), end(0), cursor(-1) {}
};
struct TextAttribute {
  TextRange range;
  TextAttributeType type;
  TextAttribute() : type(NONE) {}
};
struct Text {
  std::wstring str;
  std::vector<TextAttribute> attributes;
};
struct CandidateInfo {
  int currentPage = 0, totalPages = 0, highlighted = 0;
  bool is_last_page = false;
  std::vector<Text> candies, comments, labels;
};
}  // namespace hrime

namespace boost {
namespace serialization {
template <class A>
void serialize(A& ar, hrime::TextRange& s, unsigned) {
  ar& s.start;
  ar& s.end;
  ar& s.cursor;
}
template <class A>
void serialize(A& ar, hrime::TextAttribute& s, unsigned) {
  ar& s.range;
  ar& s.type;
}
template <class A>
void serialize(A& ar, hrime::Text& s, unsigned) {
  ar& s.str;
  ar& s.attributes;
}
template <class A>
void serialize(A& ar, hrime::CandidateInfo& s, unsigned) {
  ar& s.currentPage;
  ar& s.totalPages;
  ar& s.highlighted;
  ar& s.is_last_page;
  ar& s.candies;
  ar& s.comments;
  ar& s.labels;
}
}  // namespace serialization
}  // namespace boost

static std::string to_utf8(const std::wstring& w) {
  std::string out;
  for (wchar_t c : w) {
    unsigned int cp = static_cast<unsigned int>(c);
    if (cp < 0x80) {
      out.push_back(static_cast<char>(cp));
    } else if (cp < 0x800) {
      out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
      out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
    } else {
      out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
      out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
      out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
    }
  }
  return out;
}

static std::wstring from_utf8(const std::string& s) {
  std::wstring out;
  size_t i = 0;
  while (i < s.size()) {
    unsigned char c = static_cast<unsigned char>(s[i]);
    if (c < 0x80) {
      out.push_back(static_cast<wchar_t>(c));
      i += 1;
    } else if ((c & 0xE0) == 0xC0 && i + 1 < s.size()) {
      out.push_back(static_cast<wchar_t>(((c & 0x1F) << 6) |
                                         (static_cast<unsigned char>(s[i + 1]) & 0x3F)));
      i += 2;
    } else if ((c & 0xF0) == 0xE0 && i + 2 < s.size()) {
      out.push_back(static_cast<wchar_t>(((c & 0x0F) << 12) |
                                         ((static_cast<unsigned char>(s[i + 1]) & 0x3F) << 6) |
                                         (static_cast<unsigned char>(s[i + 2]) & 0x3F)));
      i += 3;
    } else {
      i += 1;
    }
  }
  return out;
}

static std::wstring normalize_header(const std::string& text) {
  std::wstring w = from_utf8(text);
  size_t pos = w.find(L"archive ");
  if (pos != std::wstring::npos) {
    pos += 8;
    size_t end = w.find(L' ', pos);
    w = w.substr(0, pos) +
        std::to_wstring(static_cast<unsigned int>(boost::archive::BOOST_ARCHIVE_VERSION())) +
        w.substr(end);
  }
  return w;
}

static void parse_sample(const char* label, const char* utf8) {
  std::wstring w = normalize_header(utf8);
  std::wstringstream ss(w);
  try {
    boost::archive::text_wiarchive ia(ss);
    hrime::CandidateInfo info;
    ia >> info;
    std::cout << label << ": OK pages=" << info.totalPages
              << " hl=" << info.highlighted << " last=" << info.is_last_page
              << " candies=" << info.candies.size()
              << " comments=" << info.comments.size()
              << " labels=" << info.labels.size() << "\n";
    for (auto& c : info.candies)
      std::cout << "  candy: " << to_utf8(c.str) << " attrs=" << c.attributes.size()
                << "\n";
    for (auto& c : info.comments)
      std::cout << "  comment: '" << to_utf8(c.str) << "'\n";
    for (auto& c : info.labels)
      std::cout << "  label: '" << to_utf8(c.str) << "'\n";
  } catch (const std::exception& e) {
    std::cout << label << ": EXCEPTION " << e.what() << "\n";
  }
}

int main() {
  std::cout << "boost archive version = "
            << static_cast<unsigned int>(boost::archive::BOOST_ARCHIVE_VERSION()) << "\n";
  // 与 rust archive.rs 的 candidate_info 测试相同的样例。
  hrime::CandidateInfo info;
  info.currentPage = 0;
  info.totalPages = 1;
  info.highlighted = 0;
  info.is_last_page = true;
  {
    hrime::Text t;
    t.str = L"\u4f60";
    info.candies.push_back(t);
  }
  info.comments.push_back(hrime::Text());
  {
    hrime::Text t;
    t.str = L"1";
    info.labels.push_back(t);
  }
  {
    std::wstringstream ss;
    boost::archive::text_woarchive oa(ss);
    oa << info;
    std::cout << "generated sample1: " << to_utf8(ss.str()) << "\n";
  }
  // 带嵌套 TextAttribute/TextRange 的样例。
  hrime::CandidateInfo info2;
  {
    hrime::Text t;
    t.str = L"a";
    hrime::TextAttribute attr;
    attr.range.start = 0;
    attr.range.end = 1;
    attr.range.cursor = 2;
    attr.type = hrime::HIGHLIGHTED;
    t.attributes.push_back(attr);
    info2.candies.push_back(t);
    hrime::Text t2;
    t2.str = L"b";
    info2.candies.push_back(t2);
  }
  info2.comments.push_back(hrime::Text());
  info2.comments.push_back(hrime::Text());
  // 空集合样例
  hrime::CandidateInfo empty;
  {
    std::wstringstream ss;
    boost::archive::text_woarchive oa(ss);
    oa << empty;
    std::cout << "generated empty: " << to_utf8(ss.str()) << "\n";
  }
  // Rust archive.rs 测试里硬编码的期望文本（与上面两个样例对应）。
  parse_sample(
      "rust sample1(fixed)",
      "22 serialization::archive 20 0 0 0 1 0 1 0 0 1 0 0 0 1 \xE4\xBD\xA0 0 0 0 0 1 0 0  0 0 1 0 1 1 0 0");
  parse_sample(
      "rust sample2(fixed nested attrs)",
      "22 serialization::archive 20 0 0 0 0 0 0 0 0 2 0 0 0 1 a 0 0 1 0 0 0 0 0 0 1 2 1 1 b 0 0 0 0 0 0");
  // 第三个样例：真实刚打过字的多候选场景（纯 ASCII 注释与汉字混合）。
  return 0;
}
