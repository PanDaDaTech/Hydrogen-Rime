#include "stdafx.h"
#include "SettingsDialog.h"
#include "SettingsActions.h"
#include <HRimeUtility.h>
#include <algorithm>
#include <cstring>
#include <cwctype>

namespace {

// 样式键分到哪一页。没列出来的统一落到「更多选项」，所以日后
// include/HRimeStyleKeys.h 里新增键也不会在设置页里凭空消失。
struct PageAssignment {
  const char* key;
  int page;
};

const PageAssignment kPageAssignments[] = {
    {"style/layout/corner_radius", 0},
    {"style/layout/shadow_radius", 0},

    {"style/preedit_type", 1},
    {"style/inline_preedit", 1},
    {"style/auto_pair", 1},
    {"style/hover_type", 1},
    {"style/click_to_capture", 1},
    {"style/paging_on_scroll", 1},
    {"style/antialias_mode", 1},
    {"style/display_tray_icon", 1},
    {"style/ascii_tip_follow_cursor", 1},

    {"style/layout/type", 2},
    {"style/layout/align_type", 2},
    {"style/layout/margin_x", 2},
    {"style/layout/margin_y", 2},
    {"style/layout/spacing", 2},
    {"style/layout/candidate_spacing", 2},
    {"style/layout/linespacing", 2},
    {"style/layout/hilite_spacing", 2},
    {"style/layout/hilite_padding_x", 2},
    {"style/layout/hilite_padding_y", 2},
};

int PageForKey(const char* key) {
  for (const auto& item : kPageAssignments) {
    if (!strcmp(item.key, key))
      return item.page;
  }
  return 3;
}

const char* kFontFaceKeys[3] = {"style/font_face", "style/label_font_face",
                                "style/comment_font_face"};
const char* kFontPointKeys[3] = {"style/font_point", "style/label_font_point",
                                 "style/comment_font_point"};
const wchar_t* kFontTargets[3] = {L"正文", L"标签", L"注释"};

std::wstring PrimaryFamily(const std::wstring& face) {
  const size_t comma = face.find(L',');
  std::wstring head =
      comma == std::wstring::npos ? face : face.substr(0, comma);
  // 首段可能带 ":style:weight" 后缀（如 "Segoe UI:bold"），去掉再比对。
  const size_t colon = head.find(L':');
  if (colon != std::wstring::npos)
    head = head.substr(0, colon);
  while (!head.empty() && (head.back() == L' ' || head.back() == L'\t'))
    head.pop_back();
  return head;
}

int CALLBACK CollectFontFamily(const LOGFONTW* lf,
                               const TEXTMETRICW*,
                               DWORD,
                               LPARAM lparam) {
  auto* list = reinterpret_cast<std::vector<std::wstring>*>(lparam);
  if (!lf || lf->lfFaceName[0] == L'@')
    return 1;  // "@" 开头是竖排变体，不列
  const std::wstring name(lf->lfFaceName);
  for (const auto& item : *list) {
    if (item == name)
      return 1;
  }
  list->push_back(name);
  return 1;
}

// 滑杆的取值范围。rime 里这些键没有上下限，界面只能给一个够用的区间，
// 超出区间的存量值在读取时会被夹到边界，写盘时再回到用户拖到的位置。
void RangeForKey(const char* key, int* min_value, int* max_value) {
  *min_value = 0;
  *max_value = 40;
  if (!strcmp(key, "style/layout/corner_radius") ||
      !strcmp(key, "style/layout/hilited_corner_radius"))
    *max_value = 24;
  else if (!strcmp(key, "style/layout/shadow_radius"))
    *max_value = 40;
  else if (!strcmp(key, "style/layout/shadow_offset_x") ||
           !strcmp(key, "style/layout/shadow_offset_y")) {
    *min_value = -20;
    *max_value = 20;
  } else if (!strcmp(key, "style/layout/baseline")) {
    *min_value = -20;
    *max_value = 40;
  } else if (!strcmp(key, "style/layout/margin_x") ||
             !strcmp(key, "style/layout/margin_y") ||
             !strcmp(key, "style/layout/spacing"))
    *max_value = 64;
  else if (!strcmp(key, "style/layout/candidate_spacing") ||
           !strcmp(key, "style/layout/hilite_spacing"))
    *max_value = 48;
  else if (!strcmp(key, "style/layout/hilite_padding_x") ||
           !strcmp(key, "style/layout/hilite_padding_y"))
    *max_value = 32;
  else if (!strcmp(key, "style/layout/linespacing") ||
           !strcmp(key, "style/layout/border"))
    *max_value = 24;
  else if (!strcmp(key, "style/candidate_abbreviate_length"))
    *max_value = 20;
  else if (!strncmp(key, "style/layout/min_", 17) ||
           !strncmp(key, "style/layout/max_", 17))
    *max_value = 600;
}

}  // namespace

// ---------------------------------------------------------------------------

SettingsDialog::Row SettingsDialog::MakeSegment(
    int special,
    const wchar_t* label,
    std::vector<std::wstring> options) {
  Row row;
  row.kind = Row::Kind::kSegment;
  row.special = special;
  row.label = label;
  row.options = std::move(options);
  for (const auto& option : row.options)
    row.values.push_back(wtou8(option));
  return row;
}

SettingsDialog::Row SettingsDialog::MakeSwitch(int special,
                                               const wchar_t* label,
                                               const wchar_t* hint) {
  Row row;
  row.kind = Row::Kind::kSwitch;
  row.special = special;
  row.label = label;
  row.hint = hint ? hint : L"";
  return row;
}

SettingsDialog::Row SettingsDialog::MakeSlider(int special,
                                               const wchar_t* label,
                                               int min_value,
                                               int max_value,
                                               int value) {
  Row row;
  row.kind = Row::Kind::kSlider;
  row.special = special;
  row.label = label;
  row.min_value = min_value;
  row.max_value = max_value;
  row.value = value;
  return row;
}

SettingsDialog::Row SettingsDialog::MakeLink(int action,
                                             const wchar_t* label,
                                             const wchar_t* ctl_text,
                                             const wchar_t* hint) {
  Row row;
  row.kind = Row::Kind::kLink;
  row.action = action;
  row.label = label;
  row.value_text = ctl_text ? ctl_text : L"";
  row.hint = hint ? hint : L"";
  return row;
}

// 每一项都写清「这个默认值是在买什么、放弃什么」，而不是只摆一个开关。
static const wchar_t* DefaultHintFor(const char* key) {
  if (!strcmp(key, "style/inline_preedit"))
    return L"编码直接写在输入位置；关掉后只在候选窗里显示，界面更干净";
  if (!strcmp(key, "style/preedit_type"))
    return L"编码 / 首选词谁写在输入位置，看习惯，不影响实际上屏";
  if (!strcmp(key, "style/paging_on_scroll"))
    return L"滚轮翻候选页；关掉后滚轮交给程序自己滚，浏览长文时不误翻";
  if (!strcmp(key, "style/antialias_mode"))
    return L"默认跟随系统；彩字边缘发毛时改「灰度」，高分屏想更锐利用 "
           L"ClearType";
  if (!strcmp(key, "style/hover_type"))
    return L"鼠标划过候选时的高亮强度；选「无」就只跟键盘走";
  if (!strcmp(key, "style/display_tray_icon"))
    return L"Win11 会把它收进溢出区，看着像没生效，所以默认不开";
  if (!strcmp(key, "style/click_to_capture"))
    return L"点一下截屏取词，容易误触，默认关";
  if (!strcmp(key, "style/ascii_tip_follow_cursor"))
    return L"中英切换提示跟着光标；关掉固定在屏幕右下角";
  if (!strcmp(key, "style/layout/align_type"))
    return L"候选窗贴光标的底边、居中还是顶边；贴底边最不容易挡住正在打的字";
  if (!strcmp(key, "style/layout/type"))
    return L"全屏竖排只适合竖屏或触屏，普通显示器用「竖直」或「水平」";
  return L"";
}

SettingsDialog::Row SettingsDialog::MakeStyleRow(const char* key) {
  Row row;
  const hrime::StyleKeyInfo* info = nullptr;
  for (const auto& item : hrime::GetStyleKeys()) {
    if (!strcmp(item.key, key)) {
      info = &item;
      break;
    }
  }
  if (!info)
    return row;
  row.key = info;
  row.label = u8tow(hrime::Localize(info->label));
  switch (info->type) {
    case hrime::StyleValueType::Boolean:
      row.kind = Row::Kind::kSwitch;
      break;
    case hrime::StyleValueType::Enum:
      row.kind = Row::Kind::kSegment;
      for (size_t i = 0; i < info->choice_count; ++i) {
        row.options.push_back(u8tow(hrime::Localize(info->choices[i].label)));
        row.values.push_back(info->choices[i].value);
      }
      // 这两项的分段格子多、原文案又长，窄格子里会被截成「竖直 + 文…」，
      // 所以在设置页里用短文案，值仍然写回原来的配置值。
      if (!strcmp(key, "style/layout/type")) {
        row.options = {L"竖直",     L"水平",     L"竖排",
                       L"竖直全屏", L"水平全屏", L"竖排全屏"};
      } else if (!strcmp(key, "style/antialias_mode")) {
        row.options = {L"默认", L"ClearType", L"灰度", L"无抗锯齿", L"强对齐"};
      }
      break;
    case hrime::StyleValueType::Int: {
      row.kind = Row::Kind::kSlider;
      int min_value = 0;
      int max_value = 40;
      RangeForKey(key, &min_value, &max_value);
      row.min_value = min_value;
      row.max_value = max_value;
      break;
    }
    default:
      // 字符串类（label_format / mark_text）用只读行展示当前值：
      // 它们是格式串，塞进滑杆或分段都会写坏，还不如老实显示。
      row.kind = Row::Kind::kText;
      row.hint = L"这项是格式串，需要时在 weasel.custom.yaml 里改";
      break;
  }
  LoadRowValue(&row);
  if (row.hint.empty())
    row.hint = DefaultHintFor(key);
  return row;
}

void SettingsDialog::LoadRowValue(Row* row) {
  if (!row || !row->key || !settings_)
    return;
  std::string raw;
  if (!settings_->GetStyleValue(*row->key, &raw))
    raw.clear();
  switch (row->key->type) {
    case hrime::StyleValueType::Boolean:
      row->value = (raw == "true") ? 1 : 0;
      break;
    case hrime::StyleValueType::Enum: {
      row->value = 0;
      for (size_t i = 0; i < row->values.size(); ++i) {
        if (row->values[i] == raw) {
          row->value = static_cast<int>(i);
          break;
        }
      }
      break;
    }
    case hrime::StyleValueType::Int: {
      int parsed = raw.empty() ? 0 : atoi(raw.c_str());
      if (parsed < row->min_value)
        parsed = row->min_value;
      if (parsed > row->max_value)
        parsed = row->max_value;
      row->value = parsed;
      break;
    }
    default:
      row->value_text = u8tow(raw);
      break;
  }
}

bool SettingsDialog::ApplyRow(Row* row) {
  if (!row || !settings_)
    return false;
  switch (row->special) {
    case kRowColorMode:
      color_mode_ = static_cast<UIStyleSettings::ColorMode>(row->value);
      settings_->SetColorMode(color_mode_);
      settings_->SelectColorScheme(
          color_mode_ == UIStyleSettings::ColorMode::kDark ? "win11dark"
                                                           : "win11light");
      // 明暗切换会换掉「配色微调」正在编辑的那一套，颜色列表要重建。
      PopulateColorSettings();
      // 设置窗口自己的配色也要跟着换 —— 原来只改了候选窗，用户点「深色」
      // 发现这个窗口一点没变，看着就像没生效。
      BuildPalette();
      BuildFonts();
      return true;
    case kRowSchema:
      schema_mode_ = static_cast<UIStyleSettings::SchemaMode>(row->value);
      FlashStatus(L"方案已选，点「保存」写入并生效", false);
      return true;
    case kRowWordAssoc:
      word_assoc_ = row->value != 0;
      return true;
    case kRowUserDict:
      user_dict_ = row->value != 0;
      return true;
    case kRowCandComment:
      cand_comment_ = row->value != 0;
      return true;
    case kRowSpellingHints:
      spelling_hints_ = row->value;
      return true;
    case kRowCmdAscii:
      cmd_ascii_ = row->value != 0;
      return true;
    case kRowFontTarget:
      font_target_ = row->value;
      return true;
    case kRowFontPoint: {
      font_points_[font_target_] = row->value;
      if (font_target_ == 0)
        font_point_ = row->value;
      return settings_->SetFontPoint(kFontPointKeys[font_target_], row->value);
    }
    case kRowFontReset: {
      const std::wstring defaults[3] = {L"Microsoft YaHei", L"Microsoft YaHei",
                                        L"Microsoft YaHei"};
      const bool ok = SetCurrentFontFace(font_target_, defaults[font_target_]);
      font_points_[font_target_] = 12;
      settings_->SetFontPoint(kFontPointKeys[font_target_], 12);
      if (font_target_ == 0)
        font_point_ = 12;
      return ok;
    }
    default:
      break;
  }
  if (!row->key)
    return false;
  std::string value;
  switch (row->key->type) {
    case hrime::StyleValueType::Boolean:
      value = row->value ? "true" : "false";
      break;
    case hrime::StyleValueType::Enum:
      if (row->value < 0 || row->value >= static_cast<int>(row->values.size()))
        return false;
      value = row->values[row->value];
      break;
    case hrime::StyleValueType::Int:
      value = std::to_string(row->value);
      break;
    default:
      return false;
  }
  return settings_->SetStyleValue(*row->key, value);
}

void SettingsDialog::SyncRowValues() {
  for (auto& card : cards_) {
    for (auto& row : card.rows) {
      if (!row.key)
        continue;
      LoadRowValue(&row);
    }
  }
}

// ---------------------------------------------------------------------------

void SettingsDialog::BuildPage(int page, std::vector<Card>* cards) {
  switch (page) {
    case kPageLook:
      BuildLookPage(cards);
      break;
    case kPageFont:
      BuildFontPage(cards);
      break;
    case kPageInput:
      BuildInputPage(cards);
      break;
    case kPageCand:
      BuildCandidatePage(cards);
      break;
    case kPageMore:
      BuildAdvancedPage(cards);
      break;
    case kPageColor:
      BuildColorPage(cards);
      break;
    case kPageDict:
      BuildDictPage(cards);
      break;
    case kPageService:
      BuildServicePage(cards);
      break;
    case kPageAbout:
      BuildAboutPage(cards);
      break;
    default:
      break;
  }
}

// 页号到页面构造函数的映射只能有一处。之前这里留着 0..6 的旧 switch，加「字体」
// 页之后每页都串了位（选「字体」显示「输入」），导航高亮与内容对不上就是这个。
void SettingsDialog::BuildPages() {
  cards_.clear();
  if (search_mode_) {
    BuildSearchPage(&cards_);
    return;
  }
  BuildPage(tab_, &cards_);
}

void SettingsDialog::BuildLookPage(std::vector<Card>* cards) {
  Card mode;
  mode.title = L"明暗模式";
  Row appearance =
      MakeSegment(kRowColorMode, L"外观", {L"跟随系统", L"浅色", L"深色"});
  appearance.value = static_cast<int>(color_mode_);
  appearance.hint = L"跟随系统时，Windows 切到深色，候选窗和托盘图标一起跟着变";
  mode.rows.push_back(appearance);
  cards->push_back(mode);

  Card look;
  look.title = L"候选窗";
  look.rows.push_back(MakeStyleRow("style/layout/corner_radius"));
  look.rows.push_back(MakeStyleRow("style/layout/shadow_radius"));
  look.rows.push_back(MakeLink(kActChangeFont, L"字体与字号", L"去设置",
                               L"正文 / 标签 / 注释三组都在「字体」页里改"));
  cards->push_back(look);

  Card preview;
  preview.title = L"候选窗预览";
  preview.has_host = true;
  preview.pinned = true;  // 固定在内容区底部，窗口再矮也不会被裁掉
  SetRect(&preview.host, 0, 0, 0, Scale(120));
  cards->push_back(preview);
}

void SettingsDialog::BuildInputPage(std::vector<Card>* cards) {
  Card schema;
  schema.title = L"输入方案";
  Row scheme = MakeSegment(kRowSchema, L"方案", {L"拼音", L"五笔 86", L"混输"});
  scheme.value = static_cast<int>(schema_mode_);
  scheme.hint = L"混输时五笔为主方案，拼音走反查，两种编码都能直接打";
  schema.rows.push_back(scheme);
  Row hotkey;
  hotkey.kind = Row::Kind::kText;
  hotkey.label = L"临时切换";
  hotkey.value_text = L"Ctrl + `";
  hotkey.hint = L"方案菜单的快捷键，只影响当前这一次";
  schema.rows.push_back(hotkey);
  cards->push_back(schema);

  Card behaviour;
  behaviour.title = L"输入行为";
  Row assoc = MakeSwitch(kRowWordAssoc, L"词语联想",
                         L"打一个词能带出整句，关掉只出单字");
  assoc.value = word_assoc_ ? 1 : 0;
  behaviour.rows.push_back(assoc);
  Row pair = MakeStyleRow("style/auto_pair");
  pair.hint = L"打「（」自动补「）」，光标停在中间；再打「）」直接跳过";
  behaviour.rows.push_back(pair);
  behaviour.rows.push_back(MakeStyleRow("style/preedit_type"));
  behaviour.rows.push_back(MakeStyleRow("style/inline_preedit"));
  behaviour.rows.push_back(MakeStyleRow("style/hover_type"));
  behaviour.rows.push_back(MakeStyleRow("style/click_to_capture"));
  behaviour.rows.push_back(MakeStyleRow("style/paging_on_scroll"));
  behaviour.rows.push_back(MakeStyleRow("style/antialias_mode"));
  cards->push_back(behaviour);

  Card tray;
  tray.title = L"托盘与光标";
  tray.rows.push_back(MakeStyleRow("style/display_tray_icon"));
  tray.rows.push_back(MakeStyleRow("style/ascii_tip_follow_cursor"));
  cards->push_back(tray);

  Card learning;
  learning.title = L"词频与学习";
  Row user_dict =
      MakeSwitch(kRowUserDict, L"用户词频",
                 L"记录你选过的词，下次把它往前排；关掉后只按词典顺序");
  user_dict.value = user_dict_ ? 1 : 0;
  learning.rows.push_back(user_dict);
  cards->push_back(learning);
}

void SettingsDialog::BuildCandidatePage(std::vector<Card>* cards) {
  Card layout;
  layout.title = L"排列";
  layout.rows.push_back(MakeStyleRow("style/layout/type"));
  layout.rows.push_back(MakeStyleRow("style/layout/align_type"));
  cards->push_back(layout);

  Card comment;
  comment.title = L"候选注释";
  Row show_comment = MakeSwitch(kRowCandComment, L"显示候选注释",
                                L"在字词右边显示拼音或编码；关掉候选窗更干净");
  show_comment.value = cand_comment_ ? 1 : 0;
  comment.rows.push_back(show_comment);
  Row hints =
      MakeSlider(kRowSpellingHints, L"拼音提示位数", 0, 8, spelling_hints_);
  hints.hint = L"只对拼音方案有效：显示几个音节的提示，0 表示不显示";
  comment.rows.push_back(hints);
  cards->push_back(comment);

  Card spacing;
  spacing.title = L"间距";
  spacing.rows.push_back(MakeStyleRow("style/layout/margin_x"));
  spacing.rows.push_back(MakeStyleRow("style/layout/margin_y"));
  spacing.rows.push_back(MakeStyleRow("style/layout/spacing"));
  spacing.rows.push_back(MakeStyleRow("style/layout/candidate_spacing"));
  spacing.rows.push_back(MakeStyleRow("style/layout/hilite_spacing"));
  cards->push_back(spacing);

  Card padding;
  padding.title = L"高亮内边距";
  padding.rows.push_back(MakeStyleRow("style/layout/hilite_padding_x"));
  padding.rows.push_back(MakeStyleRow("style/layout/hilite_padding_y"));
  padding.rows.push_back(MakeStyleRow("style/layout/linespacing"));
  cards->push_back(padding);
}

void SettingsDialog::BuildAdvancedPage(std::vector<Card>* cards) {
  std::vector<Row> rest;
  for (const auto& info : hrime::GetStyleKeys()) {
    if (info.type == hrime::StyleValueType::Theme)
      continue;  // 配色由「明暗模式」+「配色微调」接管
    if (PageForKey(info.key) != 3)
      continue;
    rest.push_back(MakeStyleRow(info.key));
  }

  Card size;
  size.title = L"尺寸";
  Card border;
  border.title = L"边框与底板";
  Card misc;
  misc.title = L"其它";

  for (auto& row : rest) {
    const std::string key = row.key ? row.key->key : "";
    if (key.find("min_") != std::string::npos ||
        key.find("max_") != std::string::npos) {
      size.rows.push_back(row);
    } else if (key == "style/layout/border" ||
               key.find("hilited_corner_radius") != std::string::npos ||
               key.find("shadow_offset") != std::string::npos ||
               key == "style/layout/baseline") {
      border.rows.push_back(row);
    } else {
      misc.rows.push_back(row);
    }
  }
  if (!size.rows.empty())
    cards->push_back(size);
  if (!border.rows.empty())
    cards->push_back(border);
  if (!misc.rows.empty())
    cards->push_back(misc);

  Card compat;
  compat.title = L"按程序";
  Row cmd = MakeSwitch(kRowCmdAscii, L"命令行默认英文",
                       L"cmd、PowerShell、Windows Terminal 里默认进英文，"
                       L"免得敲命令时被输入法吃掉");
  cmd.value = cmd_ascii_ ? 1 : 0;
  compat.rows.push_back(cmd);
  compat.rows.push_back(
      MakeLink(kActEditAppSchemas, L"按程序固定方案", L"编辑",
               L"让某个程序总是用某个方案（比如写代码用拼音），只影响它自己"));
  cards->push_back(compat);

  Card backup;
  backup.title = L"备份与还原";
  backup.rows.push_back(MakeLink(
      kActBackupExport, L"备份用户数据", L"导出",
      L"把用户词典、词频、各方案设置整体复制到指定文件夹，换机器时搬过去"));
  backup.rows.push_back(
      MakeLink(kActBackupRestore, L"从备份还原", L"还原",
               L"覆盖当前用户词典与设置，还原前会自动留一份 _before_restore_"));
  cards->push_back(backup);
}

void SettingsDialog::BuildColorPage(std::vector<Card>* cards) {
  Card target;
  target.title = L"正在编辑";
  Row row;
  row.kind = Row::Kind::kText;
  row.label = color_mode_ == UIStyleSettings::ColorMode::kDark
                  ? L"深色这套（win11dark）"
                  : L"浅色这套（win11light）";
  row.value_text = L"";
  row.hint = L"跟随系统时，这里改的是浅色；要看深色效果，回「外观」切到深色";
  target.rows.push_back(row);
  cards->push_back(target);

  Card colors;
  colors.title = L"颜色项";
  if (color_settings_.empty())
    PopulateColorSettings();
  for (size_t i = 0; i < color_settings_.size(); ++i) {
    Row item;
    item.kind = Row::Kind::kText;
    item.special = kRowColorItem + static_cast<int>(i);
    item.label = u8tow(color_settings_[i].key);
    item.value_text = u8tow(color_settings_[i].value);
    colors.rows.push_back(item);
  }
  // 底部留给输入框与「应用」按钮。
  colors.has_host = true;
  SetRect(&colors.host, 0, 0, 0, Scale(44));
  cards->push_back(colors);
}

void SettingsDialog::BuildDictPage(std::vector<Card>* cards) {
  Card dicts;
  dicts.title = L"用户词典";
  Row title;
  title.kind = Row::Kind::kText;
  title.special = kRowDictTitle;
  title.label = dicts_.empty() ? L"还没有用户词典" : L"选一部词典再操作";
  title.hint =
      dicts_.empty() ? L"打过几个字并上屏之后，这里就会出现对应的词典" : L"";
  dicts.rows.push_back(title);
  for (size_t i = 0; i < dicts_.size(); ++i) {
    Row item;
    item.kind = Row::Kind::kText;
    item.special = kRowDictBase + static_cast<int>(i);
    item.label = dicts_[i];
    dicts.rows.push_back(item);
  }
  cards->push_back(dicts);

  Card actions;
  actions.title = L"备份与恢复";
  actions.rows.push_back(MakeLink(kActDictBackup, L"备份当前词典", L"备份…",
                                  L"生成一份快照放在同步目录里"));
  actions.rows.push_back(MakeLink(kActDictRestore, L"从快照恢复", L"恢复…",
                                  L"用之前备份的快照覆盖当前词典"));
  actions.rows.push_back(
      MakeLink(kActDictExport, L"导出为文本", L"导出…", L"一行一条，方便编辑"));
  actions.rows.push_back(MakeLink(kActDictImport, L"从文本导入", L"导入…",
                                  L"把外部词表并进当前词典"));
  cards->push_back(actions);

  Card sync;
  sync.title = L"用户数据同步";
  sync.rows.push_back(MakeLink(kActSyncNow, L"立即同步", L"同步",
                               L"与同步目录双向合并词条与配置"));
  cards->push_back(sync);
}

void SettingsDialog::BuildServicePage(std::vector<Card>* cards) {
  Card service;
  service.title = L"部署与算法服务";
  service.rows.push_back(MakeLink(kActRedeploy, L"重新部署", L"部署",
                                  L"改过方案或码表之后跑一次，几秒钟"));
  service.rows.push_back(MakeLink(kActRestartService, L"重启算法服务", L"重启",
                                  L"输入没反应、候选窗不出来的时候用"));
  service.rows.push_back(MakeLink(kActQuitService, L"退出算法服务", L"退出",
                                  L"退出后下次打字会自动重新拉起"));
  cards->push_back(service);

  Card folders;
  folders.title = L"文件夹";
  folders.rows.push_back(MakeLink(kActOpenUser, L"用户文件夹", L"打开",
                                  L"词典、方案与自定义配置都在这里"));
  folders.rows.push_back(
      MakeLink(kActOpenProgram, L"程序文件夹", L"打开", L"安装目录"));
  folders.rows.push_back(
      MakeLink(kActOpenLog, L"日志文件夹", L"打开", L"出问题时看这里"));
  cards->push_back(folders);
}

void SettingsDialog::BuildAboutPage(std::vector<Card>* cards) {
  Card about;
  about.title = L"轻韵 HRime";
  Row version;
  version.kind = Row::Kind::kText;
  version.label = L"版本";
#if defined(VERSION_MAJOR) && defined(VERSION_MINOR) && defined(VERSION_PATCH)
  version.value_text = std::to_wstring(VERSION_MAJOR) + L"." +
                       std::to_wstring(VERSION_MINOR) + L"." +
                       std::to_wstring(VERSION_PATCH);
#else
  version.value_text = L"开发版";
#endif
  about.rows.push_back(version);

  Row mode;
  mode.kind = Row::Kind::kText;
  mode.label = L"运行架构";
#if defined(_M_ARM64)
  mode.value_text = L"ARM64";
#elif defined(_WIN64)
  mode.value_text = L"x64";
#else
  mode.value_text = L"x86";
#endif
  about.rows.push_back(mode);

  about.rows.push_back(MakeLink(kActOpenProject, L"项目主页", L"打开",
                                L"github.com/PanDaDaTech/Hydrogen-Rime"));
  about.rows.push_back(MakeLink(kActOpenReleases, L"版本发布", L"打开",
                                L"下载历史版本与更新说明"));
  cards->push_back(about);

  Card credits;
  credits.title = L"组件与许可";
  Row engine;
  engine.kind = Row::Kind::kText;
  engine.label = L"输入引擎";
  engine.value_text = L"librime（BSD-3-Clause）";
  credits.rows.push_back(engine);
  Row ui;
  ui.kind = Row::Kind::kText;
  ui.label = L"界面基础";
  ui.value_text = L"weasel / WTL / Direct2D";
  credits.rows.push_back(ui);
  Row body;
  body.kind = Row::Kind::kText;
  body.label = L"本项目";
  body.value_text = L"GPL-3.0";
  credits.rows.push_back(body);
  cards->push_back(credits);
}

void SettingsDialog::BuildSearchPage(std::vector<Card>* cards) {
  std::wstring needle = query_;
  // 大小写不敏感：设置项里有中文也有英文键名。
  auto lower = [](wchar_t c) { return static_cast<wchar_t>(towlower(c)); };
  std::transform(needle.begin(), needle.end(), needle.begin(), lower);

  Card result;
  int hits = 0;
  // 只在「设置」类页面里搜：字体族、词典、配色项这些列表是数据不是设置，
  // 混进来会把结果淹掉，而且点它也没有可预期的行为。
  const int pages[] = {kPageLook, kPageFont, kPageInput, kPageCand, kPageMore};
  for (int page : pages) {
    std::vector<Card> source;
    BuildPage(page, &source);
    for (auto& card : source) {
      for (auto& row : card.rows) {
        if (row.special >= kRowDictBase)
          continue;
        std::wstring haystack = row.label + L" " + row.hint;
        std::transform(haystack.begin(), haystack.end(), haystack.begin(),
                       lower);
        if (haystack.find(needle) == std::wstring::npos)
          continue;
        // 搜索结果不重复显示卡片标题，用说明行标出它属于哪一页。
        Row item = row;
        if (item.hint.empty())
          item.hint = tab_labels_[page];
        result.rows.push_back(item);
        ++hits;
      }
    }
  }

  if (hits == 0) {
    Row empty;
    empty.kind = Row::Kind::kText;
    empty.label = L"没有匹配的设置项";
    empty.hint = L"换个说法试试，比如「圆角」「字号」「方案」";
    result.rows.push_back(empty);
    result.title = L"没有匹配";
  } else {
    result.title = L"搜索结果（" + std::to_wstring(hits) + L"）";
  }
  cards->push_back(result);
}

// ---------------------------------------------------------------------------

std::wstring SettingsDialog::CurrentFontFace(int target) const {
  if (!settings_ || target < 0 || target > 2)
    return std::wstring();
  if (target == 1)
    return settings_->label_font_face;
  if (target == 2)
    return settings_->comment_font_face;
  return settings_->font_face;
}

bool SettingsDialog::SetCurrentFontFace(int target, const std::wstring& face) {
  if (!settings_ || target < 0 || target > 2)
    return false;
  // 只替换首选字体，保留用户已经配好的补充字体与字符范围（逗号之后那串）。
  const std::wstring existing = CurrentFontFace(target);
  std::wstring merged = face;
  const size_t comma = existing.find(L',');
  if (comma != std::wstring::npos)
    merged += existing.substr(comma);
  if (!settings_->SetFontFace(kFontFaceKeys[target], wtou8(merged)))
    return false;
  if (target == 1) {
    settings_->label_font_face = merged;
  } else if (target == 2) {
    settings_->comment_font_face = merged;
  } else {
    settings_->font_face = merged;
  }
  return true;
}

void SettingsDialog::ReloadFontFamilies() {
  font_families_.clear();
  HDC hdc = GetDC();
  if (hdc) {
    LOGFONTW filter = {0};
    // 只要中文字体：GB2312 覆盖面够广，又把一堆纯拉丁装饰字体挡在外面，
    // 列表长度从三四百条压到几十条。
    filter.lfCharSet = GB2312_CHARSET;
    filter.lfPitchAndFamily = DEFAULT_PITCH | FF_DONTCARE;
    EnumFontFamiliesExW(hdc, &filter, CollectFontFamily,
                        reinterpret_cast<LPARAM>(&font_families_), 0);
    ReleaseDC(hdc);
  }
  std::sort(font_families_.begin(), font_families_.end());
  font_families_.erase(
      std::unique(font_families_.begin(), font_families_.end()),
      font_families_.end());
  // 当前三组用的字体可能不在枚举结果里（自定义的 fallback 串），补进去，
  // 否则选中项在列表里找不到，用户会以为没生效。
  for (int target = 0; target < 3; ++target) {
    const std::wstring primary = PrimaryFamily(CurrentFontFace(target));
    if (primary.empty())
      continue;
    if (std::find(font_families_.begin(), font_families_.end(), primary) ==
        font_families_.end())
      font_families_.insert(font_families_.begin(), primary);
  }
}

void SettingsDialog::BuildFontPage(std::vector<Card>* cards) {
  Card target;
  target.title = L"改哪一组";
  Row which = MakeSegment(kRowFontTarget, L"应用对象",
                          {kFontTargets[0], kFontTargets[1], kFontTargets[2]});
  which.value = font_target_;
  which.hint = L"候选词用正文，序号与页码用标签，提示行用注释";
  target.rows.push_back(which);

  const int point = font_points_[font_target_];
  Row size = MakeSlider(kRowFontPoint, L"字号", 8, 32, point);
  size.hint = L"单位是磅，正文一般 12，标签与注释可以小一档";
  target.rows.push_back(size);

  Row reset = MakeLink(kRowFontReset, L"字体与字号", L"恢复默认",
                       L"回到微软雅黑 12 磅");
  target.rows.push_back(reset);
  cards->push_back(target);

  Card families;
  families.title = L"字体族";
  for (size_t i = 0; i < font_families_.size(); ++i) {
    Row item;
    item.kind = Row::Kind::kText;
    item.special = kRowFontFamily + static_cast<int>(i);
    item.label = font_families_[i];
    families.rows.push_back(item);
  }
  cards->push_back(families);
}
