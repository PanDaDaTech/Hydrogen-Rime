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

// The style page is a fixed-size, self-drawn canvas: the dialog template is
// kept only as a host for the two owner-drawn list boxes, the two value edits
// and the push buttons. Everything else (header, cards, chips, dividers) is
// painted in WM_PAINT so the page can follow the HRime design system without
// duplicating a template for each of the four language blocks.
class UIStyleSettingsDialog : public CDialogDpiAware<UIStyleSettingsDialog> {
 public:
  enum { IDD = IDD_STYLE_SETTING };

  UIStyleSettingsDialog(UIStyleSettings* settings);
  ~UIStyleSettingsDialog();

 protected:
  struct Chip {
    RECT rc;
    int index;
  };

  // Colour tokens, resolved once per DPI / theme change.
  struct Palette {
    COLORREF page;
    COLORREF card;
    COLORREF field;
    COLORREF border;
    COLORREF divider;
    COLORREF text;
    COLORREF text_muted;
    COLORREF primary;
    COLORREF on_primary;
    COLORREF chip_bg;
    COLORREF chip_text;
    COLORREF hover_fill;
    COLORREF hover_border;
  };

  enum {
    HOT_NONE = -1,
    HOT_CLOSE = 1,
    HOT_SCHEME_CHIP = 100,
    HOT_VALUE_CHIP = 1000,
    HOT_TAB = 2000,
  };

  BEGIN_MSG_MAP(UIStyleSettingsDialog)
  MESSAGE_HANDLER(WM_INITDIALOG, OnInitDialog)
  MESSAGE_HANDLER(WM_WINDOWPOSCHANGED, OnWindowPosChanged)
  MESSAGE_HANDLER(WM_PAINT, OnPaint)
  MESSAGE_HANDLER(WM_ERASEBKGND, OnEraseBkgnd)
  MESSAGE_HANDLER(WM_MEASUREITEM, OnMeasureItem)
  MESSAGE_HANDLER(WM_DRAWITEM, OnDrawItem)
  MESSAGE_HANDLER(WM_NCHITTEST, OnNcHitTest)
  MESSAGE_HANDLER(WM_SETCURSOR, OnSetCursor)
  MESSAGE_HANDLER(WM_MOUSEMOVE, OnMouseMove)
  MESSAGE_HANDLER(WM_MOUSELEAVE, OnMouseLeave)
  MESSAGE_HANDLER(WM_LBUTTONDOWN, OnLButtonDown)
  MESSAGE_HANDLER(WM_LBUTTONUP, OnLButtonUp)
  MESSAGE_HANDLER(WM_CTLCOLOREDIT, OnCtlColorEdit)
  MESSAGE_HANDLER(WM_CTLCOLORSTATIC, OnCtlColorStatic)
  MESSAGE_HANDLER(WM_CTLCOLORLISTBOX, OnCtlColorListBox)
  MESSAGE_HANDLER(WM_DPICHANGED, OnDpiChanged)
  MESSAGE_HANDLER(WM_CLOSE, OnClose)
  COMMAND_ID_HANDLER(IDOK, OnOK)
  COMMAND_ID_HANDLER(IDCANCEL, OnCancel)
  COMMAND_ID_HANDLER(IDC_SELECT_FONT, OnSelectFont)
  COMMAND_HANDLER(IDC_COLOR_SCHEME, CBN_SELCHANGE, OnColorSchemeSelChange)
  COMMAND_HANDLER(IDC_COLOR_LIST, LBN_SELCHANGE, OnColorSettingSelChange)
  COMMAND_HANDLER(IDC_SET_COLOR, BN_CLICKED, OnSetColor)
  COMMAND_HANDLER(IDC_STYLE_LIST, LBN_SELCHANGE, OnStyleListSelChange)
  COMMAND_HANDLER(IDC_STYLE_VALUE_COMBO, CBN_SELCHANGE, OnStyleValueSelChange)
  COMMAND_HANDLER(IDC_SET_STYLE, BN_CLICKED, OnSetStyle)
  CHAIN_MSG_MAP(CDialogDpiAware<UIStyleSettingsDialog>)
  END_MSG_MAP()

  LRESULT OnInitDialog(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnWindowPosChanged(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnPaint(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnEraseBkgnd(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMeasureItem(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnDrawItem(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnNcHitTest(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnSetCursor(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMouseMove(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnMouseLeave(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnLButtonDown(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnLButtonUp(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnCtlColorEdit(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnCtlColorStatic(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnCtlColorListBox(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnDpiChanged(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnClose(UINT, WPARAM, LPARAM, BOOL&);
  LRESULT OnOK(WORD, WORD code, HWND, BOOL&);
  LRESULT OnCancel(WORD, WORD code, HWND, BOOL&);
  LRESULT OnSelectFont(WORD, WORD code, HWND, BOOL&);
  LRESULT OnColorSchemeSelChange(WORD, WORD, HWND, BOOL&);
  LRESULT OnColorSettingSelChange(WORD, WORD, HWND, BOOL&);
  LRESULT OnSetColor(WORD, WORD, HWND, BOOL&);
  LRESULT OnStyleListSelChange(WORD, WORD, HWND, BOOL&);
  LRESULT OnStyleValueSelChange(WORD, WORD, HWND, BOOL&);
  LRESULT OnSetStyle(WORD, WORD, HWND, BOOL&);

  void Populate();
  void UpdatePreview();
  void PopulateColorSettings();
  void UpdateColorValue();
  void PopulateStyleKeys();
  void UpdateStyleValue();
  void RefreshStyleList();
  bool ApplyStyleValue(const hrime::StyleKeyInfo& info,
                       const std::string& value);
  const hrime::StyleKeyInfo* SelectedStyleKey() const;
  void SelectScheme(int index);
  // 当前正在编辑的那套配色。走三态而不是下拉框 —— 下拉框已不再填充，
  // 它的 GetCurSel() 恒为 -1，继续依赖它会让颜色列表整片空白。
  std::string ActiveSchemeId() const;
  void SelectStyleValue(int index);
  void SetTab(int tab);

  // Chrome
  int Scale(int value) const;
  void BuildPalette();
  void BuildFonts();
  void DeleteFonts();
  void ApplyWindowChrome();
  void PrepareControls();
  void LoadLogo();
  void Layout();
  void RefreshChips();
  void UpdatePreviewAnchor();
  int FlowChips(HDC hdc,
                int left,
                int right,
                int top,
                const std::vector<std::wstring>& labels,
                std::vector<Chip>* chips) const;
  void DrawChrome(HDC hdc);
  void DrawTabs(HDC hdc);
  void DrawCard(HDC hdc, const RECT& card, const wchar_t* title);
  void DrawWell(HDC hdc, const RECT& well);
  void DrawChips(HDC hdc,
                 const std::vector<Chip>& chips,
                 const std::vector<std::wstring>& labels,
                 int selected,
                 int hot_base,
                 const std::vector<bool>& modified);
  void DrawCloseGlyph(HDC hdc);
  void DrawLogo(HDC hdc);
  void DrawButton(const DRAWITEMSTRUCT& dis);
  int HitTest(POINT pt) const;
  bool FindHotRect(int hot, RECT* rc) const;
  void InvalidateHot(int hot);

  UIStyleSettings* settings_;
  bool loaded_;
  // 「跟随系统 / 浅色 / 深色」，取代原来的配色方案下拉与 chip。
  UIStyleSettings::ColorMode color_mode_ =
      UIStyleSettings::ColorMode::kFollowSystem;
  std::vector<ColorSchemeInfo> preset_;
  // style_list_ 里实际展示的行 → 真实键。color_scheme / color_scheme_dark
  // 已由三态开关接管，不再作为可编辑行出现，所以不能直接用 GetStyleKeys()
  // 的下标去索引。
  std::vector<const hrime::StyleKeyInfo*> visible_keys_;
  std::vector<ColorSettingInfo> color_settings_;
  std::set<std::string> modified_schemes_;
  std::map<std::string, std::vector<ColorSettingInfo>> original_colors_;
  std::string original_color_scheme_;
  // Baseline values for exposed style keys, captured when the dialog opens;
  // a key is "modified" (marked with "+") while its current value differs.
  std::map<std::string, std::string> original_style_values_;

  CComboBox color_schemes_;
  CListBox color_list_;
  CEdit color_value_;
  CButton set_color_;
  CListBox style_list_;
  CComboBox style_value_combo_;
  CEdit style_value_edit_;
  CButton set_style_;
  CButton cancel_button_;
  std::unique_ptr<hrime::UI> preview_ui_;
  hrime::Context preview_context_;
  hrime::Status preview_status_;

  // Chrome state
  UINT dpi_ = 96;
  Palette palette_ = {};
  HFONT font_title_ = nullptr;
  HFONT font_section_ = nullptr;
  HFONT font_body_ = nullptr;
  HFONT font_small_ = nullptr;
  HICON logo_ = nullptr;
  HBRUSH page_brush_ = nullptr;
  HBRUSH card_brush_ = nullptr;
  HBRUSH field_brush_ = nullptr;
  RECT logo_rect_ = {0, 0, 0, 0};
  RECT close_rect_ = {0, 0, 0, 0};
  RECT card_a_ = {0, 0, 0, 0};
  RECT preview_card_ = {0, 0, 0, 0};
  RECT preview_stage_ = {0, 0, 0, 0};
  RECT well_color_rect_ = {0, 0, 0, 0};
  RECT well_style_rect_ = {0, 0, 0, 0};
  LONG divider_y_ = 0;
  LONG footer_line_y_ = 0;
  std::vector<std::wstring> scheme_chip_labels_;
  std::vector<bool> scheme_chip_modified_;
  std::vector<std::wstring> value_chip_labels_;
  std::vector<Chip> scheme_chips_;
  std::vector<Chip> value_chips_;
  std::vector<std::wstring> tab_labels_;
  std::vector<Chip> tab_chips_;
  int tab_ = 0;
  bool value_edit_mode_ = false;
  int hot_ = HOT_NONE;
  int pressed_ = HOT_NONE;
  bool tracking_leave_ = false;
};
