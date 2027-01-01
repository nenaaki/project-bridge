//! 画面全体のスクロールの中に、スクロールする一覧があるときの、ホイールの行き先を決める。
//!
//! GPUI はホイールの操作を内側にも外側にも伝えるので、そのままでは両方が同時に動く。
//! ここでは、ひと続きの操作で動くものを 1 つに絞る（ブラウザに近い動き）。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, Bounds, Pixels, ScrollEvent, ScrollHandle, Window, px};

/// これより間があいたら、別の操作とみなす
const PAUSE: Duration = Duration::from_millis(250);

/// 見えるところまで動かすときに、下に残す余白
const REVEAL_MARGIN: Pixels = px(24.);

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
    /// 画面全体の位置
    page: ScrollHandle,
    last: Option<(Area, Instant)>,
}

impl Wheel {
    pub fn page(&self) -> &ScrollHandle {
        &self.page
    }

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

/// 画面全体と一覧で共有する `Wheel`
pub type SharedWheel = Rc<RefCell<Wheel>>;

/// `shown`（ウィンドウの中での位置）が画面の下にはみ出していたら、次の描画で見えるところまで動かす
pub fn reveal(wheel: &SharedWheel, shown: Bounds<Pixels>, window: &Window) {
    let page = wheel.borrow().page().clone();
    let hidden = shown.bottom() + REVEAL_MARGIN - page.bounds().bottom();
    if hidden > px(0.) {
        window.on_next_frame(move |window, _| {
            let mut offset = page.offset();
            offset.y -= hidden;
            page.set_offset(offset);
            window.refresh();
        });
    }
}

/// 画面全体が動いたときの処理。一覧が受け持ったホイールでは呼ばれない
pub fn page_scrolled(
    wheel: &SharedWheel,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    let wheel = wheel.clone();
    move |_, _, _| wheel.borrow_mut().page_scrolled(Instant::now())
}

/// 画面の中の一覧でホイールが回されたときの処理。一覧と画面全体の、どちらか一方だけを動かす。
/// GPUI が一覧の位置を動かしたあとに呼ばれるので、画面全体に任せるときは位置を戻す
pub fn list_scrolled(
    name: &'static str,
    handle: &ScrollHandle,
    wheel: &SharedWheel,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    let (handle, wheel) = (handle.clone(), wheel.clone());
    move |event, window, cx| {
        let delta = event.delta.pixel_delta(window.line_height()).y;
        if delta == px(0.) {
            return;
        }
        // 位置は、一番上が 0 で、下に行くほど小さくなる
        let mut before = handle.offset();
        before.y -= delta;
        let can_move = if delta > px(0.) {
            before.y < px(0.)
        } else {
            before.y > -handle.max_offset().y
        };
        if wheel
            .borrow_mut()
            .list_takes(name, can_move, Instant::now())
        {
            cx.stop_propagation();
        } else {
            handle.set_offset(before);
        }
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
