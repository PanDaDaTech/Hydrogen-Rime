#include "stdafx.h"
#include "SettingsDialog.h"
#include "SettingsActions.h"
#include "UIStyleSettings.h"
#include <HRimeStyleColor.h>
#include <HRimeUtility.h>
#include <algorithm>

// 这个工程没引 commctrl.h，搜索框的「提示文字」消息要自己补。
#ifndef ECM_FIRST
#define ECM_FIRST 0x1500
#endif
#ifndef EM_SETCUEBANNER
#define EM_SETCUEBANNER (ECM_FIRST + 1)
#endif

namespace {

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

void FillCircle(HDC hdc, int cx, int cy, int radius, COLORREF fill) {
  HBRUSH brush = CreateSolidBrush(fill);
  HGDIOBJ old_brush = SelectObject(hdc, brush);
  HGDIOBJ old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
  Ellipse(hdc, cx - radius, cy - radius, cx + radius, cy + radius);
  SelectObject(hdc, old_pen);
  SelectObject(hdc, old_brush);
  DeleteObject(brush);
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

// 字体配置串的首选字族：逗号之后是补充字体与字符范围，比较时要先截掉。
std::wstring PrimaryFamily(const std::wstring& face) {
  const size_t comma = face.find(L',');
  std::wstring head =
      comma == std::wstring::npos ? face : face.substr(0, comma);
  const size_t colon = head.find(L':');
  if (colon != std::wstring::npos)
    head = head.substr(0, colon);
  while (!head.empty() && (head.back() == L' ' || head.back() == L'\t'))
    head.pop_back();
  return head;
}

COLORREF ContrastOn(COLORREF fill) {
  const int luma =
      (GetRValue(fill) * 299 + GetGValue(fill) * 587 + GetBValue(fill) * 114) /
      1000;
  return luma > 150 ? RGB(0x23, 0x20, 0x2A) : RGB(0xFF, 0xFF, 0xFF);
}

BOOL CALLBACK HideStaticProc(HWND hwnd, LPARAM) {
  wchar_t cls[32] = {0};
  if (GetClassNameW(hwnd, cls, 32) && lstrcmpiW(cls, L"Static") == 0)
    ShowWindow(hwnd, SW_HIDE);
  return TRUE;
}

// 与旧设置页同一套字号/字体，避免两个窗口的字重看起来不一样。
HFONT CreateUiFont(int pixel_height) {
  return CreateFontW(-pixel_height, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                     DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                     CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
                     L"Microsoft YaHei UI");
}

constexpr UINT_PTR kStatusTimer = 0x51;
constexpr UINT_PTR kSavedTimer = 0x52;

}  // namespace

SettingsDialog::SettingsDialog(UIStyleSettings* settings)
    : settings_(settings) {
  // 九页：原来分散在托盘菜单与三个对话框里的东西，全在这里。
  tab_labels_ = {L"外观",     L"字体",     L"输入",     L"候选窗", L"更多选项",
                 L"配色微调", L"用户词典", L"算法服务", L"关于"};
  tab_subtitles_ = {L"配色、候选窗与预览",
                    L"正文、标签、注释三组字体与字号",
                    L"方案与输入行为，设好一次就不用管",
                    L"尺寸、边框与圆角",
                    L"尺寸、边框与竖排等冷门项",
                    L"逐项改颜色，不常用",
                    L"备份、恢复、导入导出与同步",
                    L"部署、重启、退出与文件夹",
                    L"版本、主页与组件许可"};
}

SettingsDialog::~SettingsDialog() {
  if (status_timer_)
    KillTimer(status_timer_);
  if (saved_timer_)
    KillTimer(saved_timer_);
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

int SettingsDialog::Scale(int value) const {
  return MulDiv(value, static_cast<int>(dpi_), 96);
}

void SettingsDialog::BuildPalette() {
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
    palette_.on_primary = RGB(0xFF, 0xFF, 0xFF);
    palette_.chip_bg = RGB(0xF1, 0xEB, 0xFD);
    palette_.chip_text = RGB(0x7D, 0x5F, 0xAD);
  }
  palette_.field = Mix(palette_.card, palette_.text, 4);
  palette_.border = Mix(palette_.divider, palette_.card, 30);
  palette_.hover_fill = Mix(palette_.chip_bg, palette_.primary, 14);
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

void SettingsDialog::DeleteFonts() {
  if (font_title_) {
    DeleteObject(font_title_);
    font_title_ = nullptr;
  }
  if (font_page_) {
    DeleteObject(font_page_);
    font_page_ = nullptr;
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

void SettingsDialog::BuildFonts() {
  DeleteFonts();
  font_title_ = CreateUiFont(Scale(20));
  font_page_ = CreateUiFont(Scale(22));
  font_section_ = CreateUiFont(Scale(17));
  font_body_ = CreateUiFont(Scale(14));
  font_small_ = CreateUiFont(Scale(13));
}

void SettingsDialog::ClipWindowRegion() {
  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  if (client.right <= 0 || client.bottom <= 0)
    return;
  // 客户区左上角相对窗口的位置：有非客户区时不能按 0,0 贴，否则整块画面会
  // 偏出去一圈（右边和下边少画、顶上多一条白边）。
  POINT origin = {0, 0};
  ClientToScreen(&origin);
  RECT window = {0, 0, 0, 0};
  GetWindowRect(&window);
  const int dx = origin.x - window.left;
  const int dy = origin.y - window.top;
  // SetWindowRgn 接管 region 的所有权，不能自己再删。
  HRGN region =
      CreateRoundRectRgn(dx, dy, dx + client.right + 1, dy + client.bottom + 1,
                         Scale(12), Scale(12));
  ::SetWindowRgn(m_hWnd, region, TRUE);
}

void SettingsDialog::ApplyWindowChrome() {
  LONG style = ::GetWindowLongW(m_hWnd, GWL_STYLE);
  style &= ~(WS_CAPTION | WS_SYSMENU | WS_BORDER | WS_DLGFRAME);
  // 留 WS_THICKFRAME 给系统做边缘拖拽的手柄（配合 WM_NCHITTEST 返回
  // HTLEFT/HTBOTTOMRIGHT 等），客户区仍然是整块自绘，没有系统边框。
  style |= WS_POPUP | WS_CLIPCHILDREN | WS_THICKFRAME;
  ::SetWindowLongW(m_hWnd, GWL_STYLE, style);

  RECT work = {0, 0, 0, 0};
  SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);

  const int width =
      std::min<int>(work.right - work.left - Scale(80), Scale(1040));
  const int height =
      std::min<int>(work.bottom - work.top - Scale(60), Scale(780));
  const int x = work.left + (work.right - work.left - width) / 2;
  const int y = work.top + (work.bottom - work.top - height) / 2;
  ::SetWindowPos(m_hWnd, nullptr, x, y, width, height,
                 SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
  ClipWindowRegion();
}

void SettingsDialog::PrepareControls() {
  color_value_.ModifyStyle(WS_BORDER, 0);
  EnumChildWindows(m_hWnd, HideStaticProc, 0);

  // 模板里为旧版页面准备的下拉框与第二个列表都不再使用。
  if (HWND hwnd = GetDlgItem(IDC_COLOR_SCHEME))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_STYLE_LIST))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_STYLE_VALUE_COMBO))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_STYLE_VALUE_EDIT))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_SET_STYLE))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_SELECT_FONT))
    ::ShowWindow(hwnd, SW_HIDE);
  if (HWND hwnd = GetDlgItem(IDC_COLOR_LIST))
    ::ShowWindow(hwnd, SW_HIDE);

  const int ids[] = {IDOK, IDC_SET_COLOR};
  for (int id : ids) {
    HWND hwnd = GetDlgItem(id);
    if (!hwnd)
      continue;
    const LONG style = ::GetWindowLongW(hwnd, GWL_STYLE);
    ::SetWindowLongW(hwnd, GWL_STYLE, (style & ~BS_TYPEMASK) | BS_OWNERDRAW);
  }

  if (!cancel_button_.IsWindow()) {
    HWND hwnd = CreateWindowExW(
        0, L"BUTTON", L"关闭", WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 0, 10, 10,
        m_hWnd, reinterpret_cast<HMENU>(static_cast<INT_PTR>(IDCANCEL)),
        GetModuleHandleW(nullptr), nullptr);
    if (hwnd) {
      cancel_button_.Attach(hwnd);
      ::SetWindowLongW(hwnd, GWL_STYLE,
                       BS_OWNERDRAW | WS_CHILD | WS_VISIBLE | WS_TABSTOP);
    }
  }

  SendMessageW(m_hWnd, DM_SETDEFID, IDOK, 0);
  if (HWND ok = GetDlgItem(IDOK))
    ::SetWindowTextW(ok, L"保存");

  // 搜索框：模板里没有这个控件，自己建一个单行编辑框。
  if (!search_.IsWindow()) {
    HWND hwnd = CreateWindowExW(
        0, L"EDIT", L"",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL | ES_LEFT, 0, 0, 10,
        10, m_hWnd,
        reinterpret_cast<HMENU>(static_cast<INT_PTR>(kSearchEditId)),
        GetModuleHandleW(nullptr), nullptr);
    if (hwnd) {
      search_.Attach(hwnd);
      ::SendMessageW(hwnd, EM_SETCUEBANNER, TRUE,
                     reinterpret_cast<LPARAM>(L"搜索设置项…"));
      ::SendMessageW(hwnd, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN,
                     MAKELPARAM(Scale(2), Scale(10)));
    }
  }
}

void SettingsDialog::LoadLogo() {
  if (logo_) {
    DestroyIcon(logo_);
    logo_ = nullptr;
  }
  logo_ = static_cast<HICON>(
      LoadImageW(GetModuleHandleW(nullptr), MAKEINTRESOURCEW(IDI_DEPLOY),
                 IMAGE_ICON, Scale(32), Scale(32), LR_DEFAULTCOLOR));
}

// ---------------------------------------------------------------------------

void SettingsDialog::Layout(bool rebuild_pages) {
  if (!font_body_)
    return;
  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  if (client.right <= 0 || client.bottom <= 0)
    return;

  logo_rect_ = {Scale(26), Scale(18), Scale(58), Scale(50)};
  close_rect_ = {client.right - Scale(26) - Scale(30), Scale(19),
                 client.right - Scale(26), Scale(49)};
  divider_y_ = Scale(68);
  // 页脚跟着客户区走：窗口拉高时内容区变高、拉宽时右边跟着长，而不是写死
  // 690 这种常量（窗口一改大小，卡片就会盖到页脚和按钮上）。
  footer_line_y_ = client.bottom - Scale(56);
  // 设计稿 .ptitle 是 48 高（h1 行高 36）加 .psub 20 高（margin-top -2），
  // 原来整块只给 44，副标题被压到 12px，字直接压在标题下沿。
  heading_rect_ = {Scale(240), divider_y_ + Scale(20), client.right - Scale(28),
                   divider_y_ + Scale(20) + Scale(66)};
  content_rect_ = {Scale(240), heading_rect_.bottom + Scale(16),
                   client.right - Scale(28), footer_line_y_ - Scale(10)};
  if (content_rect_.bottom < content_rect_.top + Scale(80))
    content_rect_.bottom = content_rect_.top + Scale(80);

  tab_count_ = static_cast<int>(tab_labels_.size());
  if (tab_count_ > kPageCount)
    tab_count_ = kPageCount;
  for (int i = 0; i < tab_count_; ++i) {
    const int top = divider_y_ + Scale(20) + i * Scale(46);
    SetRect(&tab_rects_[i], Scale(20), top, Scale(20) + Scale(200),
            top + Scale(38));
  }

  if (rebuild_pages)
    BuildPages();

  HDC hdc = GetDC();

  const int gap = Scale(16);
  // 设计稿 .card 是 padding:18 + h2 line-height:26，行统一 44 高（两行文字
  // 自然撑成 42，和只有一行的行一样高）。之前带说明的行给 58，每行白多出
  // 14px，一张四行的卡片就凭空长 56px，看着就是「上下间距不对劲」。
  //
  // 标题底下再留 8：两行文字会把 44 的行填满（42/44），不留这道缝的话
  // 标题下沿直接贴住第一行，而只有一行的行是居中的、看着松——同一页里
  // 「有的卡贴着、有的卡空一截」，就是这里来的。
  const int title_gap = Scale(8);
  auto card_height = [&](const Card& card) {
    LONG height = Scale(18) + Scale(26) + title_gap;
    for (const auto& row : card.rows)
      height += Scale(44);
    if (card.has_host)
      height += (card.host.bottom - card.host.top) + Scale(12);
    height += Scale(18);
    return height;
  };

  // 「候选窗预览」按设计稿的 position:absolute 语义固定在内容区底部，其余卡片
  // 在它上方滚动。之前它按普通卡片排队，窗口一矮就被裁成半张白板，预览窗口
  // 又被判成「超出可视区」藏起来，于是整张卡是空的。
  int pinned = -1;
  for (size_t i = 0; i < cards_.size(); ++i) {
    if (cards_[i].pinned) {
      pinned = static_cast<int>(i);
      break;
    }
  }

  scroll_view_bottom_ = content_rect_.bottom;
  if (pinned >= 0) {
    Card& card = cards_[pinned];
    // 上边距 + 标题 + 标题下间距 + host 下间距 + 底部留白，跟 card_height
    // 里的口径一致
    const LONG chrome =
        Scale(18) + Scale(26) + title_gap + Scale(12) + Scale(18);
    LONG others = 0;
    for (size_t i = 0; i < cards_.size(); ++i) {
      if (static_cast<int>(i) != pinned)
        others += card_height(cards_[i]) + gap;
    }
    LONG room =
        (content_rect_.bottom - content_rect_.top) - others - chrome - gap;
    room = (std::max)(room, static_cast<LONG>(Scale(64)));
    room = (std::min)(room, static_cast<LONG>(Scale(140)));
    SetRect(&card.host, 0, 0, 0, room);
    scroll_view_bottom_ = content_rect_.bottom - (chrome + room) - gap;
    if (scroll_view_bottom_ < content_rect_.top + Scale(40))
      scroll_view_bottom_ = content_rect_.top + Scale(40);
  }

  // 先定可滚总高、夹住 scroll_y_，再摆卡片：否则缩窗口那一帧会拿旧偏移画，
  // 卡片位置和滚动条对不上。
  LONG scroll_total = 0;
  for (size_t i = 0; i < cards_.size(); ++i) {
    if (static_cast<int>(i) != pinned)
      scroll_total += card_height(cards_[i]) + gap;
  }
  const LONG view_height = scroll_view_bottom_ - content_rect_.top;
  scroll_max_ = static_cast<int>((std::max)(
      0L, (content_rect_.top + scroll_total - gap) - scroll_view_bottom_));
  if (scroll_y_ > scroll_max_)
    scroll_y_ = scroll_max_;
  if (scroll_y_ < 0)
    scroll_y_ = 0;

  LONG y = content_rect_.top - scroll_y_;
  for (size_t i = 0; i < cards_.size(); ++i) {
    if (static_cast<int>(i) == pinned)
      continue;
    Card& card = cards_[i];
    const LONG height = card_height(card);
    card.rc = {content_rect_.left, y, content_rect_.right, y + height};
    y += height + gap;
  }
  if (pinned >= 0) {
    Card& card = cards_[pinned];
    const LONG height = card_height(card);
    card.rc = {content_rect_.left, scroll_view_bottom_ + gap,
               content_rect_.right, scroll_view_bottom_ + gap + height};
  }

  for (auto& card : cards_) {
    // 行内控件的位置
    LONG row_top = card.rc.top + Scale(18) + Scale(26) + title_gap;
    for (auto& row : card.rows) {
      const int row_height = Scale(44);
      SetRect(&row.rc, card.rc.left + Scale(18), row_top,
              card.rc.right - Scale(18), row_top + row_height);
      row.cells.clear();

      const int center_y = (row.rc.top + row.rc.bottom) / 2;
      if (row.kind == Row::Kind::kSegment) {
        std::vector<int> widths;
        int total = 0;
        for (const auto& option : row.options) {
          int w = TextWidth(hdc, font_small_, option) + Scale(26);
          if (w < Scale(72))
            w = Scale(72);
          widths.push_back(w);
          total += w;
        }
        const int max_total = row.rc.right - row.rc.left - Scale(150);
        if (total > max_total && total > 0) {
          for (auto& w : widths)
            w = w * max_total / total;
          total = max_total;
        }
        int x = row.rc.right - total;
        const int height = Scale(30);
        SetRect(&row.ctl, x, center_y - height / 2, row.rc.right,
                center_y + height / 2);
        for (size_t i = 0; i < widths.size(); ++i) {
          RECT cell = {x, row.ctl.top, x + widths[i], row.ctl.bottom};
          row.cells.push_back(cell);
          x += widths[i];
        }
      } else if (row.kind == Row::Kind::kSwitch) {
        const int height = Scale(24);
        SetRect(&row.ctl, row.rc.right - Scale(44), center_y - height / 2,
                row.rc.right, center_y + height / 2);
      } else if (row.kind == Row::Kind::kSlider) {
        const int height = Scale(24);
        SetRect(&row.ctl, row.rc.right - Scale(200), center_y - height / 2,
                row.rc.right, center_y + height / 2);
      } else {
        int width = TextWidth(hdc, font_small_, row.value_text) + Scale(24);
        if (width < Scale(88))
          width = Scale(88);
        const int height = Scale(24);
        SetRect(&row.ctl, row.rc.right - width, center_y - height / 2,
                row.rc.right, center_y + height / 2);
      }
      row_top += row_height;
    }
    if (card.has_host) {
      SetRect(&card.host, card.rc.left + Scale(18), row_top,
              card.rc.right - Scale(18),
              row_top + (card.host.bottom - card.host.top));
    }
  }

  // 滚动条：贴在内容区右侧的留白里，只有内容溢出时才出现。
  SetRect(&scroll_track_, 0, 0, 0, 0);
  SetRect(&scroll_thumb_, 0, 0, 0, 0);
  if (scroll_max_ > 0 && view_height > Scale(60)) {
    scroll_track_ = {client.right - Scale(14), content_rect_.top,
                     client.right - Scale(8), scroll_view_bottom_};
    const LONG track = scroll_track_.bottom - scroll_track_.top;
    LONG thumb = track * view_height / (view_height + scroll_max_);
    thumb = (std::max)(thumb, static_cast<LONG>(Scale(32)));
    if (thumb > track)
      thumb = track;
    const LONG travel = track - thumb;
    const LONG pos = scroll_max_ ? scroll_y_ * travel / scroll_max_ : 0;
    scroll_thumb_ = {scroll_track_.left, scroll_track_.top + pos,
                     scroll_track_.right, scroll_track_.top + pos + thumb};
  }

  ReleaseDC(hdc);

  // 配色页的输入框与「应用」按钮挂在「颜色项」卡片底部。
  RECT well = {0, 0, 0, 0};
  RECT apply = {0, 0, 0, 0};
  if (tab_ == kPageColor && !cards_.empty()) {
    const Card& card = cards_.back();
    if (card.has_host) {
      well = card.host;
      SetRect(&apply, well.right - Scale(64), well.top, well.right,
              well.top + Scale(30));
      well.right = apply.left - Scale(8);
    }
  }
  well_color_rect_ = well;

  auto place = [](HWND hwnd, const RECT& rc, bool visible) {
    if (!hwnd)
      return;
    if (!visible) {
      ::ShowWindow(hwnd, SW_HIDE);
      return;
    }
    ::ShowWindow(hwnd, SW_SHOW);
    ::SetWindowPos(hwnd, nullptr, rc.left, rc.top, rc.right - rc.left,
                   rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
  };

  RECT edit_rc = {0, 0, 0, 0};
  if (well.right > well.left) {
    const int height = Scale(22);
    const int mid = (well.top + well.bottom) / 2;
    SetRect(&edit_rc, well.left + Scale(8), mid - height / 2,
            well.right - Scale(8), mid + height / 2);
  }
  const bool show_edit = edit_rc.right > edit_rc.left &&
                         well.top >= content_rect_.top &&
                         well.bottom <= content_rect_.bottom;
  place(color_value_.m_hWnd, edit_rc, show_edit);
  place(set_color_.m_hWnd, apply, show_edit);
  ::EnableWindow(set_color_.m_hWnd, show_edit);

  // 按钮按设计稿「文字 + 左右各 18」定宽，而不是写死 96——「关闭」两个字
  // 撑出 96 宽会显得空。
  HDC button_dc = GetDC();
  auto button_width = [&](HWND hwnd) {
    wchar_t caption[64] = {0};
    if (hwnd)
      ::GetWindowTextW(hwnd, caption, 64);
    int width = TextWidth(button_dc, font_body_, caption) + Scale(36);
    return (std::max)(width, static_cast<int>(Scale(64)));
  };
  const int ok_width = button_width(GetDlgItem(IDOK));
  const int cancel_width = button_width(cancel_button_.m_hWnd);
  ReleaseDC(button_dc);
  RECT ok_rect = {client.right - Scale(26) - ok_width,
                  footer_line_y_ + Scale(10), client.right - Scale(26),
                  footer_line_y_ + Scale(42)};
  RECT cancel_rect = {ok_rect.left - Scale(10) - cancel_width,
                      footer_line_y_ + Scale(10), ok_rect.left - Scale(10),
                      footer_line_y_ + Scale(42)};
  place(GetDlgItem(IDOK), ok_rect, true);
  place(cancel_button_.m_hWnd, cancel_rect, true);

  // 搜索框：一条圆角输入区，放大镜和描边由父窗口画，输入框只负责文字。
  // 顶栏三个元素同心：logo_rect_ 18~50、close_rect_ 19~49，搜索框也 18~50。
  // 原来搜索框从 14 起，中心比另两个高 4px，看着就是「搜索栏飘在上面」。
  RECT search_box = {Scale(320), Scale(18), client.right - Scale(78),
                     Scale(18) + Scale(32)};
  if (search_box.right > search_box.left + Scale(120)) {
    search_rect_ = search_box;
    const int mid = (search_box.top + search_box.bottom) / 2;
    RECT edit = {search_box.left + Scale(32), mid - Scale(11),
                 search_box.right - Scale(12), mid + Scale(11)};
    place(search_.m_hWnd, edit, true);
  } else {
    SetRect(&search_rect_, 0, 0, 0, 0);
    place(search_.m_hWnd, search_box, false);
  }

  const struct {
    HWND hwnd;
    HFONT font;
  } fonts[] = {{color_value_.m_hWnd, font_body_},
               {set_color_.m_hWnd, font_small_},
               {GetDlgItem(IDOK), font_body_},
               {cancel_button_.m_hWnd, font_body_},
               {search_.m_hWnd, font_body_}};
  for (const auto& item : fonts) {
    if (item.hwnd && item.font)
      SendMessageW(item.hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(item.font),
                   FALSE);
  }
  row_index_.clear();
  for (auto& card : cards_) {
    for (auto& row : card.rows)
      row_index_.push_back(&row);
  }
  hot_ = -1;
  pressed_ = -1;
  UpdateHeaderTitle();
}

void SettingsDialog::UpdatePreviewAnchor() {
  if (!preview_ui_)
    return;
  // 预览只属于「外观」页，其它页要收起来，否则会飘在桌面上。
  const bool out_of_view = preview_rect_.top < content_rect_.top ||
                           preview_rect_.bottom > content_rect_.bottom;
  if (search_mode_ || tab_ != kPageLook ||
      preview_rect_.right <= preview_rect_.left || out_of_view) {
    preview_ui_->Hide();
    return;
  }
  RECT rc = preview_rect_;
  ::MapWindowPoints(m_hWnd, nullptr, reinterpret_cast<POINT*>(&rc), 2);
  preview_ui_->SetPreviewAnchor(rc);
  preview_ui_->Show();
}

// ---------------------------------------------------------------------------

void SettingsDialog::DrawLogo(HDC hdc) {
  if (!logo_)
    return;
  DrawIconEx(hdc, logo_rect_.left, logo_rect_.top, logo_,
             logo_rect_.right - logo_rect_.left,
             logo_rect_.bottom - logo_rect_.top, 0, nullptr, DI_NORMAL);
  // 设计稿左上角是「轻韵 · 设置」一行灰字。之前是 20px 黑字「轻韵」加一行
  // 13px 的页名，两种字号挤在一起，看着像没画完的面包屑。
  const std::wstring page =
      search_mode_ ? (query_.empty() ? std::wstring() : L"搜索：" + query_)
                   : (tab_ >= 0 && tab_ < static_cast<int>(tab_labels_.size())
                          ? tab_labels_[tab_]
                          : std::wstring());
  const std::wstring label = L"轻韵 · " + (page.empty() ? L"设置" : page);
  RECT title = {logo_rect_.right + Scale(12), logo_rect_.top,
                logo_rect_.right + Scale(230), logo_rect_.bottom};
  DrawTextWith(
      hdc, label, title, font_small_, palette_.text_muted,
      DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
}

void SettingsDialog::DrawCloseGlyph(HDC hdc) {
  const bool hot = hot_ == -2;
  const COLORREF color = hot ? palette_.primary : palette_.text_muted;
  if (hot)
    FillRoundRect(hdc, close_rect_, Scale(8), palette_.hover_fill,
                  palette_.hover_fill, 0);
  const int cx = (close_rect_.left + close_rect_.right) / 2;
  const int cy = (close_rect_.top + close_rect_.bottom) / 2;
  const int arm = Scale(6);
  HPEN pen = CreatePen(PS_SOLID, std::max<int>(1, Scale(2)), color);
  HGDIOBJ old_pen = SelectObject(hdc, pen);
  MoveToEx(hdc, cx - arm, cy - arm, nullptr);
  LineTo(hdc, cx + arm, cy + arm);
  MoveToEx(hdc, cx + arm, cy - arm, nullptr);
  LineTo(hdc, cx - arm, cy + arm);
  SelectObject(hdc, old_pen);
  DeleteObject(pen);
}

// 每个导航项的图标：都是 24×24 内的线性图形，跟设计稿里那套 SVG 一一对应。
void SettingsDialog::DrawNavGlyph(HDC hdc,
                                  RECT box,
                                  int index,
                                  COLORREF color) {
  const int cx = (box.left + box.right) / 2;
  const int cy = (box.top + box.bottom) / 2;
  const int arm = Scale(7);
  HPEN pen = CreatePen(PS_SOLID, std::max<int>(1, Scale(1)), color);
  HGDIOBJ old_pen = SelectObject(hdc, pen);
  HGDIOBJ old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
  switch (index) {
    case 0:  // 外观：太阳
      Ellipse(hdc, cx - Scale(3), cy - Scale(3), cx + Scale(3), cy + Scale(3));
      for (int i = 0; i < 4; ++i) {
        const int dx = i == 0 ? -arm : (i == 1 ? arm : 0);
        const int dy = i == 2 ? -arm : (i == 3 ? arm : 0);
        MoveToEx(hdc, cx + dx, cy + dy, nullptr);
        LineTo(hdc, cx + dx * 6 / 10, cy + dy * 6 / 10);
      }
      break;
    case 1:  // 字体：A
      MoveToEx(hdc, cx - Scale(4), cy + Scale(6), nullptr);
      LineTo(hdc, cx, cy - Scale(6));
      LineTo(hdc, cx + Scale(4), cy + Scale(6));
      MoveToEx(hdc, cx - Scale(2), cy + Scale(2), nullptr);
      LineTo(hdc, cx + Scale(2), cy + Scale(2));
      break;
    case 2:  // 输入：键盘
      RoundRect(hdc, cx - Scale(8), cy - Scale(5), cx + Scale(8), cy + Scale(5),
                Scale(4), Scale(4));
      for (int i = -1; i <= 1; ++i) {
        MoveToEx(hdc, cx + i * Scale(4), cy + Scale(2), nullptr);
        LineTo(hdc, cx + i * Scale(4) + Scale(1), cy + Scale(2));
      }
      break;
    case 3:  // 候选窗：窗口 + 候选条
      RoundRect(hdc, cx - Scale(8), cy - Scale(6), cx + Scale(8), cy + Scale(6),
                Scale(3), Scale(3));
      MoveToEx(hdc, cx - Scale(8), cy, nullptr);
      LineTo(hdc, cx + Scale(8), cy);
      break;
    case 4:  // 更多选项：三点
      for (int i = -1; i <= 1; ++i)
        Ellipse(hdc, cx + i * Scale(5) - Scale(1), cy - Scale(1),
                cx + i * Scale(5) + Scale(1), cy + Scale(1));
      break;
    case 5:  // 配色微调：调色盘
      Ellipse(hdc, cx - Scale(7), cy - Scale(7), cx + Scale(7), cy + Scale(6));
      Ellipse(hdc, cx - Scale(3), cy - Scale(1), cx + Scale(1), cy + Scale(3));
      break;
    case 6:  // 用户词典：书
      RoundRect(hdc, cx - Scale(6), cy - Scale(7), cx + Scale(6), cy + Scale(7),
                Scale(2), Scale(2));
      MoveToEx(hdc, cx - Scale(3), cy - Scale(4), nullptr);
      LineTo(hdc, cx - Scale(3), cy + Scale(4));
      break;
    case 7:  // 算法服务：齿轮
      Ellipse(hdc, cx - Scale(5), cy - Scale(5), cx + Scale(5), cy + Scale(5));
      for (int i = 0; i < 4; ++i) {
        const int dx = (i % 2 == 0) ? (i == 0 ? -arm : arm) : 0;
        const int dy = (i % 2 == 1) ? (i == 1 ? -arm : arm) : 0;
        MoveToEx(hdc, cx + dx, cy + dy, nullptr);
        LineTo(hdc, cx + dx * 7 / 10, cy + dy * 7 / 10);
      }
      break;
    default:  // 关于：i
      Ellipse(hdc, cx - Scale(7), cy - Scale(7), cx + Scale(7), cy + Scale(7));
      MoveToEx(hdc, cx, cy - Scale(2), nullptr);
      LineTo(hdc, cx, cy - Scale(2) + 1);
      MoveToEx(hdc, cx, cy + Scale(1), nullptr);
      LineTo(hdc, cx, cy + Scale(4));
      break;
  }
  SelectObject(hdc, old_brush);
  SelectObject(hdc, old_pen);
  DeleteObject(pen);
}

void SettingsDialog::DrawNavGlyphWrapper(HDC hdc,
                                         RECT box,
                                         int index,
                                         COLORREF color) {
  DrawNavGlyph(hdc, box, index, color);
}

// 页标题 + 副标题，位置与设计稿 .ptitle / .psub 一致。
void SettingsDialog::DrawHeading(HDC hdc) {
  // 搜索态也要有页标题：没有它，结果卡会直接顶到标题区，跟其它页对不上。
  std::wstring title;
  std::wstring subtitle;
  if (search_mode_) {
    title = L"搜索";
    subtitle = L"在全部设置页里按名称与说明找，结果可以直接改";
  } else {
    if (tab_ >= 0 && tab_ < static_cast<int>(tab_labels_.size()))
      title = tab_labels_[tab_];
    if (tab_ >= 0 && tab_ < static_cast<int>(tab_subtitles_.size()))
      subtitle = tab_subtitles_[tab_];
  }
  // 左侧 4×24 主色条
  RECT bar = {heading_rect_.left, heading_rect_.top + Scale(7),
              heading_rect_.left + Scale(4), heading_rect_.top + Scale(31)};
  HBRUSH brush = CreateSolidBrush(palette_.primary);
  FillRect(hdc, &bar, brush);
  DeleteObject(brush);
  // 设计稿 .ptitle 是 flex + gap:16，主色条 4 宽，文字从 4+16=20 开始。
  RECT title_rc = {heading_rect_.left + Scale(20), heading_rect_.top,
                   heading_rect_.right, heading_rect_.top + Scale(48)};
  DrawTextWith(hdc, title, title_rc, font_page_, palette_.text,
               DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  if (!subtitle.empty()) {
    RECT sub_rc = {heading_rect_.left + Scale(20),
                   heading_rect_.top + Scale(46), heading_rect_.right,
                   heading_rect_.top + Scale(66)};
    DrawTextWith(
        hdc, subtitle, sub_rc, font_small_, palette_.text_muted,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
  }
}

void SettingsDialog::DrawNav(HDC hdc) {
  for (int i = 0; i < tab_count_; ++i) {
    const RECT& rc = tab_rects_[i];
    // 搜索态下内容不是任何一页，导航就不该继续高亮某一项。
    const bool selected = !search_mode_ && i == tab_;
    if (selected) {
      FillRoundRect(hdc, rc, Scale(10), palette_.chip_bg, palette_.chip_bg, 0);
      RECT dot = {rc.left + Scale(4), rc.top + Scale(13), rc.left + Scale(7),
                  rc.top + Scale(21)};
      HBRUSH brush = CreateSolidBrush(palette_.primary);
      FillRect(hdc, &dot, brush);
      DeleteObject(brush);
    } else if (!search_mode_ && hot_ == -3 - i) {
      FillRoundRect(hdc, rc, Scale(10), palette_.hover_fill,
                    palette_.hover_fill, 0);
    }
    RECT glyph = {rc.left + Scale(11), (rc.top + rc.bottom) / 2 - Scale(15),
                  rc.left + Scale(41), (rc.top + rc.bottom) / 2 + Scale(15)};
    DrawNavGlyph(hdc, glyph, i,
                 selected ? palette_.chip_text : palette_.text_muted);
    RECT text = {rc.left + Scale(45), rc.top, rc.right - Scale(8), rc.bottom};
    DrawTextWith(hdc, tab_labels_[i], text, font_body_,
                 selected ? palette_.chip_text : palette_.text,
                 DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  }
}

void SettingsDialog::DrawChrome(HDC hdc) {
  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  DrawLogo(hdc);
  DrawCloseGlyph(hdc);
  // 搜索框：圆角底板 + 1px 内描边 + 放大镜，跟设计稿 .search 一致。输入框
  // 是子窗口，只占图标右边那块，背景用卡片色，看不出边界。
  if (search_rect_.right > search_rect_.left) {
    FillRoundRect(hdc, search_rect_, Scale(9), palette_.card, palette_.border,
                  1);
    const int cx = search_rect_.left + Scale(19);
    const int cy = (search_rect_.top + search_rect_.bottom) / 2;
    const int r = Scale(5);
    HPEN pen =
        CreatePen(PS_SOLID, std::max<int>(1, Scale(1)), palette_.text_muted);
    HGDIOBJ old_pen = SelectObject(hdc, pen);
    HGDIOBJ old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
    MoveToEx(hdc, cx + r - Scale(1), cy + r - Scale(1), nullptr);
    LineTo(hdc, cx + r + Scale(3), cy + r + Scale(3));
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    DeleteObject(pen);
  }
  RECT line = {Scale(16), divider_y_, client.right - Scale(16), divider_y_ + 1};
  HBRUSH brush = CreateSolidBrush(palette_.divider);
  FillRect(hdc, &line, brush);
  DeleteObject(brush);
}

void SettingsDialog::UpdateHeaderTitle() {
  std::wstring title = L"轻韵 HRime";
  if (search_mode_ && !query_.empty())
    title += L" · 搜索";
  else if (tab_ >= 0 && tab_ < static_cast<int>(tab_labels_.size()))
    title += L" · " + tab_labels_[tab_];
  // 无边框窗口没有系统标题栏，但标题仍要跟着页面走：任务栏、任务管理器、
  // 辅助工具读到的都是这个名字。
  ::SetWindowTextW(m_hWnd, title.c_str());
}

void SettingsDialog::DrawCard(HDC hdc, const Card& card) {
  FillRoundRect(hdc, card.rc, Scale(14), palette_.card, palette_.border, 1);
  RECT bar = {card.rc.left + Scale(18), card.rc.top + Scale(18),
              card.rc.left + Scale(21), card.rc.top + Scale(34)};
  HBRUSH brush = CreateSolidBrush(palette_.primary);
  FillRect(hdc, &bar, brush);
  DeleteObject(brush);
  RECT title = {card.rc.left + Scale(28), card.rc.top + Scale(18),
                card.rc.right - Scale(16), card.rc.top + Scale(44)};
  DrawTextWith(hdc, card.title, title, font_section_, palette_.text,
               DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}

// 细滚动条：只在内容比可视区高的时候出现，没有它用户根本不知道下面还有东西。
void SettingsDialog::DrawScrollbar(HDC hdc) {
  if (scroll_thumb_.bottom <= scroll_thumb_.top)
    return;
  const int radius = Scale(3);
  HBRUSH track = CreateSolidBrush(palette_.field);
  HGDIOBJ old_brush = SelectObject(hdc, track);
  HGDIOBJ old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
  RoundRect(hdc, scroll_track_.left, scroll_track_.top, scroll_track_.right,
            scroll_track_.bottom, radius * 2, radius * 2);
  SelectObject(hdc, old_brush);
  DeleteObject(track);
  const COLORREF thumb_color =
      scroll_hot_ || scroll_drag_
          ? palette_.primary
          : Mix(palette_.divider, palette_.text_muted, 40);
  FillRoundRect(hdc, scroll_thumb_, radius, thumb_color, thumb_color, 0);
  SelectObject(hdc, old_pen);
}

void SettingsDialog::DrawRow(HDC hdc, const Row& row) {
  const int index = RowIndexOf(&row);
  const bool hot = index >= 0 && index == hot_;

  // 词典条目：整行可选，选中态用主色底。
  if (row.special >= kRowDictBase && row.special < kRowColorItem) {
    const int dict_index = row.special - kRowDictBase;
    const bool selected = dict_index == selected_dict_;
    RECT pill = row.rc;
    InflateRect(&pill, Scale(4), -Scale(4));
    if (selected)
      FillRoundRect(hdc, pill, Scale(8), palette_.chip_bg, palette_.primary, 1);
    else if (hot)
      FillRoundRect(hdc, pill, Scale(8), palette_.hover_fill,
                    palette_.hover_fill, 0);
    DrawTextWith(
        hdc, row.label, row.rc, font_body_,
        selected ? palette_.chip_text : palette_.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    return;
  }

  // 颜色项：键名 + 色块 + 十六进制值，点哪一行就编辑哪一行。
  if (row.special >= kRowColorItem && row.special < kRowFontFamily) {
    const int color_index = row.special - kRowColorItem;
    const bool selected = color_index == selected_color_;
    RECT pill = row.rc;
    InflateRect(&pill, Scale(4), -Scale(4));
    if (selected)
      FillRoundRect(hdc, pill, Scale(8), palette_.chip_bg, palette_.chip_bg, 0);
    else if (hot)
      FillRoundRect(hdc, pill, Scale(8), palette_.hover_fill,
                    palette_.hover_fill, 0);
    RECT name = {row.rc.left + Scale(10), row.rc.top, row.rc.right - Scale(150),
                 row.rc.bottom};
    DrawTextWith(
        hdc, row.label, name, font_body_, palette_.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    RECT swatch = {row.rc.right - Scale(140), row.rc.top + Scale(13),
                   row.rc.right - Scale(114), row.rc.top + Scale(31)};
    unsigned int parsed = 0;
    if (hrime::ParseColorValue(wtou8(row.value_text), hrime::COLOR_ABGR,
                               &parsed)) {
      const int alpha = (parsed >> 24) & 0xFF;
      const COLORREF fill =
          RGB(parsed & 0xFF, (parsed >> 8) & 0xFF, (parsed >> 16) & 0xFF);
      const COLORREF base =
          alpha < 255 ? Mix(palette_.card, fill, alpha * 100 / 255) : fill;
      FillRoundRect(hdc, swatch, Scale(4), base, palette_.border, 1);
    }
    RECT value = {row.rc.right - Scale(108), row.rc.top,
                  row.rc.right - Scale(10), row.rc.bottom};
    DrawTextWith(hdc, row.value_text, value, font_small_, palette_.text_muted,
                 DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    return;
  }

  // 字体族：每个名字用自己那套字形画出来，看名字就等于看效果。
  if (row.special >= kRowFontFamily) {
    const int family_index = row.special - kRowFontFamily;
    const bool selected =
        family_index >= 0 &&
        family_index < static_cast<int>(font_families_.size()) &&
        font_families_[family_index] ==
            PrimaryFamily(CurrentFontFace(font_target_));
    RECT pill = row.rc;
    InflateRect(&pill, Scale(4), -Scale(4));
    if (selected)
      FillRoundRect(hdc, pill, Scale(8), palette_.chip_bg, palette_.primary, 1);
    else if (hot)
      FillRoundRect(hdc, pill, Scale(8), palette_.hover_fill,
                    palette_.hover_fill, 0);
    RECT text = {row.rc.left + Scale(10), row.rc.top, row.rc.right - Scale(10),
                 row.rc.bottom};
    // 只做一行预览字体，画完即删：字族名用自己渲染才有意义。
    LOGFONTW lf = {0};
    lf.lfHeight = -Scale(13);
    lf.lfWeight = FW_NORMAL;
    lf.lfCharSet = DEFAULT_CHARSET;
    wcsncpy_s(lf.lfFaceName, LF_FACESIZE, row.label.c_str(), _TRUNCATE);
    HFONT preview = CreateFontIndirectW(&lf);
    DrawTextWith(
        hdc, row.label, text, preview ? preview : font_body_,
        selected ? palette_.chip_text : palette_.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    if (preview)
      DeleteObject(preview);
    return;
  }

  RECT label_rc = {row.rc.left, row.rc.top, row.ctl.left - Scale(12),
                   row.rc.bottom};

  const bool two_lines = !row.hint.empty();
  if (two_lines) {
    RECT top = {row.rc.left, row.rc.top + Scale(1), label_rc.right,
                row.rc.top + Scale(23)};
    DrawTextWith(hdc, row.label, top, font_body_, palette_.text,
                 DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    RECT bottom = {row.rc.left, row.rc.top + Scale(23), label_rc.right,
                   row.rc.top + Scale(43)};
    DrawTextWith(
        hdc, row.hint, bottom, font_small_, palette_.text_muted,
        DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
  } else {
    DrawTextWith(hdc, row.label, label_rc, font_body_, palette_.text,
                 DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  }

  if (row.kind == Row::Kind::kSegment) {
    if (row.cells.empty())
      return;
    const RECT track = {row.cells.front().left, row.ctl.top,
                        row.cells.back().right, row.ctl.bottom};
    FillRoundRect(hdc, track, (track.bottom - track.top) / 2, palette_.chip_bg,
                  palette_.chip_bg, 0);
    for (size_t i = 0; i < row.cells.size(); ++i) {
      const bool selected = static_cast<int>(i) == row.value;
      RECT pill = row.cells[i];
      InflateRect(&pill, -Scale(3), -Scale(3));
      if (selected) {
        FillRoundRect(hdc, pill, Scale(11), palette_.card, palette_.primary, 1);
      } else if (hot) {
        FillRoundRect(hdc, pill, Scale(11), palette_.hover_fill,
                      palette_.hover_fill, 0);
      }
      DrawTextWith(hdc, row.options[i], row.cells[i], font_small_,
                   selected ? palette_.chip_text : palette_.text_muted,
                   DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX |
                       DT_END_ELLIPSIS);
    }
  } else if (row.kind == Row::Kind::kSwitch) {
    const bool on = row.value != 0;
    const RECT& rc = row.ctl;
    const int radius = (rc.bottom - rc.top) / 2;
    FillRoundRect(hdc, rc, radius, on ? palette_.primary : palette_.field,
                  on ? palette_.primary : palette_.border, 1);
    const int knob_radius = radius - Scale(3);
    const int cx = on ? rc.right - radius : rc.left + radius;
    FillCircle(hdc, cx, (rc.top + rc.bottom) / 2, knob_radius,
               on ? palette_.on_primary : palette_.text_muted);
  } else if (row.kind == Row::Kind::kSlider) {
    const RECT& rc = row.ctl;
    RECT track = {rc.left, (rc.top + rc.bottom) / 2 - Scale(2),
                  rc.left + Scale(140), (rc.top + rc.bottom) / 2 + Scale(2)};
    FillRoundRect(hdc, track, Scale(2), palette_.chip_bg, palette_.chip_bg, 0);
    const int span = row.max_value - row.min_value;
    const int ratio = span > 0 ? (row.value - row.min_value) * 1000 / span : 0;
    RECT filled = track;
    filled.right = track.left + (track.right - track.left) * ratio / 1000;
    if (filled.right > filled.left)
      FillRoundRect(hdc, filled, Scale(2), palette_.primary, palette_.primary,
                    0);
    const int knob_cx = track.left + (track.right - track.left) * ratio / 1000;
    FillCircle(hdc, knob_cx, (track.top + track.bottom) / 2, Scale(7),
               palette_.card);
    HBRUSH ring = CreateSolidBrush(palette_.primary);
    HGDIOBJ old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    HPEN pen =
        CreatePen(PS_SOLID, std::max<int>(1, Scale(2)), palette_.primary);
    HGDIOBJ old_pen = SelectObject(hdc, pen);
    Ellipse(hdc, knob_cx - Scale(7), (track.top + track.bottom) / 2 - Scale(7),
            knob_cx + Scale(7), (track.top + track.bottom) / 2 + Scale(7));
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old);
    DeleteObject(pen);
    DeleteObject(ring);
    RECT value = {track.right + Scale(10), rc.top, rc.right, rc.bottom};
    DrawTextWith(hdc, std::to_wstring(row.value), value, font_small_,
                 palette_.text, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
  } else if (row.kind == Row::Kind::kLink) {
    RECT rc = row.ctl;
    if (hot)
      FillRoundRect(hdc, rc, Scale(8), palette_.hover_fill, palette_.hover_fill,
                    0);
    DrawTextWith(hdc, row.value_text, rc, font_small_, palette_.primary,
                 DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
  } else {
    RECT rc = row.ctl;
    DrawTextWith(
        hdc, row.value_text, rc, font_small_,
        hot ? palette_.primary : palette_.text_muted,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
  }
}

void SettingsDialog::DrawButton(const DRAWITEMSTRUCT& dis) {
  HDC hdc = dis.hDC;
  const RECT rc = dis.rcItem;
  const bool pressed = (dis.itemState & ODS_SELECTED) != 0;
  const bool disabled = (dis.itemState & ODS_DISABLED) != 0;

  HBRUSH backdrop = CreateSolidBrush(palette_.page);
  FillRect(hdc, &rc, backdrop);
  DeleteObject(backdrop);

  // 与设计稿 .btn / .btn.primary 对齐：描边幽灵按钮 + 实心主色按钮，
  // 圆角 8，primary 不带边框（之前两者都套了 1px 框，保存按钮看着有
  // 一圈浅紫描边）。
  COLORREF fill = palette_.page;
  COLORREF text = palette_.text;
  COLORREF border = palette_.divider;
  int border_width = 1;
  if (dis.CtlID == IDOK) {
    fill =
        pressed ? Mix(palette_.primary, palette_.text, 12) : palette_.primary;
    text = palette_.on_primary;
    border = fill;
    border_width = 0;
  } else if (pressed) {
    fill = palette_.chip_bg;
  }
  if (disabled) {
    fill = palette_.field;
    text = palette_.text_muted;
    border = palette_.divider;
    border_width = 1;
  }

  RECT body = rc;
  InflateRect(&body, -1, -1);
  FillRoundRect(hdc, body, Scale(8), fill, border, border_width);

  wchar_t caption[64] = {0};
  ::GetWindowTextW(dis.hwndItem, caption, 64);
  DrawTextWith(hdc, caption, body, font_body_, text,
               DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}

LRESULT SettingsDialog::OnPaint(UINT, WPARAM, LPARAM, BOOL&) {
  PAINTSTRUCT ps = {0};
  HDC hdc = BeginPaint(&ps);

  RECT client = {0, 0, 0, 0};
  GetClientRect(&client);
  FillRect(hdc, &client, page_brush_);
  DrawChrome(hdc);
  DrawNav(hdc);
  DrawHeading(hdc);

  // 内容区裁剪：滚动时卡片不能画到导航和页脚上。
  preview_rect_ = {0, 0, 0, 0};
  auto paint_card = [&](const Card& card) {
    DrawCard(hdc, card);
    for (const auto& row : card.rows) {
      // 卡片本身在裁剪区内，但字体页有几十行、每行都要建一个字体，
      // 不可见的行没必要画。
      if (row.rc.bottom < content_rect_.top ||
          row.rc.top > content_rect_.bottom)
        continue;
      DrawRow(hdc, row);
    }
    if (card.has_host) {
      if (card.pinned)
        preview_rect_ = card.host;
      else
        FillRoundRect(hdc, card.host, Scale(8), palette_.field, palette_.border,
                      1);
    }
  };

  int saved = SaveDC(hdc);
  IntersectClipRect(hdc, content_rect_.left - Scale(8), content_rect_.top - 4,
                    content_rect_.right + Scale(8), scroll_view_bottom_ + 4);
  for (const auto& card : cards_) {
    if (!card.pinned)
      paint_card(card);
  }
  RestoreDC(hdc, saved);

  // 固定尾卡单独裁一次：它在滚动区下方，别被滚动区的裁剪带掉。
  saved = SaveDC(hdc);
  IntersectClipRect(hdc, content_rect_.left - Scale(8), scroll_view_bottom_,
                    content_rect_.right + Scale(8), content_rect_.bottom + 4);
  for (const auto& card : cards_) {
    if (card.pinned)
      paint_card(card);
  }
  RestoreDC(hdc, saved);

  DrawScrollbar(hdc);

  RECT line = {Scale(20), footer_line_y_, client.right - Scale(20),
               footer_line_y_ + 1};
  HBRUSH brush = CreateSolidBrush(palette_.divider);
  FillRect(hdc, &line, brush);
  DeleteObject(brush);

  if (!status_text_.empty()) {
    RECT status = {Scale(28), footer_line_y_ + Scale(10), Scale(560),
                   footer_line_y_ + Scale(42)};
    DrawTextWith(
        hdc, status_text_, status, font_small_,
        status_error_ ? RGB(0xE0, 0x5A, 0x6E) : palette_.text_muted,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
  }

  EndPaint(&ps);

  if (tab_ == kPageLook)
    UpdatePreviewAnchor();
  return 0;
}

LRESULT SettingsDialog::OnEraseBkgnd(UINT, WPARAM, LPARAM, BOOL&) {
  return 1;
}

LRESULT SettingsDialog::OnDrawItem(UINT, WPARAM wParam, LPARAM lParam, BOOL&) {
  const DRAWITEMSTRUCT* dis = reinterpret_cast<DRAWITEMSTRUCT*>(lParam);
  if (!dis)
    return 0;
  DrawButton(*dis);
  return 0;
}

// ---------------------------------------------------------------------------

int SettingsDialog::RowIndexOf(const Row* row) const {
  for (size_t i = 0; i < row_index_.size(); ++i) {
    if (row_index_[i] == row)
      return static_cast<int>(i);
  }
  return -1;
}

SettingsDialog::Row* SettingsDialog::RowAt(POINT pt) {
  if (pt.x < content_rect_.left || pt.x > content_rect_.right)
    return nullptr;
  if (pt.y < content_rect_.top || pt.y > content_rect_.bottom)
    return nullptr;
  for (auto& card : cards_) {
    for (auto& row : card.rows) {
      if (PtInRect(&row.rc, pt))
        return &row;
    }
  }
  return nullptr;
}

SettingsDialog::Row* SettingsDialog::FindSpecial(int special) {
  for (auto& card : cards_) {
    for (auto& row : card.rows) {
      if (row.special == special)
        return &row;
    }
  }
  return nullptr;
}

int SettingsDialog::HitTest(POINT pt) const {
  if (PtInRect(&close_rect_, pt))
    return -2;
  for (int i = 0; i < tab_count_; ++i) {
    if (PtInRect(&tab_rects_[i], pt))
      return -3 - i;  // 导航项
  }
  // 滚动条在内容区右侧的留白里，得在内容区范围判断之前命中。
  if (PtInRect(&scroll_thumb_, pt))
    return kHitScrollThumb;
  if (PtInRect(&scroll_track_, pt))
    return kHitScrollTrack;
  // 滚动之后行矩形可能跑到内容区外面（甚至压到导航上），点内容区之外
  // 一律不算命中。
  if (pt.y < content_rect_.top || pt.y > content_rect_.bottom ||
      pt.x < content_rect_.left || pt.x > content_rect_.right)
    return -1;
  for (size_t i = 0; i < row_index_.size(); ++i) {
    const Row* row = row_index_[i];
    if (PtInRect(&row->rc, pt))
      return static_cast<int>(i);
  }
  return -1;
}

void SettingsDialog::InvalidateRow(int index) {
  if (index < 0 || index >= static_cast<int>(row_index_.size()))
    return;
  RECT rc = row_index_[index]->rc;
  InflateRect(&rc, Scale(2), Scale(2));
  InvalidateRect(&rc, FALSE);
}

LRESULT SettingsDialog::OnNcHitTest(UINT,
                                    WPARAM,
                                    LPARAM lParam,
                                    BOOL& handled) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  POINT client = pt;
  ScreenToClient(&client);

  RECT rc = {0, 0, 0, 0};
  GetClientRect(&rc);
  const int grip = Scale(6);
  const bool left = client.x < grip;
  const bool right = client.x >= rc.right - grip;
  const bool top = client.y < grip;
  const bool bottom = client.y >= rc.bottom - grip;
  // 无边框窗口的拖拽/缩放全靠这里返回的命中码，系统才会接手边缘的尺寸调整。
  auto corner = [&](bool a, bool b, LRESULT diag, LRESULT horizontal,
                    LRESULT vertical) -> LRESULT {
    if (a && b)
      return diag;
    if (a)
      return horizontal;
    if (b)
      return vertical;
    return 0;
  };
  if (left || right || top || bottom) {
    handled = TRUE;
    if (const LRESULT hit = corner(left, top, HTTOPLEFT, HTLEFT, HTTOP))
      return hit;
    if (const LRESULT hit = corner(right, top, HTTOPRIGHT, HTRIGHT, HTTOP))
      return hit;
    if (const LRESULT hit =
            corner(left, bottom, HTBOTTOMLEFT, HTLEFT, HTBOTTOM))
      return hit;
    if (const LRESULT hit =
            corner(right, bottom, HTBOTTOMRIGHT, HTRIGHT, HTBOTTOM))
      return hit;
  }

  if (client.y >= 0 && client.y < divider_y_ &&
      !PtInRect(&close_rect_, client)) {
    handled = TRUE;
    return HTCAPTION;
  }
  handled = FALSE;
  return 0;
}

LRESULT SettingsDialog::OnSetCursor(UINT,
                                    WPARAM,
                                    LPARAM lParam,
                                    BOOL& handled) {
  if (LOWORD(lParam) == HTCLIENT) {
    POINT pt = {0, 0};
    GetCursorPos(&pt);
    ScreenToClient(&pt);
    if (HitTest(pt) != -1) {
      SetCursor(LoadCursorW(nullptr, IDC_HAND));
      handled = TRUE;
      return TRUE;
    }
  }
  handled = FALSE;
  return 0;
}

LRESULT SettingsDialog::OnMouseMove(UINT, WPARAM wParam, LPARAM lParam, BOOL&) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};

  if (scroll_drag_) {
    const LONG track = scroll_track_.bottom - scroll_track_.top;
    const LONG thumb = scroll_thumb_.bottom - scroll_thumb_.top;
    const LONG travel = track - thumb;
    if (travel > 0 && scroll_max_ > 0) {
      const LONG delta = pt.y - drag_origin_.y;
      ScrollTo(
          static_cast<int>(drag_scroll_origin_ + delta * scroll_max_ / travel));
    }
    return 0;
  }

  if (pressed_ >= 0 && pressed_ < static_cast<int>(row_index_.size())) {
    Row* row = row_index_[pressed_];
    if (row && row->kind == Row::Kind::kSlider) {
      const int span = row->max_value - row->min_value;
      const int width = Scale(140);
      int x = pt.x - row->ctl.left;
      if (x < 0)
        x = 0;
      if (x > width)
        x = width;
      const int value = row->min_value + span * x / width;
      if (value != row->value) {
        row->value = value;
        ApplyRow(row);
        InvalidateRow(pressed_);
      }
      return 0;
    }
  }

  const int hot = HitTest(pt);
  const bool scroll_hot = hot == kHitScrollThumb || hot == kHitScrollTrack;
  if (scroll_hot != scroll_hot_) {
    scroll_hot_ = scroll_hot;
    InvalidateRect(&scroll_track_, FALSE);
  }
  if (hot != hot_) {
    const int previous = hot_;
    hot_ = hot;
    InvalidateRow(previous);
    InvalidateRow(hot_);
    // 关闭按钮与导航不在 row_index_ 里，单独刷那两块。
    if (previous <= -2 || hot <= -2) {
      InvalidateRect(&close_rect_, FALSE);
      for (int i = 0; i < tab_count_; ++i)
        InvalidateRect(&tab_rects_[i], FALSE);
    }
  }
  if (!tracking_leave_) {
    TRACKMOUSEEVENT track = {sizeof(track), TME_LEAVE, m_hWnd, 0};
    TrackMouseEvent(&track);
    tracking_leave_ = true;
  }
  return 0;
}

LRESULT SettingsDialog::OnMouseLeave(UINT, WPARAM, LPARAM, BOOL&) {
  tracking_leave_ = false;
  if (scroll_hot_) {
    scroll_hot_ = false;
    InvalidateRect(&scroll_track_, FALSE);
  }
  if (hot_ != -1) {
    const int previous = hot_;
    hot_ = -1;
    InvalidateRow(previous);
    InvalidateRect(&close_rect_, FALSE);
  }
  return 0;
}

LRESULT SettingsDialog::OnMouseWheel(UINT, WPARAM wParam, LPARAM, BOOL&) {
  if (scroll_max_ <= 0)
    return 0;
  const int delta = GET_WHEEL_DELTA_WPARAM(wParam);
  ScrollTo(scroll_y_ - delta * Scale(60) / WHEEL_DELTA);
  return 0;
}

void SettingsDialog::ScrollTo(int offset) {
  if (offset < 0)
    offset = 0;
  if (offset > scroll_max_)
    offset = scroll_max_;
  if (offset == scroll_y_)
    return;
  scroll_y_ = offset;
  // 滚动只挪位置：页面内容没变，重建一遍等于把 rime 配置全读一次。
  Layout(false);
  InvalidateRect(nullptr, FALSE);
}

LRESULT SettingsDialog::OnLButtonDown(UINT,
                                      WPARAM,
                                      LPARAM lParam,
                                      BOOL& handled) {
  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  const int hot = HitTest(pt);
  if (hot == -1) {
    handled = FALSE;
    return 0;
  }
  pressed_ = hot;
  ::SetCapture(m_hWnd);
  handled = TRUE;
  if (hot == kHitScrollThumb) {
    scroll_drag_ = true;
    drag_origin_ = pt;
    drag_scroll_origin_ = scroll_y_;
  } else if (hot == kHitScrollTrack) {
    // 点轨道：把滑块中心拽到点击处，相当于跳转。
    const LONG track = scroll_track_.bottom - scroll_track_.top;
    const LONG thumb = scroll_thumb_.bottom - scroll_thumb_.top;
    const LONG travel = track - thumb;
    if (travel > 0 && scroll_max_ > 0) {
      LONG pos = pt.y - scroll_track_.top - thumb / 2;
      pos = (std::max)(0L, (std::min)(pos, travel));
      ScrollTo(static_cast<int>(pos * scroll_max_ / travel));
    }
  }
  return 0;
}

LRESULT SettingsDialog::OnLButtonUp(UINT,
                                    WPARAM,
                                    LPARAM lParam,
                                    BOOL& handled) {
  // 拖滑块：Layout 每次滚动都会把 pressed_ 清掉，所以松手得先认这个状态。
  if (scroll_drag_) {
    scroll_drag_ = false;
    pressed_ = -1;
    ::ReleaseCapture();
    InvalidateRect(&scroll_track_, FALSE);
    handled = TRUE;
    return 0;
  }
  if (pressed_ == -1) {
    handled = FALSE;
    return 0;
  }
  const int pressed = pressed_;
  pressed_ = -1;
  ReleaseCapture();

  POINT pt = {static_cast<short>(LOWORD(lParam)),
              static_cast<short>(HIWORD(lParam))};
  if (HitTest(pt) != pressed)
    return 0;

  if (pressed == kHitScrollTrack) {
    scroll_drag_ = false;
    return 0;
  }
  if (pressed == -2) {
    PostMessage(WM_CLOSE);
    return 0;
  }
  if (pressed <= -3) {
    SetTab(-3 - pressed);
    return 0;
  }

  Row* row = row_index_[pressed];
  if (!row)
    return 0;

  if (row->special >= kRowDictBase && row->special < kRowColorItem) {
    selected_dict_ = row->special - kRowDictBase;
    Layout();
    InvalidateRect(nullptr, FALSE);
    return 0;
  }

  if (row->special >= kRowColorItem) {
    selected_color_ = row->special - kRowColorItem;
    UpdateColorValue();
    InvalidateRect(nullptr, FALSE);
    return 0;
  }

  if (row->special >= kRowFontFamily) {
    const int family_index = row->special - kRowFontFamily;
    if (family_index >= 0 &&
        family_index < static_cast<int>(font_families_.size())) {
      SetCurrentFontFace(font_target_, font_families_[family_index]);
      Layout();
      InvalidateRect(nullptr, FALSE);
      UpdatePreview();
    }
    return 0;
  }

  if (row->kind == Row::Kind::kLink && row->special != kRowNone) {
    if (ApplyRow(row)) {
      Layout();
      InvalidateRect(nullptr, FALSE);
      UpdatePreview();
    }
    return 0;
  }
  if (row->kind == Row::Kind::kLink) {
    RunAction(row->action);
    return 0;
  }

  if (row->kind == Row::Kind::kSegment) {
    for (size_t i = 0; i < row->cells.size(); ++i) {
      if (PtInRect(&row->cells[i], pt)) {
        if (static_cast<int>(i) != row->value) {
          row->value = static_cast<int>(i);
          ApplyRow(row);
          Layout();
          InvalidateRect(nullptr, FALSE);
          UpdatePreview();
        }
        return 0;
      }
    }
    return 0;
  }
  if (row->kind == Row::Kind::kSwitch) {
    row->value = row->value ? 0 : 1;
    ApplyRow(row);
    InvalidateRow(pressed);
    UpdatePreview();
    return 0;
  }
  if (row->kind == Row::Kind::kSlider) {
    const int span = row->max_value - row->min_value;
    const int width = Scale(140);
    int x = pt.x - row->ctl.left;
    if (x < 0)
      x = 0;
    if (x > width)
      x = width;
    row->value = row->min_value + span * x / width;
    ApplyRow(row);
    InvalidateRow(pressed);
    UpdatePreview();
    return 0;
  }
  return 0;
}

LRESULT SettingsDialog::OnCtlColorEdit(UINT,
                                       WPARAM wParam,
                                       LPARAM lParam,
                                       BOOL& handled) {
  HDC hdc = reinterpret_cast<HDC>(wParam);
  const HWND hwnd = reinterpret_cast<HWND>(lParam);
  handled = TRUE;
  // 搜索框嵌在圆角底板里，背景要跟底板同色（卡片白），否则会露出一个
  // 方块灰底，把圆角描边啃掉。
  if (hwnd == search_.m_hWnd) {
    SetTextColor(hdc, palette_.text);
    SetBkColor(hdc, palette_.card);
    return reinterpret_cast<LRESULT>(card_brush_);
  }
  SetTextColor(hdc, palette_.text);
  SetBkColor(hdc, palette_.field);
  return reinterpret_cast<LRESULT>(field_brush_);
}

LRESULT SettingsDialog::OnCtlColorListBox(UINT,
                                          WPARAM wParam,
                                          LPARAM,
                                          BOOL& handled) {
  HDC hdc = reinterpret_cast<HDC>(wParam);
  SetTextColor(hdc, palette_.text);
  SetBkColor(hdc, palette_.card);
  handled = TRUE;
  return reinterpret_cast<LRESULT>(card_brush_);
}

// ---------------------------------------------------------------------------

LRESULT SettingsDialog::OnInitDialog(UINT, WPARAM, LPARAM, BOOL&) {
  color_list_.Attach(GetDlgItem(IDC_COLOR_LIST));
  color_value_.Attach(GetDlgItem(IDC_COLOR_VALUE));
  set_color_.Attach(GetDlgItem(IDC_SET_COLOR));

  HDC screen = GetDC();
  dpi_ = static_cast<UINT>(GetDeviceCaps(screen, LOGPIXELSY));
  ReleaseDC(screen);
  // GetDeviceCaps 给的是「系统 DPI」，多屏不同缩放时会算错（窗口按 96 排版，
  // 系统再整体拉伸 = 字全糊）。优先取这个窗口自己的 DPI。
  if (HMODULE user32 = GetModuleHandleW(L"user32.dll")) {
    using GetDpiForWindowFn = UINT(WINAPI*)(HWND);
    auto get_dpi = reinterpret_cast<GetDpiForWindowFn>(
        GetProcAddress(user32, "GetDpiForWindow"));
    if (get_dpi) {
      const UINT window_dpi = get_dpi(m_hWnd);
      if (window_dpi)
        dpi_ = window_dpi;
    }
  }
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

  color_mode_ = settings_->GetColorMode();
  schema_mode_ = settings_->GetSchemaMode();
  schema_mode_initial_ = schema_mode_;
  word_assoc_ = settings_->GetWordAssoc();
  word_assoc_initial_ = word_assoc_;
  user_dict_ = settings_->GetUserDict();
  user_dict_initial_ = user_dict_;
  spelling_hints_ = settings_->GetSpellingHints();
  spelling_hints_initial_ = spelling_hints_;
  cmd_ascii_ = settings_->GetCmdAscii();
  cmd_ascii_initial_ = cmd_ascii_;
  font_point_ = settings_->font_point;
  font_points_[0] = settings_->font_point;
  font_points_[1] = settings_->label_font_point;
  font_points_[2] = settings_->comment_font_point;
  // 先记下打开时的配色，之后三态切换与颜色编辑都拿它做对比。
  original_color_scheme_ = settings_->GetActiveColorScheme();
  settings_->SelectColorScheme(color_mode_ == UIStyleSettings::ColorMode::kDark
                                   ? "win11dark"
                                   : "win11light");
  original_colors_.clear();
  ReloadDicts();
  PopulateColorSettings();

  Layout();
  UpdatePreview();
  BringWindowToTop();
  loaded_ = true;
  return TRUE;
}

LRESULT SettingsDialog::OnWindowPosChanged(UINT,
                                           WPARAM wParam,
                                           LPARAM lParam,
                                           BOOL&) {
  LRESULT result =
      ::DefWindowProcW(m_hWnd, WM_WINDOWPOSCHANGED, wParam, lParam);
  UpdatePreviewAnchor();
  return result;
}

// WS_THICKFRAME 给窗口留了一圈非客户区：顶上那条 11px 白边就是它（被对话框
// 类的背景刷成白色），而 SetWindowRgn 是拿客户区尺寸按窗口坐标贴的，于是右边
// 和下边又各少画一圈，露出桌面。这里把客户区强行撑满整个窗口，圆角仍由
// SetWindowRgn 负责，缩放仍走 WM_NCHITTEST 的 HTLEFT / HTBOTTOM 命中码。
LRESULT SettingsDialog::OnNcCalcSize(UINT,
                                     WPARAM wParam,
                                     LPARAM,
                                     BOOL& handled) {
  if (wParam != TRUE) {
    handled = FALSE;
    return 0;
  }
  handled = TRUE;
  return 0;
}

LRESULT SettingsDialog::OnSize(UINT, WPARAM wParam, LPARAM, BOOL&) {
  if (wParam == SIZE_MINIMIZED)
    return 0;
  ClipWindowRegion();
  // 拖动窗口时 WM_SIZE 是连续来的，每次重建页面就等于连续把 rime 配置
  // 全读一遍，引擎正在部署时会直接卡住。尺寸变了只需要重算几何。
  if (font_body_)
    Layout(false);
  InvalidateRect(nullptr, FALSE);
  return 0;
}

LRESULT SettingsDialog::OnGetMinMaxInfo(UINT, WPARAM, LPARAM lParam, BOOL&) {
  auto* info = reinterpret_cast<MINMAXINFO*>(lParam);
  if (info) {
    info->ptMinTrackSize.x = Scale(780);
    info->ptMinTrackSize.y = Scale(520);
  }
  return 0;
}

LRESULT SettingsDialog::OnSettingChange(UINT, WPARAM, LPARAM lParam, BOOL&) {
  // 只有「跟随系统」才需要响应 Windows 的深浅切换；用户显式选了浅/深就
  // 不要被系统主题拽走。ImmersiveColorSet 是 Win10 之后的应用主题消息。
  if (lParam &&
      lstrcmpiW(reinterpret_cast<LPCWSTR>(lParam), L"ImmersiveColorSet") != 0)
    return 0;
  if (color_mode_ == UIStyleSettings::ColorMode::kFollowSystem) {
    BuildPalette();
    BuildFonts();
    Layout();
    InvalidateRect(nullptr, FALSE);
  }
  return 0;
}

LRESULT SettingsDialog::OnSearchChange(WORD, WORD, HWND, BOOL&) {
  if (!search_.IsWindow())
    return 0;
  const int length = search_.GetWindowTextLength();
  std::wstring text(static_cast<size_t>(length) + 1, L'\0');
  if (length > 0)
    search_.GetWindowText(text.data(), length + 1);
  text.resize(static_cast<size_t>(length));
  ApplySearch(text);
  return 0;
}

void SettingsDialog::ApplySearch(const std::wstring& text) {
  query_ = text;
  // 全角空格也算空：中文输入法很容易打出全角。
  bool blank = true;
  for (wchar_t ch : query_) {
    if (ch != L' ' && ch != L'\u3000' && ch != L'\t') {
      blank = false;
      break;
    }
  }
  search_mode_ = !blank;
  // 结果集每次输入都在变，滚动位置跟着回到顶部，否则会停在半截。
  scroll_y_ = 0;
  Layout();
  InvalidateRect(nullptr, FALSE);
  UpdatePreviewAnchor();
}

LRESULT SettingsDialog::OnDpiChanged(UINT,
                                     WPARAM wParam,
                                     LPARAM,
                                     BOOL& handled) {
  const UINT new_dpi = HIWORD(wParam);
  handled = TRUE;
  if (new_dpi == 0 || new_dpi == dpi_)
    return 0;
  dpi_ = new_dpi;
  BuildPalette();
  BuildFonts();
  ApplyWindowChrome();
  LoadLogo();
  Layout();
  InvalidateRect(nullptr, FALSE);
  return 0;
}

LRESULT SettingsDialog::OnTimer(UINT, WPARAM wParam, LPARAM, BOOL&) {
  if (wParam == kStatusTimer) {
    KillTimer(kStatusTimer);
    status_timer_ = 0;
    status_text_.clear();
    RECT status = {0, footer_line_y_, Scale(600), Scale(740)};
    InvalidateRect(&status, FALSE);
  } else if (wParam == kSavedTimer) {
    KillTimer(kSavedTimer);
    saved_timer_ = 0;
    if (saved_) {
      if (HWND ok = GetDlgItem(IDOK))
        ::SetWindowTextW(ok, L"保存");
    }
  }
  return 0;
}

LRESULT SettingsDialog::OnClose(UINT, WPARAM, LPARAM, BOOL&) {
  EndDialog(saved_ ? IDOK : IDCANCEL);
  return 0;
}

LRESULT SettingsDialog::OnCancel(WORD, WORD, HWND, BOOL&) {
  EndDialog(saved_ ? IDOK : IDCANCEL);
  return 0;
}

void SettingsDialog::SetSavedFeedback() {
  saved_ = true;
  if (HWND ok = GetDlgItem(IDOK)) {
    ::SetWindowTextW(ok, L"已保存");
    InvalidateRect(nullptr, FALSE);
  }
  if (saved_timer_)
    KillTimer(saved_timer_);
  saved_timer_ = SetTimer(kSavedTimer, 1600);
}

LRESULT SettingsDialog::OnOK(WORD, WORD, HWND, BOOL&) {
  if (!settings_)
    return 0;
  // 先把磁盘上的 hrime.custom.yaml 重新读进来：用户可能在本窗口开着的时候
  // 用记事本改了 app_schemas，不重读的话 save_settings 会用内存里那份旧树
  // 把改动整份覆盖掉。
  settings_->ReloadFromDisk();
  bool ok = settings_->ApplyStylePatches();
  ok = settings_->ApplyColorPatches(original_colors_, original_color_scheme_) &&
       ok;
  // 输入方案与词语联想写的是 rime 自己的文件，不走样式补丁，单独落盘。
  // 只有真改过（或者混输的列表顺序还是旧的「拼音在前」）才写：每保存一次都
  // 重写 schema_list，mtime 一变就要重编一次 prism，纯属白等。
  bool redeploy = false;
  if (schema_mode_ != schema_mode_initial_ || settings_->SchemaOrderStale()) {
    ok = settings_->SetSchemaMode(schema_mode_) && ok;
    redeploy = true;
  }
  if (word_assoc_ != word_assoc_initial_) {
    ok = settings_->SetWordAssoc(word_assoc_) && ok;
    redeploy = true;
  }
  if (user_dict_ != user_dict_initial_) {
    ok = settings_->SetUserDict(user_dict_) && ok;
    redeploy = true;
  }
  if (spelling_hints_ != spelling_hints_initial_) {
    ok = settings_->SetSpellingHints(spelling_hints_) && ok;
    redeploy = true;
  }
  if (cmd_ascii_ != cmd_ascii_initial_) {
    ok = settings_->SetCmdAscii(cmd_ascii_) && ok;
    redeploy = true;
  }

  if (!ok) {
    FlashStatus(L"保存失败，请查看日志", true);
    return 0;
  }
  SetSavedFeedback();
  FlashStatus(redeploy ? L"已保存。关闭本窗口后会自动重新部署" : L"已保存",
              false);
  return 0;
}

void SettingsDialog::FlashStatus(const std::wstring& text, bool error) {
  status_text_ = text;
  status_error_ = error;
  if (status_timer_)
    KillTimer(status_timer_);
  status_timer_ = SetTimer(kStatusTimer, error ? 6000 : 4000);
  RECT status = {0, footer_line_y_ + 1, Scale(620), Scale(740)};
  InvalidateRect(&status, FALSE);
}

// ---------------------------------------------------------------------------

std::string SettingsDialog::ActiveSchemeId() const {
  return color_mode_ == UIStyleSettings::ColorMode::kDark ? "win11dark"
                                                          : "win11light";
}

void SettingsDialog::PopulateColorSettings() {
  const std::string scheme_id = ActiveSchemeId();
  settings_->GetColorSettings(scheme_id, &color_settings_);
  if (original_colors_.find(scheme_id) == original_colors_.end())
    original_colors_[scheme_id] = color_settings_;
  UpdateColorValue();
}

void SettingsDialog::UpdateColorValue() {
  if (selected_color_ < 0 ||
      selected_color_ >= static_cast<int>(color_settings_.size())) {
    color_value_.SetWindowText(L"");
    ::EnableWindow(set_color_.m_hWnd, FALSE);
    return;
  }
  color_value_.SetWindowText(
      u8tow(color_settings_[selected_color_].value).c_str());
  ::EnableWindow(set_color_.m_hWnd, TRUE);
}

LRESULT SettingsDialog::OnColorSettingSelChange(WORD, WORD, HWND, BOOL&) {
  UpdateColorValue();
  return 0;
}

LRESULT SettingsDialog::OnSetColor(WORD, WORD, HWND, BOOL&) {
  if (selected_color_ < 0 ||
      selected_color_ >= static_cast<int>(color_settings_.size()))
    return 0;
  CString value;
  color_value_.GetWindowText(value);
  const std::string text = wtou8(std::wstring(value.GetString()));
  if (!text.empty()) {
    unsigned int parsed = 0;
    if (!hrime::ParseColorValue(text, hrime::COLOR_ABGR, &parsed)) {
      FlashStatus(L"颜色值格式无效，请输入 3/4/6/8 位十六进制或整数", true);
      return 0;
    }
  }
  if (!settings_->SetColorSetting(ActiveSchemeId(),
                                  color_settings_[selected_color_].key, text)) {
    FlashStatus(L"写入颜色失败", true);
    return 0;
  }
  PopulateColorSettings();
  UpdatePreview();
  Layout();
  InvalidateRect(nullptr, FALSE);
  return 0;
}

void SettingsDialog::UpdatePreview() {
  if (!preview_ui_)
    return;
  hrime::UIStyle style;
  if (!settings_->LoadPreviewStyle(&style))
    return;
  // 真实前端在会话里声明支持内联编码，预览也照做，否则布局会差一截。
  style.client_caps |= hrime::INLINE_PREEDIT_CAPABLE;
  preview_ui_->style() = style;
  preview_ui_->Update(preview_context_, preview_status_);
  preview_ui_->Refresh();
  // 改布局键会改变候选窗自身尺寸，重新贴回预览框里。
  UpdatePreviewAnchor();
}

// ---------------------------------------------------------------------------

bool SettingsDialog::PickOpenFile(std::wstring* path,
                                  const wchar_t* title) const {
  wchar_t buffer[MAX_PATH] = {0};
  OPENFILENAMEW ofn = {0};
  ofn.lStructSize = sizeof(ofn);
  ofn.hwndOwner = m_hWnd;
  ofn.lpstrFilter = L"文本文件 (*.txt)\0*.txt\0所有文件 (*.*)\0*.*\0\0";
  ofn.lpstrFile = buffer;
  ofn.nMaxFile = _countof(buffer);
  ofn.lpstrTitle = title;
  ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
  if (!GetOpenFileNameW(&ofn))
    return false;
  *path = buffer;
  return true;
}

bool SettingsDialog::PickFolder(std::wstring* path,
                                const wchar_t* title) const {
  BROWSEINFOW info = {0};
  info.hwndOwner = m_hWnd;
  info.lpszTitle = title;
  info.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
  LPITEMIDLIST item = SHBrowseForFolderW(&info);
  if (!item)
    return false;
  wchar_t buffer[MAX_PATH] = {0};
  const bool ok = SHGetPathFromIDListW(item, buffer) != FALSE;
  CoTaskMemFree(item);
  if (ok)
    *path = buffer;
  return ok;
}

bool SettingsDialog::PickSaveFile(std::wstring* path,
                                  const wchar_t* title,
                                  const wchar_t* default_name) const {
  wchar_t buffer[MAX_PATH] = {0};
  if (default_name)
    wcsncpy_s(buffer, _countof(buffer), default_name, _TRUNCATE);
  OPENFILENAMEW ofn = {0};
  ofn.lStructSize = sizeof(ofn);
  ofn.hwndOwner = m_hWnd;
  ofn.lpstrFilter = L"文本文件 (*.txt)\0*.txt\0所有文件 (*.*)\0*.*\0\0";
  ofn.lpstrFile = buffer;
  ofn.nMaxFile = _countof(buffer);
  ofn.lpstrTitle = title;
  ofn.lpstrDefExt = L"txt";
  ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
  if (!GetSaveFileNameW(&ofn))
    return false;
  *path = buffer;
  return true;
}

void SettingsDialog::ReloadDicts() {
  dicts_ = settings_actions::ListUserDicts();
  if (selected_dict_ >= static_cast<int>(dicts_.size()))
    selected_dict_ = dicts_.empty() ? -1 : 0;
}

void SettingsDialog::RunAction(int action) {
  switch (action) {
    case kActChangeFont:
      // 「字体」页就在导航里，直接跳过去，不再弹那个 MFC 对话框。
      SetTab(kPageFont);
      break;
    case kActDictBackup: {
      if (selected_dict_ < 0 ||
          selected_dict_ >= static_cast<int>(dicts_.size())) {
        FlashStatus(L"先在上面选一部用户词典", true);
        break;
      }
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      std::wstring snapshot;
      const bool ok =
          settings_actions::BackupUserDict(dicts_[selected_dict_], &snapshot);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(ok ? L"已备份到 " + snapshot : L"备份失败", !ok);
      break;
    }
    case kActDictRestore: {
      std::wstring path;
      if (!PickOpenFile(&path, L"选择要恢复的用户词典快照"))
        break;
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const bool ok = settings_actions::RestoreUserDict(path);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(ok ? L"已恢复：" + path : L"恢复失败", !ok);
      break;
    }
    case kActDictExport: {
      if (selected_dict_ < 0 ||
          selected_dict_ >= static_cast<int>(dicts_.size())) {
        FlashStatus(L"先在上面选一部用户词典", true);
        break;
      }
      std::wstring path;
      if (!PickSaveFile(&path, L"导出用户词典",
                        (dicts_[selected_dict_] + L".txt").c_str()))
        break;
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const int count =
          settings_actions::ExportUserDict(dicts_[selected_dict_], path);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(count >= 0 ? L"已导出 " + std::to_wstring(count) + L" 条"
                             : L"导出失败",
                  count < 0);
      break;
    }
    case kActDictImport: {
      if (selected_dict_ < 0 ||
          selected_dict_ >= static_cast<int>(dicts_.size())) {
        FlashStatus(L"先在上面选一部用户词典", true);
        break;
      }
      std::wstring path;
      if (!PickOpenFile(&path, L"选择要导入的词典文本"))
        break;
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const int count =
          settings_actions::ImportUserDict(dicts_[selected_dict_], path);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(count >= 0 ? L"已导入 " + std::to_wstring(count) + L" 条"
                             : L"导入失败",
                  count < 0);
      break;
    }
    case kActSyncNow: {
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const bool ok = settings_actions::SyncUserData();
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(ok ? L"同步完成" : L"同步失败", !ok);
      break;
    }
    case kActRedeploy: {
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const bool ok = settings_actions::Redeploy();
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      deployed_externally_ = ok;
      FlashStatus(
          ok ? L"部署完成，输入法已按新配置工作" : L"部署失败，详见日志", !ok);
      break;
    }
    case kActRestartService: {
      // 重启要等服务真接手（IPC 连得上）才算成功，最长几秒，先转个圈。
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const bool ok = settings_actions::RestartService();
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(ok ? L"算法服务已重启" : L"无法启动算法服务", !ok);
      break;
    }
    case kActQuitService: {
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      const bool ok = settings_actions::QuitService();
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      FlashStatus(
          ok ? L"算法服务已退出，重启后在输入时自动拉起" : L"无法退出算法服务",
          !ok);
      break;
    }
    case kActOpenUser:
      ShellExecuteW(nullptr, L"explore",
                    settings_actions::UserDataDir().c_str(), nullptr, nullptr,
                    SW_SHOWNORMAL);
      break;
    case kActOpenProgram:
      ShellExecuteW(nullptr, L"explore", settings_actions::InstallDir().c_str(),
                    nullptr, nullptr, SW_SHOWNORMAL);
      break;
    case kActEditAppSchemas: {
      const bool ok = settings_actions::OpenAppSchemaConfig();
      FlashStatus(
          ok ? L"改完保存，重新部署后生效" : L"打不开 hrime.custom.yaml", !ok);
      break;
    }
    case kActBackupExport: {
      std::wstring parent;
      if (!PickFolder(&parent, L"选择备份放在哪个文件夹"))
        break;
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      std::wstring target;
      const bool ok = settings_actions::ExportBackup(parent, &target);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      if (ok) {
        FlashStatus(L"已备份到 " + target, false);
        ShellExecuteW(nullptr, L"explore", target.c_str(), nullptr, nullptr,
                      SW_SHOWNORMAL);
      } else {
        FlashStatus(L"备份失败，目标文件夹可能没有写权限", true);
      }
      break;
    }
    case kActBackupRestore: {
      std::wstring dir;
      if (!PickFolder(&dir, L"选择要还原的备份文件夹"))
        break;
      const int answer = MessageBoxW(
          L"还原会用备份里的内容覆盖当前的用户词典、词频和各方案设置。\n"
          L"覆盖之前会自动在当前用户目录留一份 _before_restore_ 备份。\n\n"
          L"继续吗？",
          L"还原备份", MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2);
      if (answer != IDYES)
        break;
      SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      std::wstring safety;
      const bool ok = settings_actions::RestoreBackup(dir, &safety);
      SetCursor(LoadCursorW(nullptr, IDC_ARROW));
      if (!ok) {
        FlashStatus(L"还原失败，详见日志", true);
        break;
      }
      // 用户词典和词频都换了，必须重新部署才会被引擎读进去。
      settings_actions::Redeploy();
      deployed_externally_ = true;
      FlashStatus(L"已还原并重新部署", false);
      break;
    }
    case kActOpenLog:
      ShellExecuteW(nullptr, L"explore", settings_actions::LogDir().c_str(),
                    nullptr, nullptr, SW_SHOWNORMAL);
      break;
    case kActOpenProject:
      ShellExecuteW(nullptr, L"open",
                    L"https://github.com/PanDaDaTech/Hydrogen-Rime", nullptr,
                    nullptr, SW_SHOWNORMAL);
      break;
    case kActOpenReleases:
      ShellExecuteW(nullptr, L"open",
                    L"https://github.com/PanDaDaTech/Hydrogen-Rime/releases",
                    nullptr, nullptr, SW_SHOWNORMAL);
      break;
    default:
      break;
  }
  InvalidateRect(nullptr, FALSE);
}

void SettingsDialog::SetTab(int tab) {
  // 从搜索结果里点某个导航项，先退出搜索态，否则画面还停在结果页。
  if (search_mode_ || !query_.empty()) {
    search_mode_ = false;
    query_.clear();
    if (search_.IsWindow())
      ::SetWindowTextW(search_.m_hWnd, L"");
  }
  if (tab < 0 || tab >= tab_count_ || tab == tab_)
    return;
  tab_ = tab;
  scroll_y_ = 0;
  if (tab_ == kPageColor)
    PopulateColorSettings();
  if (tab_ == kPageDict)
    ReloadDicts();
  if (tab_ == kPageFont && !font_families_loaded_)
    ReloadFontFamilies();
  Layout();
  InvalidateRect(nullptr, FALSE);
  UpdatePreviewAnchor();
}
