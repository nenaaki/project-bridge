//! 日本語を打てる入力欄（案件の名前・一覧の絞り込みなど）。`multiline` を付けると、折り返して何行でも打てる。
//!
//! 文字は IME を通して届くので、GPUI の `EntityInputHandler` で受ける
//! （GPUI の examples/input.rs と同じ仕組み）。カーソルの移動や削除のキーは自分で処理する。

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, InspectorElementId,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Style,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill, point,
    prelude::*, px, relative, rgb, rgba, size,
};

use super::theme;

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

/// 何行でも打てる欄の、改行と字下げを残す
fn many_lines(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' => c,
            '\r' => '\n',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// 何行でも打てる欄の、中身が少ないときの高さ（行）
const MIN_ROWS: usize = 4;

pub struct TextInput {
    focus: FocusHandle,
    placeholder: SharedString,
    multiline: bool,
    text: Text,
    shown: Option<Shown>,
}

/// 最後に描いたもの（マウスの位置や、変換の候補を出す位置を求めるのに使う）
struct Shown {
    content: String,
    /// 改行で区切った行と、その始まりの位置。1 つの行が、折り返して何段かになることがある
    lines: Vec<(usize, WrappedLine)>,
    row: Pixels,
    bounds: Bounds<Pixels>,
}

impl Shown {
    fn new(content: String, lines: Vec<WrappedLine>, row: Pixels, bounds: Bounds<Pixels>) -> Self {
        let mut start = 0;
        let lines = lines.into_iter().map(|line| {
            let at = start;
            // 改行の 1 文字分を足す
            start += line.len() + 1;
            (at, line)
        });
        Self {
            content,
            lines: lines.collect(),
            row,
            bounds,
        }
    }

    /// 行と、その上の端の位置
    fn rows(&self) -> impl Iterator<Item = (usize, &WrappedLine, Pixels)> {
        let mut top = px(0.);
        self.lines.iter().map(move |(start, line)| {
            let y = top;
            top += line.size(self.row).height;
            (*start, line, y)
        })
    }

    /// 文字の位置の、左上からの座標
    fn position(&self, offset: usize) -> Point<Pixels> {
        let line = self
            .rows()
            .take_while(|(start, ..)| *start <= offset)
            .last();
        line.and_then(|(start, line, y)| {
            let at = line.position_for_index(offset - start, self.row)?;
            Some(point(at.x, at.y + y))
        })
        .unwrap_or_default()
    }

    /// 左上からの座標に、一番近い文字の位置
    fn offset(&self, at: Point<Pixels>) -> usize {
        let y = at.y.max(px(0.));
        let line = self.rows().take_while(|(_, _, top)| *top <= y).last();
        let offset = line.map_or(0, |(start, line, top)| {
            // 一番下より下なら、最後の段とみなす
            let last = line.size(self.row).height - self.row / 2.;
            let at = point(at.x.max(px(0.)), (y - top).min(last));
            let (Ok(i) | Err(i)) = line.closest_index_for_position(at, self.row);
            start + i
        });
        offset.min(self.content.len())
    }
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(placeholder: &'static str, cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            placeholder: placeholder.into(),
            multiline: false,
            text: Text::default(),
            shown: None,
        }
    }

    /// 折り返して何行でも打てるようにする。Enter は改行になり、Ctrl+Enter で決める
    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    /// 1 段上か下の、同じくらいの横の位置
    fn vertical(&self, offset: usize, rows: f32) -> usize {
        let Some(shown) = self
            .shown
            .as_ref()
            .filter(|s| s.content == self.text.content)
        else {
            return offset;
        };
        let mut at = shown.position(offset);
        at.y += shown.row * (rows + 0.5);
        if at.y < px(0.) { 0 } else { shown.offset(at) }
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
            (false, "enter") if self.multiline => {
                self.text.replace(None, "\n");
                self.changed(window, cx);
            }
            (_, "enter") => cx.emit(InputEvent::Submitted),
            (false, "up") if self.multiline => {
                self.text.move_to(self.vertical(selected.start, -1.))
            }
            (false, "down") if self.multiline => self.text.move_to(self.vertical(selected.end, 1.)),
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
                    let pasted = if self.multiline {
                        many_lines(&pasted)
                    } else {
                        one_line(&pasted)
                    };
                    self.text.replace(None, &pasted);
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
        if let Some(shown) = &self.shown {
            let offset = shown.offset(event.position - shown.bounds.origin);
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
        let shown = self.shown.as_ref()?;
        if shown.content != self.text.content {
            return None;
        }
        let range = self.text.utf8_range(&range);
        let (start, end) = (shown.position(range.start), shown.position(range.end));
        // 折り返しをまたぐときは、始まりの位置に出す
        let width = if start.y == end.y {
            end.x - start.x
        } else {
            px(0.)
        };
        Some(Bounds::new(bounds.origin + start, size(width, shown.row)))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let shown = self.shown.as_ref()?;
        let offset = shown.offset(shown.bounds.localize(&position)?);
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
            .border_color(rgb(if focused { theme::FOCUS } else { theme::MUTED }))
            .bg(rgb(theme::INPUT))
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

impl TextInput {
    /// 描く文字を並べる。`width` があれば、そこで折り返す
    fn shape(&self, width: Option<Pixels>, window: &Window) -> Vec<WrappedLine> {
        let text = &self.text;
        let style = window.text_style();
        let empty = text.content.is_empty();
        let shown: SharedString = if empty {
            self.placeholder.clone()
        } else {
            text.content.clone().into()
        };
        let marked = text.marked.clone().unwrap_or(0..0);
        let mut ends = vec![
            marked.start,
            marked.end,
            text.selected.start,
            text.selected.end,
            shown.len(),
        ];
        ends.sort_unstable();
        let mut start = 0;
        let mut runs = Vec::new();
        for end in ends {
            if end <= start {
                continue;
            }
            let color = rgb(if empty { theme::MUTED } else { theme::TEXT }).into();
            runs.push(TextRun {
                len: end - start,
                font: style.font(),
                color,
                background_color: text
                    .selected
                    .contains(&start)
                    .then(|| rgba(0x00a8_fc50).into()),
                // 変換中のところには下線を引く
                underline: marked.contains(&start).then_some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                strikethrough: None,
            });
            start = end;
        }
        let font_size = style.font_size.to_pixels(window.rem_size());
        let width = width.filter(|_| self.multiline);
        let lines = window
            .text_system()
            .shape_text(shown, font_size, &runs, width, None);
        lines
            .map(|lines| lines.into_iter().collect())
            .unwrap_or_default()
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Shown>;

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
        let row = window.line_height();
        if !self.input.read(cx).multiline {
            style.size.height = row.into();
            return (window.request_layout(style, [], cx), ());
        }
        let input = self.input.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let lines = input.read(cx).shape(width, window);
            let height = lines
                .iter()
                .fold(px(0.), |height, line| height + line.size(row).height);
            size(width.unwrap_or_default(), height.max(row * MIN_ROWS))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Shown> {
        let input = self.input.read(cx);
        let lines = input.shape(Some(bounds.size.width), window);
        let content = input.text.content.clone();
        Some(Shown::new(content, lines, window.line_height(), bounds))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Option<Shown>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(shown) = prepared.take() else {
            return;
        };
        let input = self.input.read(cx);
        let (focus, selected) = (input.focus.clone(), input.text.selected.clone());
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for (_, line, top) in shown.rows() {
            let origin = point(bounds.left(), bounds.top() + top);
            let left = TextAlign::Left;
            let _ = line.paint_background(origin, shown.row, left, None, window, cx);
            let _ = line.paint(origin, shown.row, left, None, window, cx);
        }
        if focus.is_focused(window) && selected.is_empty() {
            let at = bounds.origin + shown.position(selected.start);
            let cursor = Bounds::new(at, size(px(2.), shown.row));
            window.paint_quad(fill(cursor, rgb(theme::TEXT)));
        }
        self.input.update(cx, |input, _| input.shown = Some(shown));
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
        assert_eq!(many_lines("販売\r\n  一覧\t\r\n"), "販売\n  一覧 \n");
    }
}
