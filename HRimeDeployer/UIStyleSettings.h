#pragma once

#include <string>
#include <vector>
#include <map>
#include <rime_levers_api.h>
#include <HRimeIPCData.h>
#include <HRimeStyleKeys.h>

struct ColorSchemeInfo {
  std::string color_scheme_id;
  std::string name;
  std::string author;
};

struct ColorSettingInfo {
  std::string key;
  std::string value;
  bool defined;
};

class UIStyleSettings {
 public:
  UIStyleSettings();
  ~UIStyleSettings();
  UIStyleSettings(const UIStyleSettings&) = delete;
  UIStyleSettings& operator=(const UIStyleSettings&) = delete;
  void InitFontSettings();
  bool SetFontFace(const std::string& key, const std::string& font_face);
  bool SetFontPoint(const std::string& key, int font_point);

  bool GetPresetColorSchemes(std::vector<ColorSchemeInfo>* result);
  std::string GetActiveColorScheme();
  bool SelectColorScheme(const std::string& color_scheme_id);
  bool LoadPreviewStyle(hrime::UIStyle* style) const;
  bool GetColorSettings(const std::string& color_scheme_id,
                        std::vector<ColorSettingInfo>* result);
  bool SetColorSetting(const std::string& color_scheme_id,
                       const std::string& key,
                       const std::string& value);
  bool GetStyleValue(const hrime::StyleKeyInfo& info, std::string* value);
  bool SetStyleValue(const hrime::StyleKeyInfo& info, const std::string& value);
  bool UnsetStyleValue(const std::string& key);
  std::string GetDarkColorScheme();

  // 外观模式。用 color_scheme + color_scheme_dark 两个既有键表达，不新增
  // 配置项：存在 dark 方案就是「跟随系统」，否则按 color_scheme 判浅/深。
  // 这样老用户升级后打开设置页，默认就落在「跟随系统」上，不需要重新选。
  enum class ColorMode { kFollowSystem = 0, kLight = 1, kDark = 2 };
  ColorMode GetColorMode();
  bool SetColorMode(ColorMode mode);
  bool ApplyColorPatches(
      const std::map<std::string, std::vector<ColorSettingInfo>>& originals,
      const std::string& original_color_scheme);
  bool ApplyStylePatches();
  // 保存前重新从磁盘读一次：用户可能在设置页开着的时候改了
  // weasel.custom.yaml（比如 app_schemas），内存里没有这份改动，
  // 直接 save_settings 会把它们覆盖掉。
  bool ReloadFromDisk();

  // 输入方案：拼音 / 五笔 86 / 混输。写的就是 rime 的 schema_list，与安装器
  // 的 InputMode 是同一件事，所以不新增配置项，也不需要单独再弹一个对话框。
  enum class SchemaMode { kPinyin = 0, kWubi = 1, kMixed = 2 };
  SchemaMode GetSchemaMode();
  bool SetSchemaMode(SchemaMode mode);
  // 混输的列表顺序是不是旧的「拼音在前」（那种顺序下混打不生效）。
  bool SchemaOrderStale();
  // 词语联想：码表自带 custom.yaml 里的 enable_word_completion。
  bool GetWordAssoc();
  bool SetWordAssoc(bool enabled);

  // 拼音提示位数：rime_mint 的 spelling_hints，0 表示不显示拼写提示。
  int GetSpellingHints();
  bool SetSpellingHints(int hints);
  // 用户词频：两个码表的 enable_user_dict，关掉就不再学新词。
  bool GetUserDict();
  bool SetUserDict(bool enabled);
  // 命令行窗口默认英文：weasel.custom.yaml 里 cmd.exe / conhost.exe 的
  // ascii_mode，跟 rime 自带 app_options 是同一套机制。
  bool GetCmdAscii();
  bool SetCmdAscii(bool enabled);

  RimeCustomSettings* settings() { return settings_; }
  std::wstring font_face;
  std::wstring label_font_face;
  std::wstring comment_font_face;
  int font_point = 12;
  int label_font_point = 12;
  int comment_font_point = 12;

 private:
  std::wstring original_font_face_;
  std::wstring original_label_font_face_;
  std::wstring original_comment_font_face_;
  int original_font_point_ = 12;
  int original_label_font_point_ = 12;
  int original_comment_font_point_ = 12;
  RimeLeversApi* api_;
  RimeCustomSettings* settings_;
  std::string preview_color_scheme_;
  ColorMode color_mode_ = ColorMode::kFollowSystem;
  // 只有用户真的动过三态开关才写盘，避免打开设置页就覆盖用户手改的配置。
  bool color_mode_dirty_ = false;
  std::map<std::string, std::map<std::string, std::string>>
      preview_color_overrides_;
  // In-memory overrides for style/... keys edited this session. They drive
  // readback and live preview until the dialog commits them.
  std::map<std::string, std::string> preview_style_overrides_;
};
