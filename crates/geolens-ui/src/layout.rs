//! 双端响应式布局：按逻辑宽度 720dp 断点切换。
//!
//! | 断点      | 布局                                   |
//! |-----------|----------------------------------------|
//! | `Wide`    | 左大画板 65% + 右单步精简卡片 35%      |
//! | `Compact` | 上半屏固定画板 55% + 下半屏卡片 45%    |
//!
//! egui 的 `f32` 逻辑坐标本身就是 dp，所以这里直接以“逻辑宽度”判断，
//! 不需要再乘 `pixels_per_point`（那会让 4K 屏上的比值失真）。
//!
//! 外边距优先给足：留白是最便宜的“降噪”，比任何动效都管用。

use egui::Vec2;

/// 宽屏断点：≥ 720dp 走左右分栏。
pub const WIDE_MIN_WIDTH: f32 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Wide,
    Compact,
}

impl Breakpoint {
    pub fn of(logical_width: f32) -> Self {
        if logical_width >= WIDE_MIN_WIDTH {
            Self::Wide
        } else {
            Self::Compact
        }
    }

    pub fn is_wide(self) -> bool {
        matches!(self, Self::Wide)
    }

    /// 页面外边距。
    pub fn margin(self) -> f32 {
        match self {
            Self::Wide => 20.0,
            Self::Compact => 12.0,
        }
    }

    /// 画板与卡片之间的缝隙。
    pub fn gap(self) -> f32 {
        match self {
            Self::Wide => 18.0,
            Self::Compact => 12.0,
        }
    }

    /// 顶点拖拽吸附半径（dp）。移动端放大到 28dp，防止“拖不准”引发烦躁。
    pub fn snap_radius(self) -> f32 {
        match self {
            Self::Wide => 18.0,
            Self::Compact => 28.0,
        }
    }

    /// 卡片正文的最大宽度（避免宽屏上一行字拉到 100 多字）。
    pub fn text_width(self, avail: f32) -> f32 {
        match self {
            Self::Wide => avail.min(380.0),
            Self::Compact => avail,
        }
    }

    /// 顶栏高度：宽屏单行保持原来的 46dp；窄屏两行（品牌 / 工具、学科切换）。
    pub fn header_height(self) -> f32 {
        match self {
            Self::Wide => 46.0,
            Self::Compact => 72.0,
        }
    }

    /// 卡片底部固定操作区的高度（求助 + 下一步，永远可见，不随内容滚走）。
    pub fn footer_height(self) -> f32 {
        match self {
            // 悬浮工具条多了内边距与柔和外阴影，预留高度避免内容区被挤压。
            Self::Wide => 124.0,
            Self::Compact => 124.0,
        }
    }
}

/// 分栏尺寸（**只算尺寸、不摆位置**：位置交给 egui 的流式布局决定）。
#[derive(Clone, Copy, Debug)]
pub struct Split {
    pub bp: Breakpoint,
    pub board: Vec2,
    pub panel: Vec2,
}

impl Split {
    /// `inner_width` 是去掉外边距后的可用宽度，`body_height` 是去掉顶栏后的高度。
    pub fn compute(inner_width: f32, body_height: f32, bp: Breakpoint) -> Self {
        let gap = bp.gap();
        if bp.is_wide() {
            let board_w = (inner_width - gap) * 0.65;
            Self {
                bp,
                board: Vec2::new(board_w, body_height),
                panel: Vec2::new(inner_width - board_w - gap, body_height),
            }
        } else {
            let board_h = (body_height - gap) * 0.55;
            Self {
                bp,
                board: Vec2::new(inner_width, board_h),
                panel: Vec2::new(inner_width, body_height - board_h - gap),
            }
        }
    }

    /// 画板占比（宽屏按宽度、窄屏按高度）。
    pub fn board_ratio(&self) -> f32 {
        if self.bp.is_wide() {
            self.board.x / (self.board.x + self.panel.x)
        } else {
            self.board.y / (self.board.y + self.panel.y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 断点按_720dp_切换() {
        assert_eq!(Breakpoint::of(719.0), Breakpoint::Compact);
        assert_eq!(Breakpoint::of(720.0), Breakpoint::Wide);
        assert_eq!(Breakpoint::of(2560.0), Breakpoint::Wide);
    }

    #[test]
    fn 宽屏是左右分栏_窄屏是上下分栏() {
        let wide = Split::compute(1160.0, 700.0, Breakpoint::Wide);
        assert!((wide.board_ratio() - 0.65).abs() < 0.01);
        assert_eq!(wide.board.y, wide.panel.y, "左右分栏高度一致");

        let compact = Split::compute(380.0, 700.0, Breakpoint::Compact);
        assert_eq!(compact.board.x, compact.panel.x, "上下分栏宽度一致");
        assert!((compact.board_ratio() - 0.55).abs() < 0.01);
    }

    #[test]
    fn 尺寸不会超出可用区域() {
        for (w, h) in [(1160.0, 700.0), (380.0, 700.0), (700.0, 600.0)] {
            let bp = Breakpoint::of(w);
            let s = Split::compute(w, h, bp);
            let total = if bp.is_wide() {
                s.board.x + s.panel.x + bp.gap()
            } else {
                s.board.y + s.panel.y + bp.gap()
            };
            let avail = if bp.is_wide() { w } else { h };
            assert!(total <= avail + 0.01, "{w}x{h} 超出可用区域");
        }
    }
}
