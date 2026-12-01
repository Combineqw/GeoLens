//! 通用占位引擎：函数 / 物理 / 化学接入前共用同一块干净网格。
//!
//! 它同时是 `LabEngine` 的最小示例：没有几何依赖，只实现画板、读数、
//! 不变量、动作与分发，后续真实引擎可以照这个骨架替换。

use egui::{
    Align2, CornerRadius, FontId, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use super::{
    ActionSpec, EngineCtx, EngineOutcome, EngineSnapshot, InvariantBanner, LabEngine, Readout, Subject,
};
use crate::layout::Breakpoint;

pub struct PlaceholderEngine {
    subject: Subject,
    resets: u32,
}

impl PlaceholderEngine {
    pub fn new(subject: Subject) -> Self {
        Self { subject, resets: 0 }
    }
}

impl LabEngine for PlaceholderEngine {
    fn subject(&self) -> Subject {
        self.subject
    }

    fn header_caption(&self) -> String {
        format!("{} · 引擎待接入", self.subject.label())
    }

    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let size = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }

        let pal = cx.pal;
        let painter = ui.painter_at(rect);
        let step = 30.0;
        let minor = pal.grid_dot.gamma_multiply(0.62);
        let major = pal.grid_dot.gamma_multiply(0.92);

        let mut i = 0;
        let mut x = rect.left() + step;
        while x < rect.right() {
            let color = if i % 5 == 0 { major } else { minor };
            painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
            x += step;
            i += 1;
        }
        let mut i = 0;
        let mut y = rect.top() + step;
        while y < rect.bottom() {
            let color = if i % 5 == 0 { major } else { minor };
            painter.hline(rect.x_range(), y, Stroke::new(1.0, color));
            y += step;
            i += 1;
        }

        let card_w = (rect.width() - 52.0).clamp(210.0, 300.0);
        let card = Rect::from_center_size(rect.center(), Vec2::new(card_w, 108.0));
        painter.rect_filled(card, CornerRadius::same(16), pal.card.gamma_multiply(0.90));
        painter.rect_stroke(
            card,
            CornerRadius::same(16),
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );

        painter.circle_filled(
            card.center_top() + Vec2::new(0.0, 25.0),
            3.0,
            pal.given.gamma_multiply(0.70),
        );
        painter.text(
            card.center() + Vec2::new(0.0, -9.0),
            Align2::CENTER_CENTER,
            format!("{}引擎待接入", self.subject.name()),
            FontId::new(18.0, crate::fonts::strong_family()),
            pal.text,
        );
        painter.text(
            card.center() + Vec2::new(0.0, 21.0),
            Align2::CENTER_CENTER,
            "网格画布已就位",
            FontId::proportional(12.5),
            pal.text_dim,
        );

        if !cx.quiet && cx.bp == Breakpoint::Wide {
            painter.text(
                rect.left_bottom() + Vec2::new(18.0, -16.0),
                Align2::LEFT_BOTTOM,
                "LAB · EMPTY",
                FontId::proportional(10.5),
                pal.text_dim.gamma_multiply(0.55),
            );
        }
    }

    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(cx.bp.text_width(ui.available_width()));
                ui.label(
                    RichText::new(format!("{}引擎待接入", self.subject.name()))
                        .size(20.0)
                        .color(pal.text)
                        .family(crate::fonts::strong_family()),
                );
                ui.add_space(9.0);
                ui.label(
                    RichText::new("画布与统一底座已经挂好，实验装置和关卡会在下一步接入。")
                        .size(13.5)
                        .color(pal.text_dim),
                );
                ui.add_space(16.0);

                let readings = self.live_readouts();
                let banner = self.invariant_banner();
                crate::widgets::readout_card(
                    ui,
                    "引擎状态",
                    "占位模式",
                    &readings,
                    banner.as_ref(),
                    &pal,
                );
                ui.add_space(14.0);

                for action in self.actions() {
                    if crate::widgets::soft_button(ui, &action.label, &pal).clicked() {
                        self.dispatch(action.id);
                    }
                    ui.add_space(8.0);
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new("后续接入：一个独立引擎文件 + 注册表一行")
                        .size(11.5)
                        .color(pal.text_dim),
                );
            });
    }

    fn live_readouts(&self) -> Vec<Readout> {
        vec![
            Readout::new("学科", self.subject.label()),
            Readout::new("状态", "待接入"),
            Readout::new("重置", format!("{} 次", self.resets)),
        ]
    }

    fn invariant_banner(&self) -> Option<InvariantBanner> {
        Some(InvariantBanner::new(
            "不变量横幅 · 待接入",
            "接入后会在这里显示守恒量或恒等关系",
        ))
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![ActionSpec::soft("reset", "重置占位画布", true)]
    }

    fn dispatch(&mut self, action: &str) -> EngineOutcome {
        if action == "reset" {
            self.resets = self.resets.saturating_add(1);
            EngineOutcome::CHANGED
        } else {
            EngineOutcome::IGNORED
        }
    }

    fn reset(&mut self) {
        self.resets = 0;
    }

    fn snapshot(&self) -> EngineSnapshot {
        EngineSnapshot::other(
            self.subject,
            serde_json::json!({
                "status": "placeholder",
                "resets": self.resets,
                "readouts": self.live_readouts(),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 占位引擎暴露统一读数和动作() {
        let mut engine = PlaceholderEngine::new(Subject::Chemistry);
        assert_eq!(engine.subject(), Subject::Chemistry);
        assert_eq!(engine.live_readouts().len(), 3);
        assert!(engine.invariant_banner().is_some());
        assert_eq!(engine.actions()[0].id, "reset");
        assert!(engine.dispatch("reset").changed);
        assert_eq!(engine.live_readouts()[2].value, "1 次");
        assert!(!engine.dispatch("unknown").changed);
    }
}
