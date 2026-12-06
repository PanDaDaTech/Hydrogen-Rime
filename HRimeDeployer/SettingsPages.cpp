#include "stdafx.h"
#include "SettingsDialog.h"
#include "SettingsActions.h"
#include <HRimeUtility.h>
#include <algorithm>
#include <cstring>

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
// Row 构造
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
      return true;
    case kRowSchema:
      schema_mode_ = static_cast<UIStyleSettings::SchemaMode>(row->value);
      FlashStatus(L"方案已选，点「保存」写入并生效", false);
      return true;
    case kRowWordAssoc:
      word_assoc_ = row->value != 0;
      return true;
    case kRowFontPoint:
      font_point_ = row->value;
      return settings_->SetFontPoint("style/font_point", row->value);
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
// 页面
// ---------------------------------------------------------------------------

void SettingsDialog::BuildPages() {
  cards_.clear();
  switch (tab_) {
    case 0:
      BuildLookPage(&cards_);
      break;
    case 1:
      BuildInputPage(&cards_);
      break;
    case 2:
      BuildCandidatePage(&cards_);
      break;
    case 3:
      BuildAdvancedPage(&cards_);
      break;
    case 4:
      BuildColorPage(&cards_);
      break;
    case 5:
      BuildDictPage(&cards_);
      break;
    case 6:
      BuildServicePage(&cards_);
      break;
    default:
      break;
  }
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
  Row font = MakeLink(
      kActChangeFont, L"字体", L"更换…",
      (settings_->font_face + L" · " + std::to_wstring(font_point_) + L" pt")
          .c_str());
  font.special = kRowFontFace;
  look.rows.push_back(font);

  Row size = MakeSlider(kRowFontPoint, L"字号", 8, 32, font_point_);
  look.rows.push_back(size);

  look.rows.push_back(MakeStyleRow("style/layout/corner_radius"));
  look.rows.push_back(MakeStyleRow("style/layout/shadow_radius"));
  cards->push_back(look);

  Card preview;
  preview.title = L"候选窗预览";
  preview.has_host = true;
  SetRect(&preview.host, 0, 0, 0, Scale(120));
  cards->push_back(preview);
}

void SettingsDialog::BuildInputPage(std::vector<Card>* cards) {
  Card schema;
  schema.title = L"输入方案";
  Row scheme = MakeSegment(kRowSchema, L"方案", {L"拼音", L"五笔 86", L"混输"});
  scheme.value = static_cast<int>(schema_mode_);
  scheme.hint = L"混输时拼音和五笔都能直接打，不用来回切";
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
}

void SettingsDialog::BuildCandidatePage(std::vector<Card>* cards) {
  Card layout;
  layout.title = L"排列";
  layout.rows.push_back(MakeStyleRow("style/layout/type"));
  layout.rows.push_back(MakeStyleRow("style/layout/align_type"));
  cards->push_back(layout);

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
