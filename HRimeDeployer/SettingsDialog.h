#pragma once

#include "resource.h"
#include "UIStyleSettings.h"
#include <CDialogDpiAware.h>
#include <HRimeUI.h>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>

// 统一设置窗口。
class SettingsDialog : public CDialogDpiAware<SettingsDialog> {
 public:
  enum { IDD = IDD_STYLE_SETTING };

  SettingsDialog(UIStyleSettings* settings);
  ~SettingsDialog();

  // 对话框里点过「重新部署」之后，Configurator 不必再部署一次。
  bool deployed_externally() const { return deployed_externally_; }

 protected:
  struct Row {
    enum class Kind { kSegment, kSwitch, kSlider, kLink, kText };
    Kind kind = Kind::kText;
    int special = 0;  // RowId：需要特殊读写的行（方案 / 词语联想 / 字体 …）
    int action = 0;  // ActionId：点击要执行的动作（链接行）
    std::wstring label;
    std::wstring hint;
    std::wstring value_text;            // kText 行右侧的只读值
    std::vector<std::wstring> options;  // 分段显示的文案
    std::vector<std::string> values;    // 与 options 对应的配置值
    int value = 0;  // 分段下标 / 开关 0|1 / 滑杆数值
    int min_value = 0;
    int max_value = 100;
    const hrime::StyleKeyInfo* key = nullptr;
    RECT rc = {0, 0, 0, 0};   // 整行
    RECT ctl = {0, 0, 0, 0};  // 右侧控件
    std::vector<RECT> cells;  // 分段的每一格
  };

  struct Card {
    std::wstring title;
    RECT rc = {0, 0, 0, 0};
    std::vector<Row> rows;
    RECT host = {0, 0, 0, 0};  // 卡片内留给列表/预览的区域
    bool has_host = false;
    bool pinned = false;  // 固定在内容区底部，不跟着滚动
  };

  enum RowId {
    kRowNone = 0,
    kRowColorMode = 1,
    kRowSchema = 2,
    kRowWordAssoc = 3,
    kRowFontFace = 4,
    kRowFontPoint = 5,
    kRowDictTitle = 6,
    kRowFontReset = 9,
    kRowUserDict = 10,
    kRowSpellingHints = 12,
    kRowCmdAscii = 13,
    kRowDictBase = 100,    // + 下标
    kRowFontFamily = 400,  // + 下标
  };

  // 搜索框不在对话框模板里，用自己申请的控件 id。
  enum { kSearchEditId = 0x7401 };

  // 命中码：-2 关闭、-3-i 导航、-1 无，滚动条占两个更靠前的值。
  enum { kHitScrollThumb = -97, kHitScrollTrack = -98 };

  // 页面下标：代码里到处用 magic number 容易错位，统一走这套常量。
  enum PageId {
    kPageLook = 0,
    kPageFont = 1,
    kPageInput = 2,
    kPageCand = 3,
    kPageMore = 4,
    kPageDict = 5,
    kPageService = 6,
    kPageAbout = 7,
    kPageCount = 8,
  };

  enum ActionId {
    kActChangeFont = 1,
    kActDictBackup = 2,
    kActDictRestore = 3,
    kActDictExport = 4,
    kActDictImport = 5,
    kActSyncNow = 6,
    kActRedeploy = 7,
    kActRestartService = 8,
    kActQuitService = 9,
    kActOpenUser = 10,
    kActOpenProgram = 11,
    kActOpenLog = 12,
    kActOpenProject = 13,
    kActOpenReleases = 14,
    kActCheckUpdate = 15,
    kActEditAppSchemas = 16,
    kActBackupExport = 17,
    kActBackupRestore = 18,
  };

  BEGIN_MSG_MAP(SettingsDialog)
  MESSAGE_HANDLER(WM_INITDIALOG, OnInitDialog)
  MESSAGE_HANDLER(WM_NCCALCSIZE, OnNcCalcSize)
  MESSAGE_HANDLER(WM_SIZE, OnSize)
  MESSAGE_HANDLER(WM_SETTINGCHANGE, OnSettingChange)
  MESSAGE_HANDLER(WM_WINDOWPOSCHANGED, OnWindowPosChanged)
  MESSAGE_HANDLER(WM_PAINT, OnPaint)
  MESSAGE_HANDLER(WM_ERASEBKGND, OnEraseBkgnd)
  MESSAGE_HANDLER(WM_DRAWITEM, OnDrawItem)
  MESSAGE_HANDLER(WM_NCHITTEST, OnNcHitTest)
  MESSAGE_HANDLER(WM_GETMINMAXINFO, OnGetMinMaxInfo)
  MESSAGE_HANDLER(WM_SETCURSOR, OnSetCursor)
  MESSAGE_HANDLER(WM_MOUSEMOVE, OnMouseMove)
  MESSAGE_HANDLER(WM_MOUSELEAVE, OnMouseLeave)
  MESSAGE_HANDLER(WM_MOUSEWHEEL, OnMouseWheel)
  MESSAGE_HANDLER(WM_LBUTTONDOWN, OnLButtonDown)
  MESSAGE_HANDLER(WM_LBUTTONUP, OnLButtonUp)
  MESSAGE_HANDLER(WM_CTLCOLOREDIT, OnCtlColorEdit)
  MESSAGE_HANDLER(WM_DPICHANGED, OnDpiChanged)
  MESSAGE_HANDLER(WM_TIMER, OnTimer)
  MESSAGE_HANDLER(WM_CLOSE, OnClose)
  COMMAND_ID_HANDLER(IDOK, OnOK)
  COMMAND_ID_HANDLER(IDCANCEL, OnCancel)
  COMMAND_HANDLER(kSearchEditId, EN_CHANGE, OnSearchChange)
  CHAIN_MSG_MAP(CDialogDpiAware<SettingsDialog>)
  END_MSG_MAP()

  LRESULT OnInitDialog(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnNcCalcSize(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnSize(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnSettingChange(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnGetMinMaxInfo(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnSearchChange(WORD, WORD, HWND, BOOL&);
  LRESULT OnWindowPosChanged(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnPaint(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnEraseBkgnd(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnDrawItem(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnNcHitTest(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnSetCursor(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMouseMove(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMouseLeave(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMouseWheel(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnLButtonDown(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnLButtonUp(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnCtlColorEdit(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnDpiChanged(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnTimer(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnClose(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnOK(WORD, WORD, HWND, BOOL&);
  LRESULT OnCancel(WORD, WORD, HWND, BOOL&);

  // ---- 页面 -------------------------------------------------------------
  void BuildPages();
  void BuildLookPage(std::vector<Card>* cards);
  void BuildFontPage(std::vector<Card>* cards);
  void BuildInputPage(std::vector<Card>* cards);
  void BuildCandidatePage(std::vector<Card>* cards);
  void BuildAdvancedPage(std::vector<Card>* cards);
  void BuildDictPage(std::vector<Card>* cards);
  void BuildServicePage(std::vector<Card>* cards);
  void BuildAboutPage(std::vector<Card>* cards);
  // 搜索：把前五个设置页的卡片都建一遍，挑出标题/说明里命中关键字的行。
  void BuildSearchPage(std::vector<Card>* cards);
  void BuildPage(int page, std::vector<Card>* cards);
  void ApplySearch(const std::wstring& text);

  Row MakeStyleRow(const char* key);
  Row MakeSegment(int id,
                  const wchar_t* label,
                  std::vector<std::wstring> options);
  Row MakeSwitch(int id, const wchar_t* label, const wchar_t* hint);
  Row MakeSlider(int id, const wchar_t* label, int min, int max, int value);
  Row MakeLink(int action,
               const wchar_t* label,
               const wchar_t* ctl_text,
               const wchar_t* hint);

  void LoadRowValue(Row* row);
  bool ApplyRow(Row* row);
  void SyncRowValues();

  // ---- 字典 / 同步 / 服务 -----------------------------------------------
  void ReloadDicts();
  void ReloadFontFamilies();
  std::wstring CurrentFontFace(int target) const;
  bool SetCurrentFontFace(int target, const std::wstring& face);
  void RunAction(int action);
  bool PickOpenFile(std::wstring* path, const wchar_t* title) const;
  bool PickFolder(std::wstring* path, const wchar_t* title) const;
  bool PickSaveFile(std::wstring* path,
                    const wchar_t* title,
                    const wchar_t* default_name) const;
  void FlashStatus(const std::wstring& text, bool error);
  // 部署、重启服务、备份还原要几秒到几十秒。原先只是把光标改成沙漏
  // 然后同步跑，界面一帧不动，看着就是卡死。现在先画一块进度面板
  // 再执行，期间也不响应点击。
  bool busy_ = false;
  std::wstring busy_text_;
  void BeginBusy(const std::wstring& text);
  void EndBusy();
  void DrawBusy(HDC hdc);
  void SetSavedFeedback();

  // ---- 配色页面 ---------------------------------------------------------
  void UpdatePreview();

  // ---- 外观辅助 ---------------------------------------------------------
  int Scale(int value) const;
  void BuildPalette();
  void BuildFonts();
  void DeleteFonts();
  void ApplyWindowChrome();
  void PrepareControls();
  void LoadLogo();
  // rebuild_pages=false 时只重算几何：滚动时页面内容没变，没必要再
  // 把所有行重建一遍（BuildPage 会逐行读 rime 配置，引擎忙着部署时
  // 这些读会阻塞 UI 线程，窗口就卡住了）。
  void Layout(bool rebuild_pages = true);
  void UpdatePreviewAnchor();
  void UpdateHeaderTitle();
  // 圆角交给 DWM：Win11 由系统裁（DWMWA_WINDOW_CORNER_PREFERENCE），
  // Win10 及以下保持直角。以前这里用 SetWindowRgn 自己切圆角，等于把
  // 窗口的 region 抢走，DWM 就不再管这个窗口的圆角/边框/阴影了。
  void ApplyNativeCorner();
  // 系统动画：AnimateWindow 是 user32 的实现，打开/关闭都由系统播，
  // 不自己插值。系统关了显示动画就直接显隐。
  void AnimateShow();
  void CloseWithAnimation(INT_PTR result);
  static bool AnimationsAllowed();
  void DrawChrome(HDC hdc);
  void DrawNav(HDC hdc);
  void DrawNavGlyph(HDC hdc, RECT box, int index, COLORREF color);
  void DrawNavGlyphWrapper(HDC hdc, RECT box, int index, COLORREF color);
  void DrawHeading(HDC hdc);
  void DrawCard(HDC hdc, const Card& card);
  void DrawScrollbar(HDC hdc);
  void DrawRow(HDC hdc, const Row& row);
  void DrawButton(const DRAWITEMSTRUCT& dis);
  void DrawCloseGlyph(HDC hdc);
  void DrawLogo(HDC hdc);
  int HitTest(POINT pt) const;  // 返回 row_index_ 下标，-1 表示没有
  Row* RowAt(POINT pt);
  int RowIndexOf(const Row* row) const;
  void InvalidateRow(int index);
  Row* FindSpecial(int special);
  void SetTab(int tab);
  void ScrollTo(int offset);
  // 字体列表靠 EnumFontFamiliesExW 扫全系统，几百个字体要几百毫秒。
  // 扫一次就够：切页时复用它，别每次都把 UI 线程堵在那里。
  bool font_families_loaded_ = false;

  UIStyleSettings* settings_;
  bool loaded_ = false;
  bool saved_ = false;
  bool deployed_externally_ = false;

  UIStyleSettings::ColorMode color_mode_ =
      UIStyleSettings::ColorMode::kFollowSystem;
  UIStyleSettings::SchemaMode schema_mode_ =
      UIStyleSettings::SchemaMode::kMixed;
  // 打开窗口时的值：「保存」只写用户真改过的项，没改的别碰 rime 的文件
  // （写一次 mtime 就变，等于白跑一遍全量部署）。
  UIStyleSettings::SchemaMode schema_mode_initial_ =
      UIStyleSettings::SchemaMode::kMixed;
  bool word_assoc_ = true;
  bool word_assoc_initial_ = true;
  bool user_dict_ = true;
  bool user_dict_initial_ = true;
  int spelling_hints_ = 8;
  int spelling_hints_initial_ = 8;
  bool cmd_ascii_ = false;
  bool cmd_ascii_initial_ = false;
  int font_point_ = 12;

  std::vector<Card> cards_;
  std::vector<Row*> row_index_;
  std::vector<std::wstring> tab_labels_;
  std::vector<std::wstring> tab_subtitles_;
  RECT tab_rects_[kPageCount] = {};
  int tab_ = 0;
  int tab_count_ = 0;
  int scroll_y_ = 0;
  int scroll_max_ = 0;  // 可滚动内容比可视区高出来的部分
  LONG scroll_view_bottom_ = 0;  // 滚动区下沿（固定尾卡上方）
  RECT scroll_track_ = {0, 0, 0, 0};
  RECT scroll_thumb_ = {0, 0, 0, 0};
  bool scroll_hot_ = false;
  bool scroll_drag_ = false;
  // 搜索：query_ 非空时页面内容改由 BuildSearchPage 生成，导航高亮收起。
  std::wstring query_;
  bool search_mode_ = false;

  // 「明暗模式」保存时需要它判断配色的三态有没有被改过。
  std::string original_color_scheme_;

  std::vector<std::wstring> dicts_;
  int selected_dict_ = -1;
  // 字体页只有一套字体和一个字号，列表里点哪个字族就整组换掉。
  std::vector<std::wstring> font_families_;
  int font_points_[3] = {12, 12, 12};
  std::wstring status_text_;
  bool status_error_ = false;
  UINT_PTR status_timer_ = 0;
  UINT_PTR saved_timer_ = 0;

  CEdit search_;
  // 保存 / 关闭都由代码创建：对话框模板里一个控件都不留，免得哪天模板里的
  // 旧资源又被当成"没用"漏删，直接画到界面上。
  CButton ok_button_;
  CButton cancel_button_;
  std::unique_ptr<hrime::UI> preview_ui_;
  hrime::Context preview_context_;
  hrime::Status preview_status_;

  UINT dpi_ = 96;
  struct Palette {
    COLORREF page, card, field, border, divider, text, text_muted, primary,
        on_primary, chip_bg, chip_text, hover_fill, hover_border;
  } palette_ = {};
  HFONT font_title_ = nullptr;
  HFONT font_page_ = nullptr;
  HFONT font_section_ = nullptr;
  // 字体页要按字族名各建一个 HFONT 才能把名字画成它自己的样子。
  // 一个系统几百个字体，滚动时每帧重建几百个字体对象会直接卡住，
  // 所以按字族缓存；DPI 变化时连同正常字体一起清掉重建。
  std::map<std::wstring, HFONT> preview_fonts_;
  HFONT PreviewFont(const std::wstring& family);
  HFONT font_body_ = nullptr;
  HFONT font_small_ = nullptr;
  HICON logo_ = nullptr;
  HBRUSH page_brush_ = nullptr;
  HBRUSH card_brush_ = nullptr;
  HBRUSH field_brush_ = nullptr;

  RECT logo_rect_ = {0, 0, 0, 0};
  RECT close_rect_ = {0, 0, 0, 0};
  RECT search_rect_ = {0, 0, 0, 0};
  RECT content_rect_ = {0, 0, 0, 0};
  RECT heading_rect_ = {0, 0, 0, 0};
  RECT preview_rect_ = {0, 0, 0, 0};
  // 预览窗口的 layered 位图每次 SetWindowPos 都要重画一遍。滚动时
  // 它是钉在内容区底部的、位置根本没变，所以记住上次的锚点，没变就不动。
  RECT preview_anchor_ = {0, 0, 0, 0};
  bool preview_visible_ = false;
  LONG divider_y_ = 0;
  LONG footer_line_y_ = 0;

  int hot_ = -1;  // 当前悬停：RowId 或 kRowActionBase+n
  int pressed_ = -1;
  int drag_scroll_origin_ = 0;
  POINT drag_origin_ = {0, 0};
  bool tracking_leave_ = false;
};
