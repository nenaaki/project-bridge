//! アプリのアイコン。「PjB」の文字で、`j` の尾が `P` の下まで伸びて橋になる。
//!
//! 画像ファイルを持たずに、要る大きさでその場で描く。トレイ（`tray.rs`）と、exe に入れる
//! アイコン（`build.rs`）の両方がここを使うので、ほかのモジュールには依存させない。
//!
//! 座標は 100×100 を基準にする。

type Rgb = [u8; 3];
type Point = (f32, f32);

const GROUND: Rgb = [0x33, 0x34, 0x3b];
const INK: Rgb = [0xf7, 0xf2, 0xe8];
/// `j` の点
const ACCENT: Rgb = [0xe0, 0xa3, 0x8c];

/// これより小さいときは、つぶれないように線を太くし、尾を短くする
const SMALL_BELOW: u32 = 48;

/// 1 画素を縦横にいくつに分けて色を調べるか（縁をなめらかにする）
const SAMPLES: usize = 8;

/// `size`×`size` の絵を、上の行から RGBA で返す
pub fn rgba(size: u32) -> Vec<u8> {
    let shapes = shapes(if size < SMALL_BELOW { &SMALL } else { &LARGE });
    let size = size as usize;
    let width = size * SAMPLES;
    let step = 100. / width as f32;

    let mut out = Vec::with_capacity(size * size * 4);
    let mut line: Vec<Option<Rgb>> = vec![None; width];
    for y in 0..size {
        let mut sums = vec![[0u32; 4]; size];
        for sample in 0..SAMPLES {
            line.fill(None);
            for (path, color) in &shapes {
                path.paint_line(
                    ((y * SAMPLES + sample) as f32 + 0.5) * step,
                    step,
                    *color,
                    &mut line,
                );
            }
            for (x, color) in line.iter().enumerate() {
                if let Some([r, g, b]) = *color {
                    let sum = &mut sums[x / SAMPLES];
                    for (total, value) in sum.iter_mut().zip([r, g, b, 1]) {
                        *total += u32::from(value);
                    }
                }
            }
        }
        for [r, g, b, hits] in sums {
            let average = |total: u32| total.checked_div(hits).unwrap_or(0) as u8;
            let alpha = hits * 255 / (SAMPLES * SAMPLES) as u32;
            out.extend([average(r), average(g), average(b), alpha as u8]);
        }
    }
    out
}

/// 文字の置き方と太さ
struct Style {
    top: f32,
    height: f32,
    /// 縦の線の太さ
    stem: f32,
    /// 横の線の太さ
    hair: f32,
    /// 丸みの一番太いところ
    curve: f32,
    /// P・j・B の左端
    left: [f32; 3],
    /// P・B の幅
    width: [f32; 2],
    /// j の、点を除いた縦の線の上端（`top` から）
    j_top: f32,
    /// j の尾が左へ伸びる長さと、下がる深さ
    tail: (f32, f32),
    /// j の点の、`top` からの位置と半径
    dot: (f32, f32),
}

const LARGE: Style = Style {
    top: 26.,
    height: 42.,
    stem: 6.6,
    hair: 2.3,
    curve: 6.9,
    left: [15.5, 46., 60.],
    width: [26., 24.5],
    j_top: 15.,
    tail: (30., 15.),
    dot: (5., 4.1),
};

/// 16px のときに、縦の線の左端と文字の上下が画素の境目に来る（1 画素は 6.25）
const SMALL: Style = Style {
    top: 18.75,
    height: 50.,
    stem: 9.4,
    hair: 6.25,
    curve: 9.4,
    left: [6.25, 43.75, 62.5],
    width: [29., 31.25],
    j_top: 18.75,
    tail: (13., 14.),
    dot: (6.25, 5.4),
};

/// 下に置くものから順に並べた形と色
fn shapes(style: &Style) -> Vec<(Path, Rgb)> {
    let Style {
        top,
        height,
        stem,
        hair,
        curve,
        left: [p, j, b],
        width: [p_width, b_width],
        ..
    } = *style;
    // B の上の丸みは、下より少し小さくする
    let upper = height * 0.475;
    let lower_top = top + upper - hair;
    vec![
        (Path::rounded_square(100., 23.), GROUND),
        (Path::rect(p, top, stem, height), INK),
        (
            Path::bowl((p, top), (p_width, height * 0.55), stem, hair, curve),
            INK,
        ),
        (letter_j(style), INK),
        (
            Path::bowl((b, top), (b_width * 0.92, upper), stem, hair, curve),
            INK,
        ),
        (
            Path::bowl(
                (b, lower_top),
                (b_width, top + height - lower_top),
                stem,
                hair,
                curve * 1.06,
            ),
            INK,
        ),
        (
            Path::circle((j + stem / 2., top + style.dot.0), style.dot.1),
            ACCENT,
        ),
    ]
}

/// `j` の縦の線と、左へ細くなりながら伸びる尾
fn letter_j(style: &Style) -> Path {
    let (reach, depth) = style.tail;
    let (left, right) = (style.left[1], style.left[1] + style.stem);
    let bottom = style.top + style.height + depth;
    let bend = bottom - depth * 1.25;
    let tip = left - reach;
    let hair = style.hair;

    let mut path = Path::start((left, style.top + style.j_top));
    path.line((right, style.top + style.j_top));
    path.line((right, bend));
    path.curve(
        (right, bend + (bottom - bend) * 0.72),
        (right - (right - tip) * 0.36, bottom),
        (tip, bottom - hair * 0.1),
    );
    path.line((tip, bottom - hair * 0.75));
    path.curve(
        (left - reach * 0.18, bottom - hair),
        (left, bend + (bottom - bend) * 0.6),
        (left, bend),
    );
    path
}

/// 曲線を細かい直線にした、閉じた輪郭の集まり。重なったところは穴になる
struct Path {
    contours: Vec<Vec<Point>>,
}

impl Path {
    fn start(at: Point) -> Self {
        Self {
            contours: vec![vec![at]],
        }
    }

    /// 新しい輪郭を始める
    fn move_to(&mut self, at: Point) {
        self.contours.push(vec![at]);
    }

    fn current(&mut self) -> &mut Vec<Point> {
        self.contours.last_mut().expect("輪郭は必ず 1 つはある")
    }

    fn line(&mut self, to: Point) {
        self.current().push(to);
    }

    /// 3 次のベジエ曲線
    fn curve(&mut self, c1: Point, c2: Point, to: Point) {
        const STEPS: u32 = 32;
        let contour = self.current();
        let from = contour[contour.len() - 1];
        contour.extend((1..=STEPS).map(|i| {
            let t = i as f32 / STEPS as f32;
            let u = 1. - t;
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * d
            };
            (mix(from.0, c1.0, c2.0, to.0), mix(from.1, c1.1, c2.1, to.1))
        }));
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Self {
        let mut path = Self::start((x, y));
        path.line((x + width, y));
        path.line((x + width, y + height));
        path.line((x, y + height));
        path
    }

    fn circle(center: Point, radius: f32) -> Self {
        Self::rounded((center.0 - radius, center.1 - radius), radius * 2., radius)
    }

    fn rounded_square(size: f32, radius: f32) -> Self {
        Self::rounded((0., 0.), size, radius)
    }

    fn rounded((x, y): Point, size: f32, radius: f32) -> Self {
        // 円の 4 分の 1 をベジエ曲線で近似するときの、角から制御点までの長さ
        let c = radius * (1. - 0.5523);
        let (r, b) = (x + size, y + size);
        let mut path = Self::start((x + radius, y));
        path.line((r - radius, y));
        path.curve((r - c, y), (r, y + c), (r, y + radius));
        path.line((r, b - radius));
        path.curve((r, b - c), (r - c, b), (r - radius, b));
        path.line((x + radius, b));
        path.curve((x + c, b), (x, b - c), (x, b - radius));
        path.line((x, y + radius));
        path.curve((x, y + c), (x + c, y), (x + radius, y));
        path
    }

    /// 縦の線から右へふくらむ丸み。上下は細く（`hair`）、右で太くなる（`curve`）
    fn bowl((x, y): Point, (width, height): (f32, f32), stem: f32, hair: f32, curve: f32) -> Self {
        /// 曲線の張り
        const TENSION: f32 = 0.6;
        let (bottom, middle) = (y + height, y + height / 2.);

        let (turn, right) = (x + width * 0.42, x + width);
        let bulge = turn + (right - turn) * TENSION;
        let rise = height / 2. * TENSION;
        let mut path = Self::start((x, y));
        path.line((turn, y));
        path.curve((bulge, y), (right, middle - rise), (right, middle));
        path.curve((right, middle + rise), (bulge, bottom), (turn, bottom));
        path.line((x, bottom));

        let (turn, right) = (x + width * 0.40, right - curve);
        let bulge = turn + (right - turn) * TENSION;
        let rise = (height / 2. - hair) * TENSION;
        let (y, bottom) = (y + hair, bottom - hair);
        path.move_to((x + stem, y));
        path.line((turn, y));
        path.curve((bulge, y), (right, middle - rise), (right, middle));
        path.curve((right, middle + rise), (bulge, bottom), (turn, bottom));
        path.line((x + stem, bottom));
        path
    }

    /// 高さ `y` の横 1 列のうち、形の内側を `color` で塗る。`step` は 1 マスの幅
    fn paint_line(&self, y: f32, step: f32, color: Rgb, line: &mut [Option<Rgb>]) {
        let mut crossings: Vec<f32> = self
            .contours
            .iter()
            .flat_map(|contour| contour.iter().zip(contour.iter().cycle().skip(1)))
            .filter(|(a, b)| (a.1 <= y) != (b.1 <= y))
            .map(|(a, b)| a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0))
            .collect();
        crossings.sort_by(f32::total_cmp);
        let cell = |x: f32| ((x / step).round().max(0.) as usize).min(line.len());
        let spans: Vec<_> = crossings
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| cell(pair[0])..cell(pair[1]))
            .collect();
        for span in spans {
            line[span].fill(Some(color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100×100 の座標にある画素
    fn pixel(icon: &[u8], size: usize, (x, y): Point) -> [u8; 4] {
        let index = |v: f32| (v / 100. * size as f32) as usize;
        let start = (index(y) * size + index(x)) * 4;
        icon[start..start + 4].try_into().unwrap()
    }

    fn opaque([r, g, b]: Rgb) -> [u8; 4] {
        [r, g, b, 255]
    }

    #[test]
    fn draws_the_letters_and_the_bridging_tail() {
        let icon = rgba(256);
        assert_eq!(icon.len(), 256 * 256 * 4);
        let at = |point| pixel(&icon, 256, point);
        assert_eq!(at((0., 0.))[3], 0, "角は透明");
        assert_eq!(at((50., 10.)), opaque(GROUND));
        assert_eq!(at((18., 60.)), opaque(INK), "P の縦の線");
        assert_eq!(at((27., 37.)), opaque(GROUND), "P の輪の中");
        assert_eq!(at((49., 31.)), opaque(ACCENT), "j の点");
        assert_eq!(at((26., 81.5)), opaque(INK), "P の下まで伸びる尾");
    }

    #[test]
    fn stays_sharp_in_the_tray() {
        let icon = rgba(16);
        assert_eq!(icon.len(), 16 * 16 * 4);
        // P・j・B の縦の線の左端の画素が、にじまない
        for x in [7., 45., 63.] {
            assert_eq!(pixel(&icon, 16, (x, 60.)), opaque(INK));
        }
    }
}
