//! 轻韵 HRime 设置窗口（Rust + CPUI 迁移版）。
//!
//! 这是从 WTL 自绘的 HRimeDeployer 迁过来的第一步：先把窗口骨架和左侧导航
//! 立起来，页面内容在后面的提交里逐页接上（先做「外观」，它的逻辑最独立）。

use cpui::{App, Options, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Font,
    Input,
    Candidate,
    Advanced,
    UserDict,
    Service,
    About,
}

const PAGES: [(Page, &str, &str); 8] = [
    (Page::Appearance, "外观", "配色、候选窗与预览"),
    (Page::Font, "字体", "字体与字号，一套管全部"),
    (Page::Input, "输入", "方案与输入行为，设好一次就不用管"),
    (Page::Candidate, "候选窗", "排列方向与候选注释"),
    (Page::Advanced, "更多选项", "宽高上限、序号格式等冷门项"),
    (Page::UserDict, "用户词典", "备份、恢复、导入导出与同步"),
    (Page::Service, "算法服务", "部署、重启、退出与文件夹"),
    (Page::About, "关于", "版本、主页与组件许可"),
];

struct Deployer {
    page: Page,
}

impl Default for Deployer {
    fn default() -> Self {
        Self {
            page: Page::Appearance,
        }
    }
}

impl App for Deployer {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut page = self.page;
        let (title, subtitle) = PAGES
            .iter()
            .find(|(p, _, _)| *p == page)
            .map(|(_, title, subtitle)| (*title, *subtitle))
            .unwrap_or(("外观", ""));

        ui.row().h_fill().children(|ui| {
            ui.column()
                .w(208)
                .h_fill()
                .p(12)
                .gap(4)
                .bg_muted()
                .children(|ui| {
                    ui.heading("轻韵 HRime");
                    ui.spacer();
                    for (value, label, _) in PAGES {
                        ui.sidebar_item(&mut page, value, label);
                    }
                });

            ui.column()
                .w_fill()
                .h_fill()
                .p(24)
                .gap(10)
                .children(|ui| {
                    ui.heading(title);
                    ui.text(subtitle).muted();
                    ui.separator();
                    ui.text("迁移到 Rust + CPUI 的进行中版本：这一页的内容尚未接上。").muted();
                });
        });
        self.page = page;
    }
}

fn main() -> Result<(), cpui::Error> {
    cpui::run(
        Options::new("轻韵 HRime 设置")
            .size(960, 640)
            .min_size(780, 520),
        Deployer::default(),
    )
}
