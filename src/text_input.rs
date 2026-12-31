//! 日本語を打てる 1 行の入力欄（案件の名前・一覧の絞り込みに使う）。
//!
//! 文字は IME を通して届くので、GPUI の `EntityInputHandler` で受ける
//! （GPUI の examples/input.rs と同じ仕組み）。カーソルの移動や削除のキーは自分で処理する。

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, InspectorElementId,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill,
    point, prelude::*, px, relative, rgb, rgba, size,
};

use crate::{COLOR_FOCUS, COLOR_INPUT, COLOR_MUTED, COLOR_TEXT};

/// 入力欄で起きたこと
pub enum InputEvent {
    Changed,
    /// Enter
    Submitted,
    /// Esc
    Cancelled,
}

/// 文字列と、選んでいる範囲（空ならカーソル）、変換中の範囲。位置はすべてバイト数
#[derive(Debug, Default)]
struct Text {
    content: String,
    selected: Range<usize>,
    marked: Option<Range<usize>>,
}

impl Text {
    fn previous(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self, offset: usize) -> usize {
        self.content[offset..]
            .chars()
            .next()
            .map_or(offset, |c| offset + c.len_utf8())
    }

    fn move_to(&mut self, offset: usize) {
        self.selected = offset..offset;
    }

    /// 選んでいる範囲（なければ `extend` が返す位置まで）を消す
    fn delete(&mut self, extend: impl Fn(&Self, usize) -> usize) {
        if self.selected.is_empty() {
            let from = self.selected.start;
            let to = extend(self, from);
            self.selected = from.min(to)..from.max(to);
        }
        self.replace(None, "");
    }

    /// 範囲（なければ、変換中のところか選んでいるところ）を置き換え、カーソルを後ろに置く。
    /// 入れたところの範囲を返す
    fn replace(&mut self, range_utf16: Option<Range<usize>>, new: &str) -> Range<usize> {
        let range = range_utf16
            .map(|r| self.utf8_range(&r))
            .or(self.marked.take())
            .unwrap_or(self.selected.clone());
        self.marked = None;
        self.content.replace_range(range.clone(), new);
        let inserted = range.start..range.start + new.len();
        self.move_to(inserted.end);
        inserted
    }

    /// 変換中の文字に置き換える。`selected_utf16` は、入れた文字の中でのカーソルの位置
    fn replace_marked(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new: &str,
        selected_utf16: Option<Range<usize>>,
    ) {
        let inserted = self.replace(range_utf16, new);
        if let Some(selected) = selected_utf16 {
            let start = inserted.start;
            self.selected = start + utf8_offset(new, selected.start)
                ..start + utf8_offset(new, selected.end.max(selected.start));
        }
        self.marked = (!new.is_empty()).then_some(inserted);
    }

    fn utf8_range(&self, range: &Range<usize>) -> Range<usize> {
        let start = utf8_offset(&self.content, range.start);
        start..utf8_offset(&self.content, range.end).max(start)
    }

    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        let count = |end: usize| self.content[..end].encode_utf16().count();
        count(range.start)..count(range.end)
    }
}

/// UTF-16 での位置を、バイト数での位置にする（後ろにはみ出したら終わりにする）
fn utf8_offset(text: &str, utf16: usize) -> usize {
    let mut count = 0;
    for (i, c) in text.char_indices() {
        if count >= utf16 {
            return i;
        }
        count += c.len_utf16();
    }
    text.len()
}

/// 1 行に入れられるよう、改行などを空白にする
fn one_line(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub struct TextInput {
    focus: FocusHandle,
    placeholder: SharedString,
    text: Text,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            placeholder: placeholder.into(),
            text: Text::default(),
            line: None,
            bounds: None,
        }
    }

    pub fn value(&self) -> &str {
        &self.text.content
    }

    /// 中身を入れ替え、全体を選んで、キー入力を受けられるようにする
    pub fn start(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text = Text {
            content: value.to_string(),
            selected: 0..value.len(),
            marked: None,
        };
        window.focus(&self.focus, cx);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = &keystroke.modifiers;
        // 変換中のキーは IME に任せる
        if self.text.marked.is_some() || m.alt || m.platform {
            return;
        }
        let selected = self.text.selected.clone();
        let all = 0..self.text.content.len();
        match (m.control, keystroke.key.as_str()) {
            (false, "enter") => cx.emit(InputEvent::Submitted),
            (false, "escape") => cx.emit(InputEvent::Cancelled),
            (false, "backspace") => {
                self.text.delete(Text::previous);
                self.changed(window, cx);
            }
            (false, "delete") => {
                self.text.delete(Text::next);
                self.changed(window, cx);
            }
            (false, "left") if selected.is_empty() => {
                self.text.move_to(self.text.previous(selected.start))
            }
            (false, "left") => self.text.move_to(selected.start),
            (false, "right") if selected.is_empty() => {
                self.text.move_to(self.text.next(selected.end))
            }
            (false, "right") => self.text.move_to(selected.end),
            (false, "home") => self.text.move_to(0),
            (false, "end") => self.text.move_to(all.end),
            (true, "a") => self.text.selected = all,
            (true, "c" | "x") => {
                if !selected.is_empty() {
                    let copied = self.text.content[selected].to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(copied));
                    if keystroke.key == "x" {
                        self.text.replace(None, "");
                        self.changed(window, cx);
                    }
                }
            }
            (true, "v") => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.text.replace(None, &one_line(&pasted));
                    self.changed(window, cx);
                }
            }
            // ふつうの文字は、このあと IME を通って届く
            _ => return,
        }
        cx.stop_propagation();
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if let (Some(line), Some(bounds)) = (&self.line, &self.bounds) {
            let offset = if self.text.content.is_empty() {
                0
            } else {
                line.closest_index_for_x(event.position.x - bounds.left())
            };
            self.text.move_to(offset.min(self.text.content.len()));
            window.notify_text_selection_changed(&self.focus);
        }
        cx.notify();
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.text.utf8_range(&range);
        actual.replace(self.text.utf16_range(&range));
        Some(self.text.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.text.utf16_range(&self.text.selected),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.text.marked.as_ref().map(|r| self.text.utf16_range(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.replace(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.replace_marked(range, text, selected);
        self.changed(window, cx);
    }

    /// 変換の候補を出す位置
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        if line.text.as_ref() != self.text.content {
            return None;
        }
        let range = self.text.utf8_range(&range);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let x = self.bounds?.localize(&position)?.x;
        let offset = self.line.as_ref()?.closest_index_for_x(x);
        let offset = offset.min(self.text.content.len());
        self.text
            .content
            .is_char_boundary(offset)
            .then(|| self.text.utf16_range(&(offset..offset)).start)
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        div()
            .track_focus(&self.focus)
            .w_full()
            .overflow_hidden()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { COLOR_FOCUS } else { COLOR_MUTED }))
            .bg(rgb(COLOR_INPUT))
            .cursor_text()
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .child(TextElement { input: cx.entity() })
    }
}

/// 文字・カーソル・選んでいる範囲を描く部品
struct TextElement {
    input: Entity<TextInput>,
}

struct Prepared {
    line: ShapedLine,
    cursor: PaintQuad,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Prepared>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Prepared> {
        let input = self.input.read(cx);
        let text = &input.text;
        let style = window.text_style();
        let empty = text.content.is_empty();
        let shown: SharedString = if empty {
            input.placeholder.clone()
        } else {
            text.content.clone().into()
        };
        let run = |len: usize, underline: bool| {
            let color = rgb(if empty { COLOR_MUTED } else { COLOR_TEXT }).into();
            TextRun {
                len,
                font: style.font(),
                color,
                background_color: None,
                underline: underline.then_some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                strikethrough: None,
            }
        };
        // 変換中のところには下線を引く
        let marked = text.marked.clone().unwrap_or(0..0);
        let runs: Vec<TextRun> = [
            run(marked.start, false),
            run(marked.len(), true),
            run(shown.len() - marked.end, false),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(shown, font_size, &runs, None);

        let x = |offset: usize| {
            bounds.left()
                + if empty {
                    px(0.)
                } else {
                    line.x_for_index(offset)
                }
        };
        let (start, end) = (x(text.selected.start), x(text.selected.end));
        let cursor = if text.selected.is_empty() {
            fill(
                Bounds::new(point(start, bounds.top()), size(px(2.), bounds.size.height)),
                rgb(COLOR_TEXT),
            )
        } else {
            fill(
                Bounds::from_corners(point(start, bounds.top()), point(end, bounds.bottom())),
                rgba(0x00a8_fc50),
            )
        };
        Some(Prepared { line, cursor })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Option<Prepared>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(Prepared { line, cursor }) = prepared.take() else {
            return;
        };
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if focus.is_focused(window) {
            window.paint_quad(cursor);
        }
        let height = window.line_height();
        let _ = line.paint(bounds.origin, height, TextAlign::Left, None, window, cx);
        self.input.update(cx, |input, _| {
            input.line = Some(line);
            input.bounds = Some(bounds);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(content: &str) -> Text {
        Text {
            content: content.into(),
            selected: content.len()..content.len(),
            marked: None,
        }
    }

    #[test]
    fn edits_japanese_by_character() {
        let mut t = text("販売システム");
        t.delete(Text::previous);
        assert_eq!(t.content, "販売システ");
        t.move_to(0);
        t.delete(Text::previous);
        assert_eq!(t.content, "販売システ");
        t.delete(Text::next);
        assert_eq!(t.content, "売システ");
        t.move_to(t.next(0));
        t.replace(None, "上");
        assert_eq!(t.content, "売上システ");
        t.selected = 0..t.content.len();
        t.replace(None, "a");
        assert_eq!((t.content.as_str(), t.selected.clone()), ("a", 1..1));
    }

    #[test]
    fn replaces_text_being_converted() {
        let mut t = text("新");
        t.replace_marked(None, "はんばい", Some(4..4));
        assert_eq!(t.marked, Some(3..15));
        t.replace_marked(None, "販売", Some(0..2));
        assert_eq!(t.content, "新販売");
        assert_eq!(t.selected, 3..9);
        // 確定すると、変換中ではなくなる
        t.replace(None, "販売");
        assert_eq!((t.content.as_str(), t.marked.clone()), ("新販売", None));
        assert_eq!(t.selected, 9..9);
        // 変換をやめると消える
        t.replace_marked(None, "か", None);
        t.replace_marked(None, "", None);
        assert_eq!((t.content.as_str(), t.marked.clone()), ("新販売", None));
    }

    #[test]
    fn converts_utf16_offsets() {
        // 𠮷 は UTF-16 で 2 つ、UTF-8 で 4 バイト
        let t = text("𠮷野a");
        assert_eq!(t.utf8_range(&(2..3)), 4..7);
        assert_eq!(t.utf16_range(&(4..8)), 2..4);
        assert_eq!(t.utf8_range(&(3..99)), 7..8);
    }

    #[test]
    fn pastes_as_one_line() {
        assert_eq!(one_line(" 販売\nシステム\r\n"), "販売 システム");
    }
}
