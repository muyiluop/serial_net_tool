//! 响应式布局度量：根据窗口尺寸决定侧栏宽度、列数与控件尺寸。

#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
}

impl Metrics {
    pub fn from(size: egui::Vec2) -> Self {
        Self {
            width: size.x,
            height: size.y,
        }
    }

    /// 窄窗口：隐藏工具面板、侧栏可用图标栏。
    pub fn narrow(&self) -> bool {
        self.width < 1000.0
    }

    /// 紧凑窗口：缩小内边距与控件。
    pub fn compact(&self) -> bool {
        self.width < 1220.0
    }

    /// 宽屏：加宽工具面板、配置表单更多列。
    pub fn wide(&self) -> bool {
        self.width >= 1500.0
    }

    pub fn sidebar_width(&self) -> f32 {
        if self.wide() {
            264.0
        } else if self.compact() {
            204.0
        } else {
            236.0
        }
    }

    pub fn tools_width(&self) -> f32 {
        if self.wide() {
            384.0
        } else if self.compact() {
            248.0
        } else {
            320.0
        }
    }

    /// 配置表单列数：按可用宽度自适应。
    pub fn config_columns(&self, available: f32) -> usize {
        if available < 430.0 {
            1
        } else if available < 800.0 {
            2
        } else if available < 1160.0 {
            3
        } else if available < 1500.0 {
            4
        } else {
            5
        }
    }

    /// 单列控件宽度：铺满可用宽度并限制上下限。
    pub fn field_width(&self, available: f32, columns: usize) -> f32 {
        let gap = 16.0 * (columns.saturating_sub(1)) as f32;
        ((available - gap) / columns as f32).clamp(120.0, 340.0)
    }

    /// 发送框高度：随窗口高度收缩。
    pub fn send_text_height(&self) -> f32 {
        if self.height < 700.0 {
            44.0
        } else if self.height < 840.0 {
            56.0
        } else {
            68.0
        }
    }

    /// 日志区大致的工具条高度（用于给日志预留空间）。
    pub fn log_toolbar_height(&self) -> f32 {
        if self.compact() { 64.0 } else { 80.0 }
    }
}
