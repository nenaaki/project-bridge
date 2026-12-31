//! 図の地と線、つなげられる箱。マウスの操作を受けて、`CaseMap` に伝える。

use std::rc::Rc;

use gpui::{
    App, Bounds, Canvas, ClickEvent, Context, CursorStyle, Div, ElementId, ExternalPaths,
    MouseMoveEvent, PathBuilder, Pixels, Point, Stateful, Window, canvas, div, point, prelude::*,
    px, rgb,
};

use super::CaseMap;
use super::layout::{BOX_HEIGHT, COLUMN_GAP, Curve, Position};
use super::scene::MapLine;
use crate::cases::{Link, RepoRef};
use crate::ui::case::drag::{Dragged, Item, draggable};
use crate::ui::theme;
use crate::ui::widgets::link;

/// 線を選べる、線からの距離
const LINE_REACH: f32 = 8.;

impl CaseMap {
    /// 図の使い方。操作の途中なら、次にすること
    pub(super) fn map_hint(&self, cx: &App) -> String {
        if let Some(item) = &self.connecting {
            return format!("「{}」をつなぐ箱を押してください", item.label());
        }
        if self.selected_link.is_some() {
            return "「外す」を押すと線だけが消えます。箱は残ります".into();
        }
        if self.dragging.is_some() {
            return "色の付いた箱の上で放すとつながります".into();
        }
        if cx.has_active_drag() {
            return "リポジトリのクローンは作業場所に、それ以外は共有フォルダに入れます".into();
        }
        "箱から箱へドラッグするか、続けて押すとつながります。線を押すと外せます".into()
    }

    /// 図の地。線を描き、線を選ぶ操作と、箱のないところに落とす操作を受ける
    pub(super) fn map_surface(
        &self,
        lines: Vec<MapLine>,
        column_width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let find = {
            let origin = self.map_origin.clone();
            let lines: Vec<(Curve, Link)> = lines
                .iter()
                .filter_map(|line| Some((line.curve, line.link.clone()?)))
                .collect();
            Rc::new(move |mouse: Point<Pixels>| {
                let at = mouse - origin.get();
                let at = Position {
                    x: f32::from(at.x),
                    y: f32::from(at.y),
                };
                // 線があるのは列の間だけ
                if at.x.rem_euclid(column_width + COLUMN_GAP) <= column_width {
                    return None;
                }
                lines
                    .iter()
                    .map(|(curve, link)| (curve.distance(at), link))
                    .filter(|(distance, _)| *distance <= LINE_REACH)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, link)| link.clone())
            })
        };
        let find_hovered = find.clone();
        div()
            .id("map")
            .relative()
            .flex_shrink_0()
            .when(self.hovered_link.is_some(), |surface| {
                surface.cursor(CursorStyle::PointingHand)
            })
            .child(self.line_canvas(lines, column_width))
            .on_mouse_move(cx.listener(move |map, event: &MouseMoveEvent, _, cx| {
                let hovered = if cx.has_active_drag() {
                    None
                } else {
                    find_hovered(event.position)
                };
                if map.hovered_link != hovered {
                    map.hovered_link = hovered;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |map, event: &ClickEvent, _, cx| {
                // ドラッグを終えたときにも呼ばれる
                if !cx.has_active_drag() {
                    map.connecting = None;
                    map.selected_link = find(event.position());
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|map, dragged: &Dragged, _, cx| map.dropped_on_map(dragged, cx)))
            .on_drop(
                cx.listener(|map, paths: &ExternalPaths, _, cx| {
                    map.dropped_folders(paths, None, cx)
                }),
            )
    }

    /// 線と、ドラッグしている間の、箱からマウスまでの線を描く
    fn line_canvas(&self, lines: Vec<MapLine>, column_width: f32) -> Canvas<()> {
        let origin = self.map_origin.clone();
        let (hovered, selected) = (self.hovered_link.clone(), self.selected_link.clone());
        // フォルダを外から落とすときは、箱からの線を描かない
        let drag_start = self.dragging.as_ref().and(self.drag_start);
        canvas(
            move |bounds: Bounds<Pixels>, _, _| origin.set(bounds.origin),
            move |bounds, _, window, cx| {
                for line in &lines {
                    let active =
                        line.link.is_some() && (line.link == hovered || line.link == selected);
                    let color = if active { theme::FOCUS } else { theme::LINE };
                    let width = if active { 2.5 } else { 1.5 };
                    paint_curve(
                        &line.curve,
                        line.dashed,
                        width,
                        color,
                        bounds.origin,
                        window,
                    );
                }
                if let Some(start) = drag_start
                    && cx.has_active_drag()
                {
                    let mouse = window.mouse_position() - bounds.origin;
                    let end = Position {
                        x: f32::from(mouse.x),
                        y: f32::from(mouse.y),
                    };
                    // マウスのある側の端から出す
                    let x = if end.x > start.x + column_width / 2. {
                        start.x + column_width
                    } else {
                        start.x
                    };
                    let start = Position {
                        x,
                        y: start.y + BOX_HEIGHT / 2.,
                    };
                    let curve = Curve { start, end };
                    paint_curve(&curve, false, 2., theme::FOCUS, bounds.origin, window);
                }
            },
        )
        .absolute()
        .size_full()
    }

    /// 選んだ線の真ん中に出す「外す」
    pub(super) fn unlink_button(
        &self,
        id: u64,
        lines: &[MapLine],
        cx: &Context<Self>,
    ) -> Option<Div> {
        const WIDTH: f32 = 44.;
        const HEIGHT: f32 = 24.;
        let selected = self.selected_link.clone()?;
        let line = lines
            .iter()
            .find(|line| line.link.as_ref() == Some(&selected))?;
        let middle = line.curve.middle();
        Some(
            div()
                .absolute()
                .left(px(middle.x - WIDTH / 2.))
                .top(px(middle.y - HEIGHT / 2.))
                .child(
                    link(
                        "map-unlink",
                        "外す",
                        cx.listener(move |map, _, _, cx| {
                            map.selected_link = None;
                            map.hovered_link = None;
                            map.state.workspace.update(cx, |workspace, cx| {
                                workspace.edit(|cases| cases.unlink(id, &selected), cx)
                            });
                        }),
                    )
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
                    .bg(rgb(theme::INPUT))
                    .occlude(),
                ),
        )
    }

    /// つなげられる箱にする（つかむ・受ける・押す）
    pub(super) fn item_box(
        &self,
        id: impl Into<ElementId>,
        card: Div,
        item: Item,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let source = self.dragging.as_ref().or(self.connecting.as_ref());
        let connectable = source.is_some_and(|source| source.link_to(&item).is_some());
        let card = match &item {
            Item::Repo(repo) => self.takes_folders(card, repo.clone(), cx),
            _ => card,
        };
        let (over, target, clicked) = (item.clone(), item.clone(), item.clone());
        let origin = self.map_origin.clone();
        let card = card
            .id(id)
            .cursor_grab()
            .when(connectable, |card| {
                card.border_color(rgb(theme::FOCUS)).bg(rgb(theme::TARGET))
            })
            .when(source == Some(&item), |card| {
                card.border_color(rgb(theme::FOCUS))
            })
            .drag_over::<Dragged>(move |style, dragged, _, _| {
                if dragged.item.link_to(&over).is_some() {
                    style.bg(rgb(theme::OVER))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |map, dragged: &Dragged, _, cx| {
                map.dropped_on_item(dragged, &target, cx)
            }))
            .on_click(cx.listener(move |map, _: &ClickEvent, _, cx| {
                // 図の地まで届くと、選んだものが取り消される
                cx.stop_propagation();
                map.item_clicked(&clicked, cx)
            }));
        let map = cx.weak_entity();
        draggable(card, item, true, move |item, offset, window, cx| {
            let corner = window.mouse_position() - offset - origin.get();
            let corner = Position {
                x: f32::from(corner.x),
                y: f32::from(corner.y),
            };
            map.update(cx, |map, cx| {
                map.drag_started(item.clone(), Some(corner), cx)
            })
            .ok();
        })
    }

    /// エクスプローラーなどから落としたフォルダを、`repo` のものとして受ける
    pub(super) fn takes_folders(&self, card: Div, repo: RepoRef, cx: &Context<Self>) -> Div {
        card.drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::OVER)))
            .on_drop(cx.listener(move |map, paths: &ExternalPaths, _, cx| {
                map.dropped_folders(paths, Some(repo.clone()), cx)
            }))
    }
}

fn paint_curve(
    curve: &Curve,
    dashed: bool,
    width: f32,
    color: u32,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let at = |position: Position| origin + point(px(position.x), px(position.y));
    let mut path = PathBuilder::stroke(px(width));
    if dashed {
        path = path.dash_array(&[px(4.), px(4.)]);
    }
    let (a, b) = curve.controls();
    path.move_to(at(curve.start));
    path.cubic_bezier_to(at(curve.end), at(a), at(b));
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}
