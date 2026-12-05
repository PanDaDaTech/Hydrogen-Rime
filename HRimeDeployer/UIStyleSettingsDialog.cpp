#include "stdafx.h"
#include "UIStyleSettingsDialog.h"
#include "UIStyleSettings.h"
#include "Configurator.h"
#include "FontSettingDialog.h"
#include <HRimeUtility.h>
#include <HRimeStyleColor.h>
#include <algorithm>

static bool IsValidColorValue(const std::string& value) {
  unsigned int parsed = 0;
  return hrime::ParseColorValue(value, hrime::COLOR_ABGR, &parsed);
}

namespace {

// Brand tokens live in HRimeDeployer/UIStyleSettingsDialog.h (Palette); these
// helpers only mix and paint them.

COLORREF Mix(COLORREF base, COLORREF tint, int percent) {
  const int r =
      (GetRValue(base) * (100 - percent) + GetRValue(tint) * percent) / 100;
  const int g =
      (GetGValue(base) * (100 - percent) + GetGValue(tint) * percent) / 100;
  const int b =
      (GetBValue(base) * (100 - percent) + GetBValue(tint) * percent) / 100;
  return RGB(r, g, b);
}

void FillRoundRect(HDC hdc,
                   const RECT& rc,
                   int radius,
                   COLORREF fill,
                   COLORREF border,
                   int border_width) {
  if (rc.right <= rc.left || rc.bottom <= rc.top)
    return;
  if (radius <= 0) {
    HBRUSH brush = CreateSolidBrush(fill);
    FillRect(hdc, &rc, brush);
    DeleteObject(brush);
  } else {
    HBRUSH brush = CreateSolidBrush(fill);
    HGDIOBJ old_brush = SelectObject(hdc, brush);
    HGDIOBJ old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius * 2,
              radius * 2);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    DeleteObject(brush);
  }
  if (border_width <= 0)
    return;
  HPEN pen = CreatePen(PS_SOLID, border_width, border);
  HGDIOBJ old_pen = SelectObject(hdc, pen);
  HGDIOBJ old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
  RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius * 2, radius * 2);
  SelectObject(hdc, old_brush);
  SelectObject(hdc, old_pen);
  DeleteObject(pen);
}

void DrawTextWith(HDC hdc,
                  const std::wstring& text,
                  RECT rc,
                  HFONT font,
                  COLORREF color,
                  UINT format) {
  if (text.empty())
    return;
  HGDIOBJ old_font = font ? SelectObject(hdc, font) : nullptr;
  const COLORREF old_color = SetTextColor(hdc, color);
  const int old_mode = SetBkMode(hdc, TRANSPARENT);
  DrawTextW(hdc, text.c_str(), static_cast<int>(text.size()), &rc, format);
  SetBkMode(hdc, old_mode);
  SetTextColor(hdc, old_color);
  if (old_font)
    SelectObject(hdc, old_font);
}

int TextWidth(HDC hdc, HFONT font, const std::wstring& text) {
  if (!font || text.empty())
    return 0;
  HGDIOBJ old_font = SelectObject(hdc, font);
  SIZE size = {0, 0};
  GetTextExtentPoint32W(hdc, text.c_str(), static_cast<int>(text.size()),
                        &size);
  SelectObject(hdc, old_font);
  return size.cx;
}

void DrawColorSwatch(HDC hdc, const RECT& rc, int color) {
  const int alpha = (color >> 24) & 0xFF;
  const int red = color & 0xFF;
  const int green = (color >> 8) & 0xFF;
  const int blue = (color >> 16) & 0xFF;

  const int dpi = GetDeviceCaps(hdc, LOGPIXELSY);
  const int cell = MulDiv(4, dpi, 96);
  if (cell <= 0)
    return;

  auto blend = [alpha, red, green, blue](COLORREF base) -> COLORREF {
    const int br = GetRValue(base);
    const int bg = GetGValue(base);
    const int bb = GetBValue(base);
    return RGB((red * alpha + br * (255 - alpha)) / 255,
               (green * alpha + bg * (255 - alpha)) / 255,
               (blue * alpha + bb * (255 - alpha)) / 255);
  };

  const COLORREF light = RGB(255, 255, 255);
  const COLORREF dark = RGB(198, 198, 198);

  int row = 0;
  for (LONG y = rc.top; y < rc.bottom; y += cell) {
    int col = 0;
    for (LONG x = rc.left; x < rc.right; x += cell) {
      const COLORREF base = ((row + col) % 2 == 0) ? light : dark;
      RECT cell_rc = {x, y, (x + cell < rc.right) ? x + cell : rc.right,
                      (y + cell < rc.bottom) ? y + cell : rc.bottom};
      HBRUSH brush = CreateSolidBrush(blend(base));
      FillRect(hdc, &cell_rc, brush);
      DeleteObject(brush);
      ++col;
    }
    ++row;
  }

  // A 1px outline keeps the swatch readable on both themes.
  HBRUSH outline = CreateSolidBrush(RGB(0x9A, 0x94, 0x96));
  FrameRect(hdc, &rc, outline);
  DeleteObject(outline);
}

HFONT CreateUiFont(int pixel_height) {
  return CreateFontW(-pixel_height, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                     DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                     ANTIALIASED_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
                     L"Microsoft YaHei UI");
}

BOOL CALLBACK HideStaticProc(HWND hwnd, LPARAM) {
  wchar_t cls[32] = {0};
  if (GetClassNameW(hwnd, cls, 32) && lstrcmpiW(cls, L"Static") == 0)
    ShowWindow(hwnd, SW_HIDE);
  return TRUE;
}

// 一个 style 键归哪一页。0 外观 / 1 输入 / 2 候选窗。字体那六项走「更换字体」
// 对话框，不在这里列；配色方案两项由「外观」页的三态开关接管，也不列。
// 没在这张表里的键（min/max 尺寸、baseline、linespacing、vertical_* 等冷门项）
// 归到候选窗页 —— 宁可多一行，也别让老用户找不到原来能改的东西。
int TabForKey(const std::string& key) {
  static const char* kLook[] = {
      "style/layout/corner_radius",   "style/layout/hilited_corner_radius",
      "style/layout/shadow_radius",   "style/layout/shadow_offset_x",
      "style/layout/shadow_offset_y", "style/antialias_mode",
      "style/label_format",           "style/mark_text",
  };
  static const char* kInput[] = {
      "style/inline_preedit",
      "style/click_to_capture",
      "style/paging_on_scroll",
      "style/hover_type",
      "style/display_tray_icon",
      "style/ascii_tip_follow_cursor",
      "style/enhanced_position",
      "style/preedit_type",
      "style/candidate_abbreviate_length",
  };
  for (const char* k : kLook) {
    if (key == k)
      return 0;
  }
  for (const char* k : kInput) {
    if (key == k)
      return 1;
  }
  return 2;
}

}  // namespace

UIStyleSettingsDialog::UIStyleSettingsDialog(UIStyleSettings* settings)
    : settings_(settings), loaded_(false) {
  tab_labels_ = {L"外观", L"输入", L"候选窗", L"配色"};
}

UIStyleSettingsDialog::~UIStyleSettingsDialog() {
  if (preview_ui_)
    preview_ui_->Destroy(true);
  DeleteFonts();
  if (logo_)
    DestroyIcon(logo_);
  if (page_brush_)
    DeleteObject(page_brush_);
  if (card_brush_)
    DeleteObject(card_brush_);
  if (field_brush_)
    DeleteObject(field_brush_);
}

// ---------------------------------------------------------------------------
// Chrome helpers
// ---------------------------------------------------------------------------

int UIStyleSettingsDialog::Scale(int value) const {
  return MulDiv(value, static_cast<int>(dpi_), 96);
}

void UIStyleSettingsDialog::BuildPalette() {
  // 与 hkeyboard / panda-app 共用的 Ethereal hue=300 令牌（primary
  // #AC89E8，深色 #BC98F9）。设置页原先走 hue 340 玫粉，和应用图标
  // 对不上；换 hue 后三处（图标、设置页、候选窗）才是一个色系。
  const bool dark = IsUserDarkMode() != FALSE;
  if (dark) {
    palette_.page = RGB(0x0E, 0x0C, 0x12);
    palette_.card = RGB(0x1E, 0x1B, 0x23);
    palette_.divider = RGB(0x33, 0x2E, 0x3C);
    palette_.text = RGB(0xCF, 0xCB, 0xD9);
    palette_.text_muted = RGB(0x8E, 0x87, 0x9C);
    palette_.primary = RGB(0xBC, 0x98, 0xF9);
    palette_.on_primary = RGB(0x38, 0x2E, 0x4B);
    palette_.chip_bg = RGB(0x38, 0x31, 0x45);
    palette_.chip_text = RGB(0xB7, 0xA0, 0xE4);
  } else {
    palette_.page = RGB(0xEF, 0xED, 0xF4);
    palette_.card = RGB(0xFF, 0xFF, 0xFF);
    palette_.divider = RGB(0xE4, 0xE0, 0xEC);
    palette_.text = RGB(0x23, 0x20, 0x2A);
    palette_.text_muted = RGB(0x85, 0x7F, 0x8F);
    palette_.primary = RGB(0xAC, 0x89, 0xE8);
    palette_.on_primary = RGB(0x23, 0x20, 0x2A);
    palette_.chip_bg = RGB(0xF1, 0xEB, 0xFD);
    palette_.chip_text = RGB(0x7D, 0x5F, 0xAD);
  }
  palette_.field = Mix(palette_.card, palette_.text, 4);
  palette_.border = Mix(palette_.divider, palette_.card, 30);
  palette_.hover_fill = Mix(palette_.chip_bg, palette_.primary, 16);
  palette_.hover_border = Mix(palette_.divider, palette_.primary, 45);

  if (page_brush_)
    DeleteObject(page_brush_);
  if (card_brush_)
    DeleteObject(card_brush_);
  if (field_brush_)
    DeleteObject(field_brush_);
  page_brush_ = CreateSolidBrush(palette_.page);
  card_brush_ = CreateSolidBrush(palette_.card);
  field_brush_ = CreateSolidBrush(palette_.field);
}

void UIStyleSettingsDialog::DeleteFonts() {
  if (font_title_) {
    DeleteObject(font_title_);
    font_title_ = nullptr;
  }
  if (font_section_) {
    DeleteObject(font_section_);
    font_section_ = nullptr;
  }
  if (font_body_) {
    DeleteObject(font_body_);
    font_body_ = nullptr;
  }
  if (font_small_) {
    DeleteObject(font_small_);
    font_small_ = nullptr;
  }
}

void UIStyleSettingsDialog::BuildFonts() {
  DeleteFonts();
  font_title_ = CreateUiFont(Scale(21));
  font_section_ = CreateUiFont(Scale(14));
  font_body_ = CreateUiFont(Scale(13));
  font_small_ = CreateUiFont(Scale(12));
}

void UIStyleSettingsDialog::ApplyWindowChrome() {
  LONG style = ::GetWindowLongW(m_hWnd, GWL_STYLE);
  style &= ~(WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME);
  style |= WS_POPUP | WS_CLIPCHILDREN;
  ::SetWindowLongW(m_hWnd, GWL_STYLE, style);

  const int width = Scale(768);
  const int height = Scale(680);
  ::SetWindowPos(m_hWnd, nullptr, 0, 0, width, height,
                 SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);

  HRGN region =
      CreateRoundRectRgn(0, 0, width + 1, height + 1, Scale(16), Scale(16));
  ::SetWindowRgn(m_hWnd, region, TRUE);
}

void UIStyleSettingsDialog::PrepareControls() {
  color_value_.ModifyStyle(WS_BORDER, 0);
  style_value_edit_.ModifyStyle(WS_BORDER, 0);
  // The template labels are replaced by the painted header / card titles.
  EnumChildWindows(m_hWnd, HideStaticProc, 0);
  color_schemes_.ShowWindow(SW_HIDE);
  style_value_combo_.ShowWindow(SW_HIDE);

  const int ids[] = {IDOK, IDC_SELECT_FONT, IDC_SET_COLOR, IDC_SET_STYLE};
  for (int id : ids) {
    HWND hwnd = GetDlgItem(id);
    if (!hwnd)
      continue;
    const LONG style = ::GetWindowLongW(hwnd, GWL_STYLE);
    ::SetWindowLongW(hwnd, GWL_STYLE, (style & ~BS_TYPEMASK) | BS_OWNERDRAW);
  }

  if (!cancel_button_.IsWindow()) {
    HWND hwnd = CreateWindowExW(
        0, L"BUTTON", L"取消", WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 0, 10, 10,
        m_hWnd, reinterpret_cast<HMENU>(static_cast<INT_PTR>(IDCANCEL)),
        GetModuleHandleW(nullptr), nullptr);
    if (hwnd) {
      cancel_button_.Attach(hwnd);
      ::SetWindowLongW(hwnd, GWL_STYLE,
                       BS_OWNERDRAW | WS_CHILD | WS_VISIBLE | WS_TABSTOP);
    }
  }

  // Ownerdraw buttons lose the BS_DEFPUSHBUTTON style, so restore the default
  // id explicitly to keep Enter working.
  SendMessageW(m_hWnd, DM_SETDEFID, IDOK, 0);

  if (HWND ok = GetDlgItem(IDOK))
    ::SetWindowTextW(ok, L"保存");
}

void UIStyleSettingsDialog::LoadLogo() {
  if (logo_) {
    DestroyIcon(logo_);
    logo_ = nullptr;
  }
  logo_ = static_cast<HICON>(
      LoadImageW(GetModuleHandleW(nullptr), MAKEINTRESOURCEW(IDI_DEPLOY),
                 IMAGE_ICON, Scale(34), Scale(34), LR_DEFAULTCOLOR));
}

void UIStyleSettingsDialog::RefreshChips() {
  // 三态固定标签，不再从 preset_ 生成 —— 配色方案由系统深浅决定，用户不需要
  // 在方案列表里挑。索引即 UIStyleSettings::ColorMode 的取值。
  scheme_chip_labels_ = {L"跟随系统", L"浅色", L"深色"};
  scheme_chip_modified_.assign(scheme_chip_labels_.size(), false);

  value_chip_labels_.clear();
  if (style_value_combo_.IsWindow()) {
    const int count = style_value_combo_.GetCount();
    for (int i = 0; i < count; ++i) {
      const int length = style_value_combo_.GetLBTextLen(i);
      if (length <= 0) {
        value_chip_labels_.emplace_back();
        continue;
      }
      std::wstring text(length + 1, L'\0');
      style_value_combo_.GetLBText(i, text.data());
      text.resize(length);
      value_chip_labels_.push_back(text);
    }
  }

  Layout();
  InvalidateRect(nullptr, FALSE);
}

int UIStyleSettingsDialog::FlowChips(HDC hdc,
                                     int left,
                                     int right,
                                     int top,
                                     const std::vector<std::wstring>& labels,
                                     std::vector<Chip>* chips) const {
  chips->clear();
  if (labels.empty())
    return 0;
  // 对齐 Hydrogen-Spec 的 DrawSegmented：整条胶囊凹槽里分格，选中项是一枚
  // 内缩的白胶囊加主色描边 —— 不再给每一格单独画边框，所以没有「一排框」。
  const int height = Scale(30);
  const int padx = Scale(16);
  const int min_width = Scale(64);
  std::vector<int> widths(labels.size(), 0);
  int total = 0;
  for (size_t i = 0; i < labels.size(); ++i) {
    int width = TextWidth(hdc, font_small_, labels[i]) + padx * 2;
    if (width < min_width)
      width = min_width;
    widths[i] = width;
    total += width;
  }
  const int avail = right - left;
  if (total > avail && avail > 0 && total > 0) {
    // 塞不下就按比例压缩，保证这一条始终是一行。
    const int original = total;
    total = 0;
    for (size_t i = 0; i < widths.size(); ++i) {
      widths[i] = static_cast<int>(static_cast<long long>(widths[i]) * avail /
                                   original);
      if (widths[i] < Scale(40))
        widths[i] = Scale(40);
      total += widths[i];
    }
  }
  int x = left;
  for (size_t i = 0; i < labels.size(); ++i) {
    Chip chip;
    SetRect(&chip.rc, x, top, x + widths[i], top + height);
    chip.index = static_cast<int>(i);
    chips->push_back(chip);
    x += widths[i];
  }
  return height;
}

void UIStyleSettingsDialog::Layout() {
  if (!font_body_)
    return;
  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  if (client.right <= 0 || client.bottom <= 0)
    return;

  logo_rect_ = {Scale(26), Scale(21), Scale(60), Scale(55)};
  close_rect_ = {client.right - Scale(26) - Scale(30), Scale(23),
                 client.right - Scale(26), Scale(53)};
  divider_y_ = Scale(74);
  footer_line_y_ = Scale(628);

  // Left navigation: one row per section, so a user who only wants another
  // colour scheme never has to look at the candidate-style keys.
  tab_chips_.clear();
  for (size_t i = 0; i < tab_labels_.size(); ++i) {
    Chip chip;
    const int top = Scale(96) + static_cast<int>(i) * Scale(46);
    SetRect(&chip.rc, Scale(20), top, Scale(196), top + Scale(40));
    chip.index = static_cast<int>(i);
    tab_chips_.push_back(chip);
  }

  // One content card, shared by both tabs, with the candidate preview below.
  SetRect(&card_a_, Scale(232), Scale(92), client.right - Scale(26),
          Scale(486));
  SetRect(&preview_card_, Scale(232), Scale(502), client.right - Scale(26),
          Scale(614));
  SetRect(&preview_stage_, preview_card_.left + Scale(12),
          preview_card_.top + Scale(40), preview_card_.right - Scale(12),
          preview_card_.bottom - Scale(10));

  HDC hdc = GetDC();

  const LONG chips_top = card_a_.top + Scale(44);
  const LONG band_top = card_a_.bottom - Scale(44);
  const int chips_left = card_a_.left + Scale(14);
  const int chips_right = card_a_.right - Scale(14);

  const int scheme_chips_height =
      (tab_ == 0) ? FlowChips(hdc, chips_left, chips_right, chips_top,
                              scheme_chip_labels_, &scheme_chips_)
                  : 0;
  if (tab_ != 0)
    scheme_chips_.clear();
  const int value_chips_height =
      (tab_ != 3) ? FlowChips(hdc, chips_left, chips_right, chips_top,
                              value_chip_labels_, &value_chips_)
                  : 0;
  if (tab_ == 3)
    value_chips_.clear();

  RECT apply_a = {card_a_.right - Scale(14) - Scale(56), band_top,
                  card_a_.right - Scale(14), band_top + Scale(32)};
  SetRect(&well_color_rect_, chips_left, band_top, apply_a.left - Scale(8),
          band_top + Scale(32));
  SetRect(&well_style_rect_, well_color_rect_.left, well_color_rect_.top,
          well_color_rect_.right, well_color_rect_.bottom);

  LONG style_list_bottom = 0;
  if (!value_chips_.empty()) {
    const LONG chips_bottom = card_a_.bottom - Scale(14);
    const LONG offset = chips_bottom - (chips_top + value_chips_height);
    for (auto& chip : value_chips_) {
      chip.rc.top += static_cast<int>(offset);
      chip.rc.bottom += static_cast<int>(offset);
    }
    style_list_bottom = value_chips_.front().rc.top - Scale(10);
  } else if (value_edit_mode_) {
    style_list_bottom = band_top - Scale(8);
  } else {
    style_list_bottom = card_a_.bottom - Scale(14);
  }

  ReleaseDC(hdc);

  auto place = [](HWND hwnd, const RECT& rc) {
    if (!hwnd)
      return;
    ::SetWindowPos(hwnd, nullptr, rc.left, rc.top, rc.right - rc.left,
                   rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
  };

  RECT list_a = {card_a_.left + Scale(6), chips_top, card_a_.right - Scale(6),
                 band_top - Scale(8)};
  if (list_a.bottom < list_a.top + Scale(24))
    list_a.bottom = list_a.top + Scale(24);
  RECT list_b = {card_a_.left + Scale(6),
                 chips_top + (tab_ == 0 ? scheme_chips_height + Scale(10) : 0),
                 card_a_.right - Scale(6), style_list_bottom};
  if (list_b.bottom < list_b.top + Scale(24))
    list_b.bottom = list_b.top + Scale(24);

  place(color_list_.m_hWnd, list_a);
  place(style_list_.m_hWnd, list_b);
  place(set_color_.m_hWnd, apply_a);
  place(set_style_.m_hWnd, apply_a);

  auto place_edit = [&](HWND hwnd, const RECT& well, bool visible) {
    if (!hwnd)
      return;
    if (!visible) {
      ::ShowWindow(hwnd, SW_HIDE);
      return;
    }
    ::ShowWindow(hwnd, SW_SHOW);
    RECT inner = well;
    InflateRect(&inner, -1, -1);
    const LONG edit_height = Scale(22);
    const LONG mid = (inner.top + inner.bottom) / 2;
    RECT rc = {inner.left + Scale(8), mid - edit_height / 2,
               inner.right - Scale(8), mid + edit_height / 2};
    place(hwnd, rc);
  };
  const bool colour_tab = tab_ == 3;
  place_edit(color_value_.m_hWnd, well_color_rect_, colour_tab);
  place_edit(style_value_edit_.m_hWnd, well_style_rect_,
             !colour_tab && value_edit_mode_);

  ::ShowWindow(color_list_.m_hWnd, colour_tab ? SW_SHOW : SW_HIDE);
  ::ShowWindow(set_color_.m_hWnd, colour_tab ? SW_SHOW : SW_HIDE);
  ::ShowWindow(style_list_.m_hWnd, colour_tab ? SW_HIDE : SW_SHOW);
  ::ShowWindow(set_style_.m_hWnd,
               (!colour_tab && value_edit_mode_) ? SW_SHOW : SW_HIDE);

  RECT ok_rect = {client.right - Scale(26) - Scale(92), Scale(638),
                  client.right - Scale(26), Scale(670)};
  RECT cancel_rect = {ok_rect.left - Scale(8) - Scale(92), Scale(638),
                      ok_rect.left - Scale(8), Scale(670)};
  RECT font_rect = {Scale(26), Scale(638), Scale(150), Scale(670)};
  place(GetDlgItem(IDOK), ok_rect);
  place(cancel_button_.m_hWnd, cancel_rect);
  place(GetDlgItem(IDC_SELECT_FONT), font_rect);

  SendMessageW(color_list_.m_hWnd, LB_SETITEMHEIGHT, 0, Scale(30));
  SendMessageW(style_list_.m_hWnd, LB_SETITEMHEIGHT, 0, Scale(30));

  const struct {
    HWND hwnd;
    HFONT font;
  } fonts[] = {{color_list_.m_hWnd, font_body_},
               {style_list_.m_hWnd, font_body_},
               {color_value_.m_hWnd, font_body_},
               {style_value_edit_.m_hWnd, font_body_},
               {color_schemes_.m_hWnd, font_body_},
               {style_value_combo_.m_hWnd, font_body_},
               {set_color_.m_hWnd, font_small_},
               {set_style_.m_hWnd, font_small_},
               {GetDlgItem(IDOK), font_body_},
               {cancel_button_.m_hWnd, font_body_},
               {GetDlgItem(IDC_SELECT_FONT), font_body_}};
  for (const auto& item : fonts) {
    if (item.hwnd && item.font)
      SendMessageW(item.hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(item.font),
                   FALSE);
  }
}

void UIStyleSettingsDialog::UpdatePreviewAnchor() {
  if (!preview_ui_)
    return;
  if (preview_stage_.right <= preview_stage_.left ||
      preview_stage_.bottom <= preview_stage_.top)
    return;
  RECT rc = preview_stage_;
  ::MapWindowPoints(m_hWnd, nullptr, reinterpret_cast<POINT*>(&rc), 2);
  preview_ui_->SetPreviewAnchor(rc);
}

// ---------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------

void UIStyleSettingsDialog::DrawLogo(HDC hdc) {
  if (!logo_)
    return;
  DrawIconEx(hdc, logo_rect_.left, logo_rect_.top, logo_,
             logo_rect_.right - logo_rect_.left,
             logo_rect_.bottom - logo_rect_.top, 0, nullptr, DI_NORMAL);
}

void UIStyleSettingsDialog::DrawCloseGlyph(HDC hdc) {
  RECT rc = close_rect_;
  InflateRect(&rc, -Scale(11), -Scale(11));
  HPEN pen = CreatePen(PS_SOLID, Scale(1) + 1,
                       hot_ == HOT_CLOSE ? palette_.text : palette_.text_muted);
  HGDIOBJ old_pen = SelectObject(hdc, pen);
  MoveToEx(hdc, rc.left, rc.top, nullptr);
  LineTo(hdc, rc.right - 1, rc.bottom - 1);
  MoveToEx(hdc, rc.right - 1, rc.top, nullptr);
  LineTo(hdc, rc.left, rc.bottom - 1);
  SelectObject(hdc, old_pen);
  DeleteObject(pen);
}

void UIStyleSettingsDialog::DrawCard(HDC hdc,
                                     const RECT& card,
                                     const wchar_t* title) {
  FillRoundRect(hdc, card, Scale(14), palette_.card, palette_.border, 1);
  RECT bar = {card.left + Scale(14), card.top + Scale(16),
              card.left + Scale(17), card.top + Scale(31)};
  HBRUSH brush = CreateSolidBrush(palette_.primary);
  FillRect(hdc, &bar, brush);
  DeleteObject(brush);
  RECT title_rc = {card.left + Scale(26), card.top + Scale(10),
                   card.right - Scale(14), card.top + Scale(36)};
  DrawTextWith(hdc, title, title_rc, font_section_, palette_.text,
               DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}

void UIStyleSettingsDialog::DrawWell(HDC hdc, const RECT& well) {
  if (well.right <= well.left || well.bottom <= well.top)
    return;
  HBRUSH border = CreateSolidBrush(palette_.border);
  FillRect(hdc, &well, border);
  DeleteObject(border);
  RECT inner = well;
  InflateRect(&inner, -1, -1);
  FillRect(hdc, &inner, field_brush_);
}

void UIStyleSettingsDialog::DrawChips(HDC hdc,
                                      const std::vector<Chip>& chips,
                                      const std::vector<std::wstring>& labels,
                                      int selected,
                                      int hot_base,
                                      const std::vector<bool>& modified) {
  if (chips.empty())
    return;
  // 整条凹槽的底：所有格子共用一个胶囊，格子本身不再画边框。
  RECT track = {chips.front().rc.left, chips.front().rc.top,
                chips.back().rc.right, chips.back().rc.bottom};
  const int radius = (track.bottom - track.top) / 2;
  FillRoundRect(hdc, track, radius, palette_.chip_bg, palette_.chip_bg, 0);
  for (const auto& chip : chips) {
    if (chip.index < 0 || chip.index >= static_cast<int>(labels.size()))
      continue;
    const bool is_selected = chip.index == selected;
    const bool is_hot = !is_selected && hot_ == hot_base + chip.index;
    if (is_selected || is_hot) {
      RECT pill = chip.rc;
      InflateRect(&pill, -Scale(3), -Scale(3));
      if (is_selected)
        FillRoundRect(hdc, pill, Scale(12), palette_.card, palette_.primary, 1);
      else
        FillRoundRect(hdc, pill, Scale(12), palette_.hover_fill,
                      palette_.hover_fill, 0);
    }
    const COLORREF text =
        is_selected ? palette_.chip_text : palette_.text_muted;
    RECT text_rc = chip.rc;
    DrawTextWith(
        hdc, labels[chip.index], text_rc, font_small_, text,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    if (chip.index < static_cast<int>(modified.size()) &&
        modified[chip.index]) {
      RECT dot = {chip.rc.right - Scale(8), chip.rc.top + Scale(6),
                  chip.rc.right - Scale(4), chip.rc.top + Scale(10)};
      HBRUSH brush = CreateSolidBrush(palette_.primary);
      FillRect(hdc, &dot, brush);
      DeleteObject(brush);
    }
  }
}

void UIStyleSettingsDialog::DrawButton(const DRAWITEMSTRUCT& dis) {
  HDC hdc = dis.hDC;
  const RECT rc = dis.rcItem;
  const bool pressed = (dis.itemState & ODS_SELECTED) != 0;
  const bool disabled = (dis.itemState & ODS_DISABLED) != 0;
  const bool on_card = dis.CtlID == IDC_SET_COLOR || dis.CtlID == IDC_SET_STYLE;
  const bool ghost = dis.CtlID == IDC_SELECT_FONT;

  HBRUSH backdrop = CreateSolidBrush(on_card ? palette_.card : palette_.page);
  FillRect(hdc, &rc, backdrop);
  DeleteObject(backdrop);

  COLORREF fill = palette_.chip_bg;
  COLORREF text = palette_.chip_text;
  COLORREF border = palette_.border;
  int border_width = 1;
  if (ghost) {
    fill = pressed ? palette_.hover_fill
                   : (on_card ? palette_.card : palette_.page);
    text = palette_.chip_text;
    border_width = 0;
  } else if (dis.CtlID == IDOK) {
    fill =
        pressed ? Mix(palette_.primary, palette_.text, 12) : palette_.primary;
    text = palette_.on_primary;
    border = palette_.primary;
  } else if (pressed) {
    fill = Mix(palette_.chip_bg, palette_.text, 10);
  }
  if (disabled) {
    fill = palette_.field;
    text = palette_.text_muted;
    border = palette_.border;
    border_width = 1;
  }

  const int radius = on_card ? Scale(8) : Scale(10);
  RECT body = rc;
  InflateRect(&body, -1, -1);
  FillRoundRect(hdc, body, radius, fill, border, border_width);

  wchar_t caption[64] = {0};
  ::GetWindowTextW(dis.hwndItem, caption, 64);
  DrawTextWith(hdc, caption, body, on_card ? font_small_ : font_body_, text,
               DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

  if ((dis.itemState & ODS_FOCUS) && !(dis.itemState & ODS_NOFOCUSRECT)) {
    RECT focus = body;
    InflateRect(&focus, -Scale(4), -Scale(4));
    DrawFocusRect(hdc, &focus);
  }
}

void UIStyleSettingsDialog::DrawTabs(HDC hdc) {
  for (size_t i = 0; i < tab_chips_.size() && i < tab_labels_.size(); ++i) {
    const RECT& rc = tab_chips_[i].rc;
    const bool selected = static_cast<int>(i) == tab_;
    const bool is_hot = !selected && hot_ == HOT_TAB + static_cast<int>(i);
    if (selected || is_hot) {
      FillRoundRect(hdc, rc, Scale(12),
                    selected ? palette_.chip_bg : palette_.hover_fill,
                    selected ? palette_.chip_bg : palette_.hover_border,
                    selected ? 0 : 1);
    }

    const int icon_size = Scale(24);
    RECT icon = {rc.left + Scale(8),
                 rc.top + (rc.bottom - rc.top - icon_size) / 2,
                 rc.left + Scale(8) + icon_size,
                 rc.top + (rc.bottom - rc.top + icon_size) / 2};
    FillRoundRect(
        hdc, icon, Scale(7), selected ? palette_.primary : palette_.field,
        selected ? palette_.primary : palette_.border, selected ? 0 : 1);

    HBRUSH glyph_brush =
        CreateSolidBrush(selected ? palette_.on_primary : palette_.chip_text);
    HGDIOBJ old_brush = SelectObject(hdc, glyph_brush);
    const int cx = (icon.left + icon.right) / 2;
    const int cy = (icon.top + icon.bottom) / 2;
    if (i == 0) {
      // Four swatches read as a colour palette.
      const int cell = Scale(4);
      const int gap = Scale(2);
      const int step = cell + gap;
      RECT top_left = {cx - step, cy - step, cx - step + cell,
                       cy - step + cell};
      RECT top_right = {cx + gap, cy - step, cx + gap + cell, cy - step + cell};
      RECT low_left = {cx - step, cy + gap, cx - step + cell, cy + gap + cell};
      RECT low_right = {cx + gap, cy + gap, cx + gap + cell, cy + gap + cell};
      FillRect(hdc, &top_left, glyph_brush);
      FillRect(hdc, &top_right, glyph_brush);
      FillRect(hdc, &low_left, glyph_brush);
      FillRect(hdc, &low_right, glyph_brush);
    } else {
      // Three candidate rows, the last one shorter.
      RECT row1 = {cx - Scale(6), cy - Scale(6), cx + Scale(6), cy - Scale(3)};
      RECT row2 = {cx - Scale(6), cy - Scale(1), cx + Scale(6), cy + Scale(2)};
      RECT row3 = {cx - Scale(6), cy + Scale(4), cx + Scale(2), cy + Scale(7)};
      FillRect(hdc, &row1, glyph_brush);
      FillRect(hdc, &row2, glyph_brush);
      FillRect(hdc, &row3, glyph_brush);
    }
    SelectObject(hdc, old_brush);
    DeleteObject(glyph_brush);

    RECT label = {icon.right + Scale(10), rc.top, rc.right - Scale(10),
                  rc.bottom};
    DrawTextWith(hdc, tab_labels_[i], label, font_body_,
                 selected ? palette_.chip_text : palette_.text,
                 DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  }
}

void UIStyleSettingsDialog::DrawChrome(HDC hdc) {
  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  FillRect(hdc, &client, page_brush_);

  HBRUSH divider = CreateSolidBrush(palette_.divider);
  RECT line = {client.left, client.top, client.right, client.top + 1};
  FillRect(hdc, &line, divider);
  SetRect(&line, client.left, client.bottom - 1, client.right, client.bottom);
  FillRect(hdc, &line, divider);
  SetRect(&line, client.left, client.top, client.left + 1, client.bottom);
  FillRect(hdc, &line, divider);
  SetRect(&line, client.right - 1, client.top, client.right, client.bottom);
  FillRect(hdc, &line, divider);
  SetRect(&line, Scale(26), divider_y_, client.right - Scale(26),
          divider_y_ + 1);
  FillRect(hdc, &line, divider);
  SetRect(&line, Scale(26), footer_line_y_, client.right - Scale(26),
          footer_line_y_ + 1);
  FillRect(hdc, &line, divider);
  DeleteObject(divider);

  DrawLogo(hdc);

  RECT title_rc = {Scale(72), Scale(10), client.right - Scale(96), Scale(42)};
  DrawTextWith(hdc, L"轻韵", title_rc, font_title_, palette_.text,
               DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  RECT subtitle_rc = {Scale(72), Scale(42), client.right - Scale(96),
                      Scale(66)};
  DrawTextWith(hdc, L"界面风格设置", subtitle_rc, font_small_,
               palette_.text_muted,
               DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

  if (hot_ == HOT_CLOSE)
    FillRoundRect(hdc, close_rect_, Scale(9), palette_.hover_fill,
                  palette_.hover_border, 1);
  DrawCloseGlyph(hdc);

  DrawCard(hdc, card_a_, tab_labels_[tab_].c_str());
  DrawCard(hdc, preview_card_, L"候选窗口预览");

  DrawTabs(hdc);

  if (tab_ == 3) {
    DrawWell(hdc, well_color_rect_);
  } else {
    if (tab_ == 0) {
      DrawChips(hdc, scheme_chips_, scheme_chip_labels_,
                static_cast<int>(color_mode_), HOT_SCHEME_CHIP,
                scheme_chip_modified_);
    }
    DrawChips(hdc, value_chips_, value_chip_labels_,
              style_value_combo_.GetCurSel(), HOT_VALUE_CHIP,
              std::vector<bool>());
    if (value_edit_mode_)
      DrawWell(hdc, well_style_rect_);
  }

  FillRoundRect(hdc, preview_stage_, Scale(10), palette_.field, palette_.border,
                1);
}

LRESULT UIStyleSettingsDialog::OnPaint(UINT, WPARAM, LPARAM, BOOL&) {
  PAINTSTRUCT ps;
  HDC hdc = BeginPaint(&ps);
  DrawChrome(hdc);
  EndPaint(&ps);
  return 0;
}

LRESULT UIStyleSettingsDialog::OnEraseBkgnd(UINT, WPARAM, LPARAM, BOOL&) {
  return 1;
}

// ---------------------------------------------------------------------------
// List boxes
// ---------------------------------------------------------------------------

LRESULT UIStyleSettingsDialog::OnMeasureItem(UINT,
                                             WPARAM,
                                             LPARAM lParam,
                                             BOOL& bHandled) {
  MEASUREITEMSTRUCT* mis = reinterpret_cast<MEASUREITEMSTRUCT*>(lParam);
  if (!mis || (mis->CtlID != IDC_COLOR_LIST && mis->CtlID != IDC_STYLE_LIST))
    return 0;
  mis->itemHeight = Scale(30);
  bHandled = TRUE;
  return TRUE;
}

LRESULT UIStyleSettingsDialog::OnDrawItem(UINT,
                                          WPARAM,
                                          LPARAM lParam,
                                          BOOL& bHandled) {
  DRAWITEMSTRUCT* dis = reinterpret_cast<DRAWITEMSTRUCT*>(lParam);
  if (!dis)
    return 0;

  if (dis->CtlID != IDC_STYLE_LIST && dis->CtlID != IDC_COLOR_LIST &&
      dis->CtlID != IDOK && dis->CtlID != IDCANCEL &&
      dis->CtlID != IDC_SELECT_FONT && dis->CtlID != IDC_SET_COLOR &&
      dis->CtlID != IDC_SET_STYLE) {
    return 0;
  }

  if (dis->CtlID != IDC_STYLE_LIST && dis->CtlID != IDC_COLOR_LIST) {
    DrawButton(*dis);
    bHandled = TRUE;
    return TRUE;
  }

  HDC hdc = dis->hDC;
  const RECT rc = dis->rcItem;
  FillRect(hdc, &rc, card_brush_);
  const bool selected = (dis->itemState & ODS_SELECTED) != 0;
  if (selected) {
    RECT plate = rc;
    InflateRect(&plate, -Scale(6), -Scale(2));
    FillRoundRect(hdc, plate, Scale(8), palette_.chip_bg, palette_.chip_bg, 0);
  }
  const COLORREF text_color = selected ? palette_.chip_text : palette_.text;
  const COLORREF detail_color =
      selected ? palette_.chip_text : palette_.text_muted;
  const int pad = Scale(10);

  if (dis->CtlID == IDC_STYLE_LIST) {
    const auto& keys = hrime::GetStyleKeys();
    if (dis->itemID == static_cast<UINT>(-1) ||
        dis->itemID >= static_cast<UINT>(keys.size()))
      return 0;
    const hrime::StyleKeyInfo& info = keys[dis->itemID];
    std::string current;
    settings_->GetStyleValue(info, &current);
    const auto baseline = original_style_values_.find(info.key);
    const bool modified =
        baseline != original_style_values_.end() && baseline->second != current;

    std::wstring label = u8tow(hrime::Localize(info.label));
    std::wstring detail = u8tow(current);
    if (modified)
      detail += L" +";

    const LONG split = rc.left + (rc.right - rc.left) / 2;
    RECT label_rc = {rc.left + pad, rc.top, split - Scale(6), rc.bottom};
    DrawTextWith(
        hdc, label, label_rc, font_body_, text_color,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    RECT detail_rc = {split, rc.top, rc.right - pad, rc.bottom};
    DrawTextWith(
        hdc, detail, detail_rc, font_small_, detail_color,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    bHandled = TRUE;
    return TRUE;
  }

  if (dis->itemID == static_cast<UINT>(-1) ||
      dis->itemID >= static_cast<UINT>(color_settings_.size()))
    return 0;

  const ColorSettingInfo& item = color_settings_[dis->itemID];
  std::wstring text = u8tow(item.key);
  if (!item.defined)
    text += L" *";

  const int swatch = Scale(18);
  RECT text_rc = {rc.left + pad, rc.top, rc.right - swatch - pad * 2,
                  rc.bottom};
  DrawTextWith(
      hdc, text, text_rc, font_body_, text_color,
      DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);

  RECT swatch_rc = {rc.right - swatch - pad,
                    rc.top + (rc.bottom - rc.top - swatch) / 2, rc.right - pad,
                    rc.top + (rc.bottom - rc.top + swatch) / 2};
  int color = 0;
  if (preview_ui_) {
    if (const int* resolved =
            hrime::GetStyleColorField(preview_ui_->style(), item.key))
      color = *resolved;
  }
  DrawColorSwatch(hdc, swatch_rc, color);
  bHandled = TRUE;
  return TRUE;
}

// ---------------------------------------------------------------------------
// Interaction
// ---------------------------------------------------------------------------

int UIStyleSettingsDialog::HitTest(POINT pt) const {
  if (PtInRect(&close_rect_, pt))
    return HOT_CLOSE;
  for (const auto& chip : tab_chips_) {
    if (PtInRect(&chip.rc, pt))
      return HOT_TAB + chip.index;
  }
  for (const auto& chip : scheme_chips_) {
    if (PtInRect(&chip.rc, pt))
      return HOT_SCHEME_CHIP + chip.index;
  }
  for (const auto& chip : value_chips_) {
    if (PtInRect(&chip.rc, pt))
      return HOT_VALUE_CHIP + chip.index;
  }
  return HOT_NONE;
}

bool UIStyleSettingsDialog::FindHotRect(int hot, RECT* rc) const {
  if (hot == HOT_CLOSE) {
    *rc = close_rect_;
    return true;
  }
  if (hot >= HOT_TAB) {
    const int index = hot - HOT_TAB;
    for (const auto& chip : tab_chips_) {
      if (chip.index == index) {
        *rc = chip.rc;
        return true;
      }
    }
    return false;
  }
  if (hot >= HOT_SCHEME_CHIP && hot < HOT_SCHEME_CHIP + 100) {
    const int index = hot - HOT_SCHEME_CHIP;
    for (const auto& chip : scheme_chips_) {
      if (chip.index == index) {
        *rc = chip.rc;
        return true;
      }
    }
  }
  if (hot >= HOT_VALUE_CHIP) {
    const int index = hot - HOT_VALUE_CHIP;
    for (const auto& chip : value_chips_) {
      if (chip.index == index) {
        *rc = chip.rc;
        return true;
      }
    }
  }
  return false;
}

void UIStyleSettingsDialog::InvalidateHot(int hot) {
  RECT rc;
  if (!FindHotRect(hot, &rc))
    return;
  InflateRect(&rc, Scale(3), Scale(3));
  InvalidateRect(&rc, FALSE);
}

LRESULT UIStyleSettingsDialog::OnNcHitTest(UINT,
                                           WPARAM,
                                           LPARAM lParam,
                                           BOOL& bHandled) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  POINT client = pt;
  ScreenToClient(&client);
  if (client.y >= 0 && client.y < divider_y_ &&
      !PtInRect(&close_rect_, client)) {
    bHandled = TRUE;
    return HTCAPTION;
  }
  bHandled = FALSE;
  return 0;
}

LRESULT UIStyleSettingsDialog::OnSetCursor(UINT,
                                           WPARAM,
                                           LPARAM lParam,
                                           BOOL& bHandled) {
  if (LOWORD(lParam) == HTCLIENT) {
    POINT pt = {0, 0};
    GetCursorPos(&pt);
    ScreenToClient(&pt);
    if (HitTest(pt) != HOT_NONE) {
      SetCursor(LoadCursorW(nullptr, IDC_HAND));
      bHandled = TRUE;
      return TRUE;
    }
  }
  bHandled = FALSE;
  return 0;
}

LRESULT UIStyleSettingsDialog::OnMouseMove(UINT, WPARAM, LPARAM lParam, BOOL&) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  const int hot = HitTest(pt);
  if (hot != hot_) {
    const int previous = hot_;
    hot_ = hot;
    InvalidateHot(previous);
    InvalidateHot(hot_);
  }
  if (!tracking_leave_) {
    TRACKMOUSEEVENT track = {sizeof(track), TME_LEAVE, m_hWnd, 0};
    TrackMouseEvent(&track);
    tracking_leave_ = true;
  }
  return 0;
}

LRESULT UIStyleSettingsDialog::OnMouseLeave(UINT, WPARAM, LPARAM, BOOL&) {
  tracking_leave_ = false;
  if (hot_ != HOT_NONE) {
    const int previous = hot_;
    hot_ = HOT_NONE;
    InvalidateHot(previous);
  }
  return 0;
}

LRESULT UIStyleSettingsDialog::OnLButtonDown(UINT,
                                             WPARAM,
                                             LPARAM lParam,
                                             BOOL& bHandled) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  const int hot = HitTest(pt);
  if (hot == HOT_NONE) {
    bHandled = FALSE;
    return 0;
  }
  pressed_ = hot;
  ::SetCapture(m_hWnd);
  bHandled = TRUE;
  return 0;
}

LRESULT UIStyleSettingsDialog::OnLButtonUp(UINT,
                                           WPARAM,
                                           LPARAM lParam,
                                           BOOL& bHandled) {
  if (pressed_ == HOT_NONE) {
    bHandled = FALSE;
    return 0;
  }
  const int pressed = pressed_;
  pressed_ = HOT_NONE;
  ReleaseCapture();

  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  if (HitTest(pt) != pressed)
    return 0;

  if (pressed == HOT_CLOSE) {
    EndDialog(IDCANCEL);
    return 0;
  }
  if (pressed >= HOT_TAB) {
    SetTab(pressed - HOT_TAB);
    return 0;
  }
  if (pressed >= HOT_SCHEME_CHIP && pressed < HOT_SCHEME_CHIP + 100) {
    SelectScheme(pressed - HOT_SCHEME_CHIP);
    return 0;
  }
  if (pressed >= HOT_VALUE_CHIP) {
    SelectStyleValue(pressed - HOT_VALUE_CHIP);
    return 0;
  }
  return 0;
}

LRESULT UIStyleSettingsDialog::OnCtlColorEdit(UINT,
                                              WPARAM wParam,
                                              LPARAM,
                                              BOOL& bHandled) {
  HDC hdc = reinterpret_cast<HDC>(wParam);
  SetTextColor(hdc, palette_.text);
  SetBkColor(hdc, palette_.field);
  bHandled = TRUE;
  return reinterpret_cast<LRESULT>(field_brush_);
}

LRESULT UIStyleSettingsDialog::OnCtlColorStatic(UINT,
                                                WPARAM wParam,
                                                LPARAM,
                                                BOOL& bHandled) {
  HDC hdc = reinterpret_cast<HDC>(wParam);
  SetTextColor(hdc, palette_.text);
  SetBkColor(hdc, palette_.card);
  bHandled = TRUE;
  return reinterpret_cast<LRESULT>(card_brush_);
}

LRESULT UIStyleSettingsDialog::OnCtlColorListBox(UINT,
                                                 WPARAM wParam,
                                                 LPARAM,
                                                 BOOL& bHandled) {
  HDC hdc = reinterpret_cast<HDC>(wParam);
  SetTextColor(hdc, palette_.text);
  SetBkColor(hdc, palette_.card);
  bHandled = TRUE;
  return reinterpret_cast<LRESULT>(card_brush_);
}

// ---------------------------------------------------------------------------
// Life cycle
// ---------------------------------------------------------------------------

LRESULT UIStyleSettingsDialog::OnInitDialog(UINT, WPARAM, LPARAM, BOOL&) {
  color_schemes_.Attach(GetDlgItem(IDC_COLOR_SCHEME));
  color_list_.Attach(GetDlgItem(IDC_COLOR_LIST));
  color_value_.Attach(GetDlgItem(IDC_COLOR_VALUE));
  set_color_.Attach(GetDlgItem(IDC_SET_COLOR));
  style_list_.Attach(GetDlgItem(IDC_STYLE_LIST));
  style_value_combo_.Attach(GetDlgItem(IDC_STYLE_VALUE_COMBO));
  style_value_edit_.Attach(GetDlgItem(IDC_STYLE_VALUE_EDIT));
  set_style_.Attach(GetDlgItem(IDC_SET_STYLE));

  HDC screen = GetDC();
  dpi_ = static_cast<UINT>(GetDeviceCaps(screen, LOGPIXELSY));
  ReleaseDC(screen);
  if (dpi_ == 0)
    dpi_ = 96;

  BuildPalette();
  BuildFonts();
  ApplyWindowChrome();
  PrepareControls();
  LoadLogo();

  preview_context_.preedit = hrime::Text(L"轻韵zhu ti\u2038");
  hrime::TextAttribute preedit_attribute(2, 8, hrime::HIGHLIGHTED);
  preedit_attribute.range.cursor = 8;
  preview_context_.preedit.attributes.push_back(preedit_attribute);
  preview_context_.cinfo.currentPage = 0;
  preview_context_.cinfo.totalPages = 2;
  preview_context_.cinfo.is_last_page = false;
  preview_context_.cinfo.highlighted = 0;
  preview_context_.cinfo.labels = {hrime::Text(L"1"), hrime::Text(L"2"),
                                   hrime::Text(L"3"), hrime::Text(L"4"),
                                   hrime::Text(L"5")};
  preview_context_.cinfo.candies = {hrime::Text(L"主题"), hrime::Text(L"主"),
                                    hrime::Text(L"提"), hrime::Text(L"体"),
                                    hrime::Text(L"题")};
  // HRime shows candidate words only, so the preview carries no comments.
  preview_context_.cinfo.comments = {hrime::Text(L""), hrime::Text(L""),
                                     hrime::Text(L""), hrime::Text(L""),
                                     hrime::Text(L"")};
  preview_status_.composing = true;
  preview_status_.schema_name = L"轻韵拼音";
  preview_status_.schema_id = L"rime_mint";

  preview_ui_ = std::make_unique<hrime::UI>();
  hrime::UIStyle initial_style;
  if (settings_->LoadPreviewStyle(&initial_style)) {
    initial_style.client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
    preview_ui_->style() = initial_style;
  }
  if (!preview_ui_->Create(m_hWnd, true))
    preview_ui_.reset();

  Populate();
  Layout();
  UpdatePreviewAnchor();
  UpdatePreview();

  SetWindowText(L"轻韵 - 界面风格设置");
  CenterWindow();
  BringWindowToTop();
  return TRUE;
}

LRESULT UIStyleSettingsDialog::OnWindowPosChanged(UINT,
                                                  WPARAM wParam,
                                                  LPARAM lParam,
                                                  BOOL&) {
  LRESULT result =
      ::DefWindowProcW(m_hWnd, WM_WINDOWPOSCHANGED, wParam, lParam);
  UpdatePreviewAnchor();
  return result;
}

LRESULT UIStyleSettingsDialog::OnDpiChanged(UINT,
                                            WPARAM wParam,
                                            LPARAM lParam,
                                            BOOL& bHandled) {
  const UINT new_dpi = HIWORD(wParam);
  bHandled = TRUE;
  if (new_dpi == 0 || new_dpi == dpi_)
    return 0;
  dpi_ = new_dpi;
  BuildPalette();
  BuildFonts();
  LoadLogo();
  const RECT* suggested = reinterpret_cast<const RECT*>(lParam);
  if (suggested) {
    ::SetWindowPos(m_hWnd, nullptr, suggested->left, suggested->top, Scale(768),
                   Scale(608), SWP_NOZORDER | SWP_NOACTIVATE);
  }
  ApplyWindowChrome();
  Layout();
  UpdatePreviewAnchor();
  InvalidateRect(nullptr, TRUE);
  return 0;
}

LRESULT UIStyleSettingsDialog::OnClose(UINT, WPARAM, LPARAM, BOOL&) {
  EndDialog(IDCANCEL);
  return 0;
}

LRESULT UIStyleSettingsDialog::OnCancel(WORD, WORD, HWND, BOOL&) {
  EndDialog(IDCANCEL);
  return 0;
}

LRESULT UIStyleSettingsDialog::OnOK(WORD, WORD, HWND, BOOL&) {
  if (settings_ && (!settings_->ApplyStylePatches() ||
                    !settings_->ApplyColorPatches(original_colors_,
                                                  original_color_scheme_))) {
    ::MessageBoxW(m_hWnd, L"保存样式设置失败。", L"样式设置",
                  MB_ICONWARNING | MB_OK);
    return 0;
  }
  EndDialog(IDOK);
  return 0;
}

LRESULT UIStyleSettingsDialog::OnSelectFont(WORD, WORD, HWND, BOOL&) {
  FontSettingDialog dialog(settings_, m_hWnd);
  if (dialog.ShowDialog() == IDOK) {
    settings_->SetFontFace("style/font_face", wtou8(dialog.m_font_face));
    settings_->SetFontFace("style/label_font_face",
                           wtou8(dialog.m_label_font_face));
    settings_->SetFontFace("style/comment_font_face",
                           wtou8(dialog.m_comment_font_face));
    settings_->SetFontPoint("style/font_point", dialog.m_font_point);
    settings_->SetFontPoint("style/label_font_point",
                            dialog.m_label_font_point);
    settings_->SetFontPoint("style/comment_font_point",
                            dialog.m_comment_font_point);
    UpdatePreview();
  }
  return 0;
}

// ---------------------------------------------------------------------------
// Settings flow
// ---------------------------------------------------------------------------

void UIStyleSettingsDialog::Populate() {
  if (!settings_)
    return;
  std::string active(settings_->GetActiveColorScheme());
  original_color_scheme_ = active;
  settings_->GetPresetColorSchemes(&preset_);
  // 存量配置里若有 color_scheme_dark，就说明本来就在跟随系统；老用户升级后
  // 打开这一页不会再看到需要手选的方案。
  color_mode_ = settings_->GetColorMode();
  settings_->SelectColorScheme(color_mode_ == UIStyleSettings::ColorMode::kDark
                                   ? "win11dark"
                                   : "win11light");
  color_schemes_.ResetContent();
  PopulateColorSettings();
  UpdatePreview();
  PopulateStyleKeys();
  RefreshChips();
  loaded_ = true;
}

LRESULT UIStyleSettingsDialog::OnColorSchemeSelChange(WORD, WORD, HWND, BOOL&) {
  SelectScheme(color_schemes_.GetCurSel());
  return 0;
}

void UIStyleSettingsDialog::SelectScheme(int index) {
  if (index < 0 || index > static_cast<int>(UIStyleSettings::ColorMode::kDark))
    return;
  const auto next = static_cast<UIStyleSettings::ColorMode>(index);
  // 点当前档不该产生任何写盘动作，否则会平白覆盖用户手改过的方案键。
  if (next == color_mode_)
    return;
  color_mode_ = next;
  settings_->SetColorMode(color_mode_);
  PopulateColorSettings();
  RefreshStyleList();
  UpdatePreview();
  RefreshChips();
}

void UIStyleSettingsDialog::SetTab(int tab) {
  if (tab < 0 || tab >= static_cast<int>(tab_labels_.size()) || tab_ == tab)
    return;
  tab_ = tab;
  // 每一页只列自己那组键：换页就得重建列表，否则还是上一页的内容。
  if (tab_ == 3)
    PopulateColorSettings();
  else
    PopulateStyleKeys();
  RefreshChips();
}

LRESULT UIStyleSettingsDialog::OnColorSettingSelChange(WORD,
                                                       WORD,
                                                       HWND,
                                                       BOOL&) {
  UpdateColorValue();
  return 0;
}

void UIStyleSettingsDialog::UpdateColorValue() {
  int index = color_list_.GetCurSel();
  if (index >= 0 && index < static_cast<int>(color_settings_.size())) {
    color_value_.SetWindowText(u8tow(color_settings_[index].value).c_str());
    set_color_.EnableWindow(TRUE);
  } else {
    color_value_.SetWindowText(L"");
    set_color_.EnableWindow(FALSE);
  }
  RefreshChips();
}

std::string UIStyleSettingsDialog::ActiveSchemeId() const {
  return color_mode_ == UIStyleSettings::ColorMode::kDark ? "win11dark"
                                                          : "win11light";
}

void UIStyleSettingsDialog::PopulateColorSettings() {
  color_list_.ResetContent();
  color_settings_.clear();
  const std::string scheme_id = ActiveSchemeId();
  settings_->GetColorSettings(scheme_id, &color_settings_);
  if (original_colors_.find(scheme_id) == original_colors_.end())
    original_colors_[scheme_id] = color_settings_;
  for (const auto& item : color_settings_) {
    std::wstring text = u8tow(item.key);
    if (!item.defined)
      text += L" *";
    color_list_.AddString(text.c_str());
  }
  if (!color_settings_.empty()) {
    color_list_.SetCurSel(0);
    UpdateColorValue();
  }
}

LRESULT UIStyleSettingsDialog::OnSetColor(WORD, WORD, HWND, BOOL&) {
  const std::string scheme_id = ActiveSchemeId();
  int color_index = color_list_.GetCurSel();
  if (color_index < 0 ||
      color_index >= static_cast<int>(color_settings_.size()))
    return 0;
  CString value;
  color_value_.GetWindowText(value);
  std::wstring value_w(value.GetString());
  std::string value_u8 = wtou8(value_w);
  if (!value_u8.empty() && !IsValidColorValue(value_u8)) {
    ::MessageBoxW(
        m_hWnd,
        L"颜色值格式无效。请输入普通整数，或 3、4、6、8 位十六进制颜色值，可带 "
        L"# 或 0x 前缀。",
        L"颜色设置", MB_ICONWARNING | MB_OK);
    return 0;
  }
  if (settings_->SetColorSetting(scheme_id, color_settings_[color_index].key,
                                 value_u8)) {
    modified_schemes_.insert(scheme_id);
    if (value_u8.empty()) {
      const auto baseline = original_colors_.find(scheme_id);
      if (baseline != original_colors_.end()) {
        auto original =
            std::find_if(baseline->second.begin(), baseline->second.end(),
                         [&](const ColorSettingInfo& item) {
                           return item.key == color_settings_[color_index].key;
                         });
        if (original != baseline->second.end())
          color_settings_[color_index] = *original;
        else {
          color_settings_[color_index].value.clear();
          color_settings_[color_index].defined = false;
        }
      } else {
        color_settings_[color_index].value.clear();
        color_settings_[color_index].defined = false;
      }
    } else {
      color_settings_[color_index].value = value_u8;
      color_settings_[color_index].defined = true;
    }
    std::wstring color_name = u8tow(color_settings_[color_index].key);
    if (!color_settings_[color_index].defined)
      color_name += L" *";
    color_list_.DeleteString(color_index);
    color_list_.InsertString(color_index, color_name.c_str());
    color_list_.SetCurSel(color_index);
    UpdateColorValue();
    UpdatePreview();
    bool modified = false;
    const auto baseline = original_colors_.find(scheme_id);
    if (baseline != original_colors_.end() &&
        baseline->second.size() == color_settings_.size()) {
      for (const auto& item : color_settings_) {
        auto original =
            std::find_if(baseline->second.begin(), baseline->second.end(),
                         [&](const ColorSettingInfo& baseline_item) {
                           return baseline_item.key == item.key;
                         });
        if (original == baseline->second.end() ||
            item.defined != original->defined ||
            item.value != original->value) {
          modified = true;
          break;
        }
      }
    } else {
      modified = true;
    }
    if (modified)
      modified_schemes_.insert(scheme_id);
    else
      modified_schemes_.erase(scheme_id);
    // 方案名不再有下拉框要打「+」标记，改完刷新三态 chip 即可。
    RefreshChips();
  }
  return 0;
}

void UIStyleSettingsDialog::UpdatePreview() {
  if (!preview_ui_)
    return;
  hrime::UIStyle style;
  if (!settings_->LoadPreviewStyle(&style))
    return;
  // The real frontend advertises inline-preedit support per session.
  style.client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
  preview_ui_->style() = style;
  preview_ui_->Update(preview_context_, preview_status_);
  preview_ui_->Refresh();
  // Layout-affecting keys (layout/type, margins, spacing, min/max size, ...)
  // change the preview's content size, so re-center it inside its stage.
  UpdatePreviewAnchor();
  preview_ui_->Show();
}

const hrime::StyleKeyInfo* UIStyleSettingsDialog::SelectedStyleKey() const {
  const int index = style_list_.GetCurSel();
  if (index < 0 || index >= static_cast<int>(visible_keys_.size()))
    return nullptr;
  return visible_keys_[index];
}

void UIStyleSettingsDialog::PopulateStyleKeys() {
  style_list_.ResetContent();
  original_style_values_.clear();
  visible_keys_.clear();
  const int page = tab_ == 3 ? -1 : tab_;
  for (const auto& key : hrime::GetStyleKeys()) {
    // 这两项已经由「外观」页的三态开关接管（跟随系统 / 浅色 / 深色）。
    // 继续把它们列成可编辑行，等于给同一个设置留了第二个手动入口。
    const std::string path(key.key);
    if (path == "style/color_scheme" || path == "style/color_scheme_dark")
      continue;
    // 字体六项藏在「更换字体」对话框后面，列表里再列一遍只会让人以为
    // 这里改的和那边改的不是一回事。
    if (path.find("font_face") != std::string::npos ||
        path.find("font_point") != std::string::npos)
      continue;
    if (page >= 0 && TabForKey(path) != page)
      continue;
    visible_keys_.push_back(&key);
    std::string original;
    if (settings_->GetStyleValue(key, &original))
      original_style_values_[key.key] = original;
    style_list_.AddString(u8tow(hrime::Localize(key.label)).c_str());
  }
  if (!visible_keys_.empty()) {
    style_list_.SetCurSel(0);
    UpdateStyleValue();
  }
}

void UIStyleSettingsDialog::RefreshStyleList() {
  // Items are owner-drawn from the live settings, so a redraw is enough to
  // refresh the detail text and the modified "+" marker.
  style_list_.Invalidate(FALSE);
}

bool UIStyleSettingsDialog::ApplyStyleValue(const hrime::StyleKeyInfo& info,
                                            const std::string& value) {
  const auto baseline = original_style_values_.find(info.key);
  const bool restored =
      baseline != original_style_values_.end() && baseline->second == value;
  const bool ok = restored ? settings_->UnsetStyleValue(info.key)
                           : settings_->SetStyleValue(info, value);
  if (ok) {
    RefreshStyleList();
    UpdatePreview();
  }
  return ok;
}

void UIStyleSettingsDialog::UpdateStyleValue() {
  const hrime::StyleKeyInfo* info = SelectedStyleKey();
  style_value_combo_.ResetContent();
  value_edit_mode_ = false;

  if (!info) {
    style_value_edit_.ShowWindow(SW_HIDE);
    set_style_.ShowWindow(SW_HIDE);
    set_style_.EnableWindow(FALSE);
    RefreshChips();
    return;
  }

  std::string current;
  settings_->GetStyleValue(*info, &current);

  if (info->type == hrime::StyleValueType::Int ||
      info->type == hrime::StyleValueType::Str) {
    value_edit_mode_ = true;
    style_value_edit_.ShowWindow(SW_SHOW);
    set_style_.ShowWindow(SW_SHOW);
    set_style_.EnableWindow(TRUE);
    style_value_edit_.SetWindowText(u8tow(current).c_str());
    RefreshChips();
    return;
  }

  // Bool / Enum / Theme are chosen from the self-drawn chip row; the combo box
  // stays hidden and only carries the item list and the current selection.
  style_value_edit_.ShowWindow(SW_HIDE);
  set_style_.ShowWindow(SW_HIDE);

  int select = -1;
  if (info->type == hrime::StyleValueType::Boolean) {
    style_value_combo_.AddString(L"true");
    style_value_combo_.AddString(L"false");
    select = (current == "true") ? 0 : 1;
  } else if (info->type == hrime::StyleValueType::Theme) {
    for (size_t i = 0; i < preset_.size(); ++i) {
      style_value_combo_.AddString(u8tow(preset_[i].name).c_str());
      if (preset_[i].color_scheme_id == current)
        select = static_cast<int>(i);
    }
  } else {  // Enum
    for (size_t i = 0; i < info->choice_count; ++i) {
      style_value_combo_.AddString(
          u8tow(hrime::Localize(info->choices[i].label)).c_str());
      if (info->choices[i].value == current)
        select = static_cast<int>(i);
    }
  }
  style_value_combo_.SetCurSel(select < 0 ? 0 : select);
  RefreshChips();
}

LRESULT UIStyleSettingsDialog::OnStyleListSelChange(WORD, WORD, HWND, BOOL&) {
  UpdateStyleValue();
  return 0;
}

LRESULT UIStyleSettingsDialog::OnStyleValueSelChange(WORD, WORD, HWND, BOOL&) {
  SelectStyleValue(style_value_combo_.GetCurSel());
  return 0;
}

void UIStyleSettingsDialog::SelectStyleValue(int index) {
  const hrime::StyleKeyInfo* info = SelectedStyleKey();
  if (!info || index < 0)
    return;
  style_value_combo_.SetCurSel(index);

  if (info->type == hrime::StyleValueType::Theme) {
    if (index >= static_cast<int>(preset_.size()))
      return;
    const std::string& id = preset_[index].color_scheme_id;
    // The dark scheme is stored as a plain style key; it does not switch the
    // preview's active (light) color scheme.
    if (std::string(info->key) == "style/color_scheme_dark") {
      ApplyStyleValue(*info, id);
      return;
    }
    settings_->SelectColorScheme(id);
    color_schemes_.SetCurSel(index);
    PopulateColorSettings();
    RefreshStyleList();
    UpdatePreview();
    RefreshChips();
    return;
  }

  std::string value;
  if (info->type == hrime::StyleValueType::Boolean) {
    value = (index == 0) ? "true" : "false";
  } else {  // Enum
    if (index >= static_cast<int>(info->choice_count))
      return;
    value = info->choices[index].value;
  }
  ApplyStyleValue(*info, value);
  style_value_combo_.SetCurSel(index);
  RefreshChips();
}

LRESULT UIStyleSettingsDialog::OnSetStyle(WORD, WORD, HWND, BOOL&) {
  const hrime::StyleKeyInfo* info = SelectedStyleKey();
  if (!info || (info->type != hrime::StyleValueType::Int &&
                info->type != hrime::StyleValueType::Str))
    return 0;
  CString value;
  style_value_edit_.GetWindowText(value);
  const std::string value_u8 = wtou8(std::wstring(value.GetString()));
  if (!ApplyStyleValue(*info, value_u8)) {
    ::MessageBoxW(m_hWnd, L"输入的值无效。", L"样式设置",
                  MB_ICONWARNING | MB_OK);
  }
  return 0;
}
