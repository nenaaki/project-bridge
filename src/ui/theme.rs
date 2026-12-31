//! 画面で使う色。

pub const BG: u32 = 0x2b2d31;
pub const PANEL: u32 = 0x313338;
pub const TEXT: u32 = 0xffffff;
pub const MUTED: u32 = 0xb5bac1;
pub const OK: u32 = 0x57f287;
pub const NG: u32 = 0xed4245;
pub const BUTTON: u32 = 0x5865f2;
pub const BUTTON_HOVER: u32 = 0x4752c4;
pub const INPUT: u32 = 0x1e1f22;
pub const FOCUS: u32 = 0x00a8fc;
/// 気をつけてほしいこと
pub const NOTICE: u32 = 0xf0b232;
/// 箱の枠の色（どの列のものかを示す）
pub const BACKLOG: u32 = 0x9b8cf0;
pub const GITHUB: u32 = 0x3fb99a;
pub const PC: u32 = 0x80848e;
pub const LINE: u32 = 0x80848e;
/// つなげられる箱と、いま落とせる箱の地の色
pub const TARGET: u32 = 0x1d3346;
pub const OVER: u32 = 0x2b5173;

/// 使えるかどうかの色（None は、まだわからない）
pub fn of_state(ok: Option<bool>) -> u32 {
    match ok {
        None => MUTED,
        Some(true) => OK,
        Some(false) => NG,
    }
}
