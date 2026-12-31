//! 画面全体のスクロールの中に、スクロールする一覧があるときの、ホイールの行き先を決める。
//!
//! GPUI はホイールの操作を内側にも外側にも伝えるので、そのままでは両方が同時に動く。
//! ここでは、ひと続きの操作で動くものを 1 つに絞る（ブラウザに近い動き）。

use std::time::{Duration, Instant};

/// これより間があいたら、別の操作とみなす
const PAUSE: Duration = Duration::from_millis(250);

/// スクロールするところ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// 画面全体
    Page,
    /// 画面の中の一覧（名前で見分ける）
    List(&'static str),
}

/// ひと続きの操作で動かしているもの
#[derive(Debug, Default)]
pub struct Wheel {
    last: Option<(Area, Instant)>,
}

impl Wheel {
    /// 画面全体が動いた
    pub fn page_scrolled(&mut self, now: Instant) {
        self.last = Some((Area::Page, now));
    }

    /// 一覧の上でホイールが回されたとき、一覧が受け持つか。false なら画面全体に任せる。
    /// `can_move` は、一覧がその向きにまだ動けるか
    pub fn list_takes(&mut self, list: &'static str, can_move: bool, now: Instant) -> bool {
        let list = Area::List(list);
        let takes = match self.last {
            // 続きの操作なら、途中で行き先を変えない（一覧が端に着いても、画面全体を動かさない）
            Some((area, at)) if now.duration_since(at) < PAUSE => area == list,
            _ => can_move,
        };
        if takes {
            self.last = Some((list, now));
        }
        takes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "list";

    #[test]
    fn list_keeps_wheel_until_pause() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut wheel = Wheel::default();
        assert!(wheel.list_takes(LIST, true, at(0)));
        // 端に着いても、回し続けている間は一覧が受け持つ
        assert!(wheel.list_takes(LIST, false, at(200)));
        assert!(wheel.list_takes(LIST, false, at(400)));
        // 手を止めてから回すと、画面全体に移る
        assert!(!wheel.list_takes(LIST, false, at(700)));
    }

    #[test]
    fn page_keeps_wheel_when_list_comes_under_pointer() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut wheel = Wheel::default();
        wheel.page_scrolled(at(0));
        assert!(!wheel.list_takes(LIST, true, at(100)));
        wheel.page_scrolled(at(100));
        assert!(!wheel.list_takes(LIST, true, at(300)));
        wheel.page_scrolled(at(300));
        assert!(wheel.list_takes(LIST, true, at(600)));
    }
}
