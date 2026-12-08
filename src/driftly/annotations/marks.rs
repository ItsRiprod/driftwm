use cosmic_text::Buffer;
use driftly_core::model::RunState;

use super::editor::dimmed;
use super::markdown::Drawn;
use super::rewrite::Position;

const BULLET: usize = 1;
const OPEN: usize = 2;
const CHECKED: usize = 3;
const TASK_SCALE: f32 = 0.5;
const BUTTON_RADIUS: f32 = 0.55;
const BUTTON_GAP: f32 = 0.3;
const BUTTON_DISC: f32 = 0.16;
const PASSED: [u8; 4] = [46, 160, 67, 255];
const FAILED: [u8; 4] = [218, 54, 51, 255];

pub fn scale(drawn: Drawn) -> f32 {
    match drawn {
        Drawn::Bullet => 1.0,
        Drawn::Task { .. } => TASK_SCALE,
    }
}

pub fn tag(drawn: Drawn) -> usize {
    match drawn {
        Drawn::Bullet => BULLET,
        Drawn::Task { checked: false } => OPEN,
        Drawn::Task { checked: true } => CHECKED,
    }
}

fn untag(tag: usize) -> Option<Drawn> {
    match tag {
        BULLET => Some(Drawn::Bullet),
        OPEN => Some(Drawn::Task { checked: false }),
        CHECKED => Some(Drawn::Task { checked: true }),
        _ => None,
    }
}

pub struct Mark {
    drawn: Drawn,
    line: usize,
    start: usize,
    end: usize,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    baseline: f32,
    size: f32,
}

pub fn collect(buffer: &Buffer) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let Some(drawn) = untag(glyph.metadata) else {
                continue;
            };
            match marks.last_mut() {
                Some(mark)
                    if mark.line == run.line_i
                        && mark.end == glyph.start
                        && mark.drawn == drawn =>
                {
                    mark.end = glyph.end;
                    mark.left = mark.left.min(glyph.x);
                    mark.right = mark.right.max(glyph.x + glyph.w);
                }
                _ => marks.push(Mark {
                    drawn,
                    line: run.line_i,
                    start: glyph.start,
                    end: glyph.end,
                    left: glyph.x,
                    right: glyph.x + glyph.w,
                    top: run.line_top,
                    height: run.line_height,
                    baseline: run.line_y,
                    size: glyph.font_size / scale(drawn),
                }),
            }
        }
    }
    marks
}

fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn triangle(p: (f32, f32), corners: [(f32, f32); 3]) -> f32 {
    (0..3)
        .map(|index| {
            let (a, b) = (corners[index], corners[(index + 1) % 3]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            ((p.1 - a.1) * dx - (p.0 - a.0) * dy) / dx.hypot(dy)
        })
        .fold(f32::MAX, f32::min)
}

fn rounded_box(x: f32, y: f32, half: (f32, f32), round: f32) -> f32 {
    let (qx, qy) = (x.abs() - half.0 + round, y.abs() - half.1 + round);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
}

pub struct Target<'a> {
    pub pixels: &'a mut [u8],
    pub width: i32,
    pub height: i32,
    pub pad: i32,
}

impl Target<'_> {
    fn shade(
        &mut self,
        center: (f32, f32),
        reach: (f32, f32),
        color: [u8; 4],
        inside: impl Fn(f32, f32) -> f32,
    ) {
        let [r, g, b, a] = color;
        let span =
            |c: f32, reach: f32| (c - reach - 1.0).floor() as i32..=(c + reach + 1.0).ceil() as i32;
        for py in span(center.1, reach.1) {
            for px in span(center.0, reach.0) {
                let cover = (inside(px as f32 + 0.5, py as f32 + 0.5) + 0.5).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let alpha = (f32::from(a) * cover) as u8;
                    super::editor::blend(
                        self.pixels,
                        self.width,
                        self.height,
                        (px, py, 1, 1),
                        [r, g, b, alpha],
                    );
                }
            }
        }
    }

    pub fn rounded(&mut self, bounds: (f32, f32, f32, f32), round: f32, color: [u8; 4]) {
        let (left, top, right, bottom) = bounds;
        let center = ((left + right) / 2.0, (top + bottom) / 2.0);
        let half = ((right - left) / 2.0, (bottom - top) / 2.0);
        let round = round.min(half.0).min(half.1);
        self.shade(center, half, color, |x, y| {
            -rounded_box(x - center.0, y - center.1, half, round)
        });
    }
}

impl Mark {
    pub fn task(&self) -> Option<Position> {
        matches!(self.drawn, Drawn::Task { .. }).then_some((self.line, self.start))
    }

    pub fn hit(&self, x: f32, y: f32) -> bool {
        let slack = 0.25 * self.size;
        (self.left - slack..=self.right + slack).contains(&x)
            && (self.top..=self.top + self.height).contains(&y)
    }

    pub fn draw(&self, target: &mut Target<'_>, color: [u8; 4]) {
        let pad = target.pad as f32;
        let (cx, cy) = (
            (self.left + self.right) / 2.0 + pad,
            self.baseline - 0.33 * self.size + pad,
        );
        match self.drawn {
            Drawn::Bullet => {
                let radius = 0.16 * self.size;
                target.shade((cx, cy), (radius, radius), color, |x, y| {
                    radius - (x - cx).hypot(y - cy)
                });
            }
            Drawn::Task { checked } => {
                let half = 0.37 * self.size;
                let stroke = (0.08 * self.size).max(1.0);
                let round = 0.25 * half;
                let reach = half + stroke;
                target.shade((cx, cy), (reach, reach), color, |x, y| {
                    stroke / 2.0 - rounded_box(x - cx, y - cy, (half, half), round).abs()
                });
                if checked {
                    let corner = (cx - 0.12 * half, cy + 0.42 * half);
                    let (start, end) =
                        ((cx - 0.5 * half, cy), (cx + 0.55 * half, cy - 0.45 * half));
                    target.shade((cx, cy), (half, half), color, |x, y| {
                        0.6 * stroke
                            - segment((x, y), start, corner).min(segment((x, y), corner, end))
                    });
                }
            }
        }
    }
}

pub struct Button {
    pub block: usize,
    center: (f32, f32),
    radius: f32,
}

impl Button {
    pub fn pinned(block: usize, right: f32, top: f32, bottom: f32, size: f32) -> Self {
        let (radius, gap) = (BUTTON_RADIUS * size, BUTTON_GAP * size);
        let y = (top.max(0.0) + gap + radius).min(bottom - gap - radius);
        Self {
            block,
            center: (right - gap - radius, y),
            radius,
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> bool {
        y >= 0.0 && (x - self.center.0).hypot(y - self.center.1) <= self.radius
    }

    pub fn draw(
        &self,
        target: &mut Target<'_>,
        state: Option<RunState>,
        (ink, panel): ([u8; 4], [u8; 4]),
        dim: bool,
    ) {
        let pad = target.pad as f32;
        let (cx, cy) = (self.center.0 + pad, self.center.1 + pad);
        let radius = self.radius;
        let [r, g, b, _] = match state {
            Some(RunState::Passed) => PASSED,
            Some(RunState::Failed) => FAILED,
            _ => ink,
        };
        let disc = |x: f32, y: f32| radius - (x - cx).hypot(y - cy);
        target.shade((cx, cy), (radius, radius), dimmed(panel, dim), disc);
        let tint = dimmed([r, g, b, (255.0 * BUTTON_DISC) as u8], dim);
        target.shade((cx, cy), (radius, radius), tint, disc);
        if state == Some(RunState::Armed) {
            let stroke = (0.12 * radius).max(1.0);
            let reach = radius + stroke;
            target.shade((cx, cy), (reach, reach), dimmed(FAILED, dim), |x, y| {
                stroke / 2.0 - ((x - cx).hypot(y - cy) - radius).abs()
            });
        }
        let symbol = dimmed([r, g, b, 255], dim);
        match state {
            Some(RunState::Running) => {
                let half = 0.32 * radius;
                target.shade((cx, cy), (half, half), symbol, |x, y| {
                    -rounded_box(x - cx, y - cy, (half, half), 0.2 * half)
                });
            }
            _ => {
                let corners = [
                    (cx - 0.3 * radius, cy - 0.42 * radius),
                    (cx + 0.46 * radius, cy),
                    (cx - 0.3 * radius, cy + 0.42 * radius),
                ];
                target.shade((cx, cy), (radius, radius), symbol, |x, y| {
                    triangle((x, y), corners)
                });
            }
        }
    }
}
