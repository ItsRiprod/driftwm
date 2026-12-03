use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::code;

pub type Id = u64;
pub type Point = [f64; 2];

pub const MAX_ITEMS: usize = 4096;
pub const MAX_POINTS: usize = 8192;
pub const MAX_EXTENT: f64 = 1.0e7;
pub const MAX_WIDTH: f64 = 64.0;
pub const MAX_TITLE: usize = 256;
pub const MAX_TEXT: usize = 4000;
pub const MAX_AROUND: usize = 64;
pub const MIN_SIZE: f64 = 4.0;
pub const SLOTS: u8 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn from_points(a: Point, b: Point) -> Self {
        Self {
            x: a[0].min(b[0]),
            y: a[1].min(b[1]),
            w: (a[0] - b[0]).abs(),
            h: (a[1] - b[1]).abs(),
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn inflate(&self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.x - dx,
            self.y - dy,
            self.w + 2.0 * dx,
            self.h + 2.0 * dy,
        )
    }

    pub fn translate(&self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn contains(&self, p: Point) -> bool {
        p[0] >= self.x && p[0] <= self.right() && p[1] >= self.y && p[1] <= self.bottom()
    }

    pub fn contains_rect(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.right() <= self.right()
            && other.y >= self.y
            && other.bottom() <= self.bottom()
    }

    pub fn union(&self, other: &Rect) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    pub fn corners(&self) -> [Point; 4] {
        [
            [self.x, self.y],
            [self.right(), self.y],
            [self.right(), self.bottom()],
            [self.x, self.bottom()],
        ]
    }

    fn in_range(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_EXTENT)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub fn with_alpha(self, alpha: f64) -> Self {
        let [r, g, b, a] = self.0;
        Self([
            r,
            g,
            b,
            (f64::from(a) * alpha.clamp(0.0, 1.0)).round() as u8,
        ])
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.0;
        if a == 255 {
            write!(f, "#{r:02x}{g:02x}{b:02x}")
        } else {
            write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

impl FromStr for Color {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || format!("'{text}' is not a color like #rrggbb or #rrggbbaa");
        let hex = text.strip_prefix('#').ok_or_else(error)?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.is_ascii() {
            return Err(error());
        }
        let mut channels = [255u8; 4];
        for (index, slot) in channels.iter_mut().enumerate().take(hex.len() / 2) {
            *slot = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).map_err(|_| error())?;
        }
        Ok(Self(channels))
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Below,
    Attached(u64),
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Point(Point),
    Window(u64),
    Item(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Straight,
    Elbow,
    Curve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heads {
    End,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteStyle {
    #[default]
    Plain,
    Sticky,
    Code,
}

impl<'de> Deserialize<'de> for NoteStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StyleVisitor;

        impl serde::de::Visitor<'_> for StyleVisitor {
            type Value = NoteStyle;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("plain, sticky or code")
            }

            fn visit_bool<E: serde::de::Error>(self, sticky: bool) -> Result<NoteStyle, E> {
                Ok(if sticky {
                    NoteStyle::Sticky
                } else {
                    NoteStyle::Plain
                })
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<NoteStyle, E> {
                match name {
                    "plain" => Ok(NoteStyle::Plain),
                    "sticky" => Ok(NoteStyle::Sticky),
                    "code" => Ok(NoteStyle::Code),
                    _ => Err(E::unknown_variant(name, &["plain", "sticky", "code"])),
                }
            }
        }

        deserializer.deserialize_any(StyleVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Rect {
        rect: Rect,
        #[serde(default)]
        fill: bool,
    },
    Ellipse {
        rect: Rect,
        #[serde(default)]
        fill: bool,
    },
    Underline {
        from: Point,
        to: Point,
    },
    Freehand {
        points: Vec<Point>,
    },
    Frame {
        rect: Rect,
        #[serde(default)]
        title: String,
        #[serde(default)]
        fill: bool,
        #[serde(default)]
        around: Vec<u64>,
        #[serde(default)]
        pad: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<u8>,
    },
    Connector {
        from: Anchor,
        to: Anchor,
        route: Route,
        heads: Heads,
        #[serde(default)]
        dashed: bool,
        #[serde(default)]
        label: String,
    },
    Note {
        at: Point,
        #[serde(default)]
        text: String,
        #[serde(default, alias = "sticky")]
        style: NoteStyle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lang: Option<String>,
    },
}

fn point_in_range(p: &Point) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= MAX_EXTENT)
}

impl Shape {
    pub fn kind(&self) -> &'static str {
        match self {
            Shape::Rect { .. } => "rect",
            Shape::Ellipse { .. } => "ellipse",
            Shape::Underline { .. } => "underline",
            Shape::Freehand { .. } => "freehand",
            Shape::Frame { .. } => "frame",
            Shape::Connector { .. } => "arrow",
            Shape::Note { .. } => "note",
        }
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Frame { rect, .. } => {
                *rect
            }
            Shape::Underline { from, to } => Rect::from_points(*from, *to),
            Shape::Freehand { points } => bounds_of(points),
            Shape::Note { at, .. } => Rect::from_points(*at, *at),
            Shape::Connector { from, to, .. } => {
                let points: Vec<Point> = [from, to]
                    .into_iter()
                    .filter_map(|anchor| match anchor {
                        Anchor::Point(p) => Some(*p),
                        Anchor::Window(_) | Anchor::Item(_) => None,
                    })
                    .collect();
                bounds_of(&points)
            }
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        match self {
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Frame { rect, .. } => {
                *rect = rect.translate(dx, dy);
            }
            Shape::Underline { from, to } => {
                *from = [from[0] + dx, from[1] + dy];
                *to = [to[0] + dx, to[1] + dy];
            }
            Shape::Freehand { points } => {
                for p in points {
                    *p = [p[0] + dx, p[1] + dy];
                }
            }
            Shape::Connector { from, to, .. } => {
                for anchor in [from, to] {
                    if let Anchor::Point(p) = anchor {
                        *p = [p[0] + dx, p[1] + dy];
                    }
                }
            }
            Shape::Note { at, .. } => *at = [at[0] + dx, at[1] + dy],
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Shape::Note { text, .. } => Some(text),
            Shape::Frame { title, .. } => Some(title),
            Shape::Connector { label, .. } => Some(label),
            Shape::Rect { .. }
            | Shape::Ellipse { .. }
            | Shape::Underline { .. }
            | Shape::Freehand { .. } => None,
        }
    }

    pub fn set_text(&mut self, value: String) -> bool {
        match self {
            Shape::Note {
                text,
                style: NoteStyle::Code,
                lang,
                ..
            } => match code::fence(&value) {
                Some(fenced) => {
                    *lang = fenced.lang.or(lang.take());
                    *text = fenced.body.to_string();
                }
                None => {
                    *lang = code::shebang(&value).or(lang.take());
                    *text = value;
                }
            },
            Shape::Note { text, .. } => *text = value,
            Shape::Frame { title, .. } => *title = value,
            Shape::Connector { label, .. } => *label = value,
            Shape::Rect { .. }
            | Shape::Ellipse { .. }
            | Shape::Underline { .. }
            | Shape::Freehand { .. } => return false,
        }
        true
    }

    pub fn lang(&self) -> Option<&str> {
        match self {
            Shape::Note { lang, .. } => lang.as_deref(),
            _ => None,
        }
    }

    pub fn set_lang(&mut self, value: String) -> bool {
        match self {
            Shape::Note {
                style: NoteStyle::Code,
                lang,
                ..
            } => {
                *lang = Some(value);
                true
            }
            _ => false,
        }
    }

    pub fn text_limit(&self) -> usize {
        match self {
            Shape::Note { .. } => MAX_TEXT,
            _ => MAX_TITLE,
        }
    }

    pub fn fill(&self) -> bool {
        match self {
            Shape::Rect { fill, .. } | Shape::Ellipse { fill, .. } | Shape::Frame { fill, .. } => {
                *fill
            }
            Shape::Underline { .. }
            | Shape::Freehand { .. }
            | Shape::Connector { .. }
            | Shape::Note { .. } => false,
        }
    }

    pub fn set_fill(&mut self, value: bool) -> bool {
        match self {
            Shape::Rect { fill, .. } | Shape::Ellipse { fill, .. } | Shape::Frame { fill, .. } => {
                *fill = value;
                true
            }
            Shape::Underline { .. }
            | Shape::Freehand { .. }
            | Shape::Connector { .. }
            | Shape::Note { .. } => false,
        }
    }

    pub fn slot(&self) -> Option<u8> {
        match self {
            Shape::Frame { slot, .. } => *slot,
            _ => None,
        }
    }

    pub fn set_slot(&mut self, value: Option<u8>) -> bool {
        match self {
            Shape::Frame { slot, .. } => {
                *slot = value;
                true
            }
            _ => false,
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } => validate_rect(rect),
            Shape::Underline { from, to } => {
                if point_in_range(from) && point_in_range(to) {
                    Ok(())
                } else {
                    Err("a point is out of range".into())
                }
            }
            Shape::Freehand { points } => {
                if points.is_empty() || points.len() > MAX_POINTS {
                    return Err(format!("a stroke has 1 to {MAX_POINTS} points"));
                }
                if !points.iter().all(point_in_range) {
                    return Err("a point is out of range".into());
                }
                Ok(())
            }
            Shape::Frame {
                rect,
                title,
                around,
                pad,
                slot,
                ..
            } => {
                if slot.is_some_and(|slot| !(1..=SLOTS).contains(&slot)) {
                    return Err(format!("a space number is 1 to {SLOTS}"));
                }
                if around.is_empty() {
                    validate_rect(rect)?;
                } else if !rect.in_range() {
                    return Err("the rectangle is out of range".into());
                }
                if title.chars().count() > MAX_TITLE {
                    return Err(format!("a title is at most {MAX_TITLE} characters"));
                }
                if around.len() > MAX_AROUND {
                    return Err(format!("a frame fits at most {MAX_AROUND} windows"));
                }
                if !pad.is_finite() || !(0.0..=1000.0).contains(pad) {
                    return Err("the frame padding must be 0 to 1000".into());
                }
                Ok(())
            }
            Shape::Connector {
                from, to, label, ..
            } => {
                for anchor in [from, to] {
                    if let Anchor::Point(p) = anchor
                        && !point_in_range(p)
                    {
                        return Err("a point is out of range".into());
                    }
                }
                if from == to && !matches!(from, Anchor::Point(_)) {
                    return Err("an arrow cannot start and end on the same thing".into());
                }
                if label.chars().count() > MAX_TITLE {
                    return Err(format!("a label is at most {MAX_TITLE} characters"));
                }
                Ok(())
            }
            Shape::Note {
                at,
                text,
                style,
                lang,
            } => {
                if !point_in_range(at) {
                    return Err("a point is out of range".into());
                }
                if text.chars().count() > MAX_TEXT {
                    return Err(format!("a note is at most {MAX_TEXT} characters"));
                }
                match (style, lang) {
                    (_, None) => Ok(()),
                    (NoteStyle::Code, Some(lang)) => code::check_lang(lang),
                    (NoteStyle::Plain | NoteStyle::Sticky, Some(_)) => {
                        Err("only a code block has a language".into())
                    }
                }
            }
        }
    }
}

pub fn bounds_of(points: &[Point]) -> Rect {
    let first = points.first().copied().unwrap_or([0.0, 0.0]);
    points
        .iter()
        .fold(Rect::from_points(first, first), |bounds, p| {
            bounds.union(&Rect::from_points(*p, *p))
        })
}

fn validate_rect(rect: &Rect) -> Result<(), String> {
    if !rect.in_range() {
        return Err("the rectangle is out of range".into());
    }
    if rect.w < MIN_SIZE || rect.h < MIN_SIZE {
        return Err(format!(
            "the rectangle must be at least {MIN_SIZE} px on each side"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub color: Color,
    pub width: f64,
    pub font_size: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: Id,
    pub layer: Layer,
    pub shape: Shape,
    pub style: Style,
}

impl Item {
    pub fn validate(&self) -> Result<(), String> {
        let fail = |reason: String| format!("item {}: {reason}", self.id);
        self.shape.validate().map_err(fail)?;
        if let Shape::Connector { from, to, .. } = &self.shape {
            if matches!(self.layer, Layer::Attached(_)) {
                return Err(fail(
                    "an arrow is below or above windows, not attached".into(),
                ));
            }
            if [from, to].contains(&&Anchor::Item(self.id)) {
                return Err(fail("an arrow cannot be anchored to itself".into()));
            }
        }
        if !self.style.width.is_finite() || !(0.5..=MAX_WIDTH).contains(&self.style.width) {
            return Err(fail(format!("the width must be 0.5 to {MAX_WIDTH}")));
        }
        if !self.style.font_size.is_finite() || !(6.0..=200.0).contains(&self.style.font_size) {
            return Err(fail("the font size must be 6 to 200".into()));
        }
        Ok(())
    }
}

pub fn validate_items(items: &[Item]) -> Result<(), String> {
    if items.len() > MAX_ITEMS {
        return Err(format!("at most {MAX_ITEMS} items"));
    }
    let mut ids: Vec<Id> = items.iter().map(|item| item.id).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("two items share an id".into());
    }
    items.iter().try_for_each(Item::validate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip_as_hex() {
        assert_eq!("#ff9f0a".parse::<Color>(), Ok(Color([255, 159, 10, 255])));
        assert_eq!("#0a84ff80".parse::<Color>(), Ok(Color([10, 132, 255, 128])));
        assert_eq!(Color([10, 132, 255, 128]).to_string(), "#0a84ff80");
        assert_eq!(Color([255, 255, 255, 255]).to_string(), "#ffffff");
        assert!("ff9f0a".parse::<Color>().is_err());
        assert!("#ff9f0".parse::<Color>().is_err());
        assert!("#gggggg".parse::<Color>().is_err());
        assert!("#ééé".parse::<Color>().is_err());
    }

    #[test]
    fn layers_use_short_wire_forms() {
        assert_eq!(serde_json::to_string(&Layer::Below).unwrap(), "\"below\"");
        assert_eq!(
            serde_json::to_string(&Layer::Attached(7)).unwrap(),
            "{\"attached\":7}"
        );
    }

    fn item(shape: Shape) -> Item {
        Item {
            id: 1,
            layer: Layer::Below,
            shape,
            style: Style {
                color: Color([255, 255, 255, 255]),
                width: 3.0,
                font_size: 16.0,
            },
        }
    }

    #[test]
    fn validation_refuses_what_could_hurt_the_compositor() {
        let ok = item(Shape::Rect {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            fill: false,
        });
        assert!(ok.validate().is_ok());
        let infinite = item(Shape::Rect {
            rect: Rect::new(0.0, 0.0, f64::INFINITY, 10.0),
            fill: false,
        });
        assert!(infinite.validate().is_err());
        let nan = item(Shape::Underline {
            from: [f64::NAN, 0.0],
            to: [1.0, 1.0],
        });
        assert!(nan.validate().is_err());
        let empty = item(Shape::Freehand { points: vec![] });
        assert!(empty.validate().is_err());
        let mut wide = ok.clone();
        wide.style.width = 500.0;
        assert!(wide.validate().is_err());
        assert!(validate_items(&[ok.clone(), ok]).is_err());
    }

    #[test]
    fn a_frame_carries_a_space_number_only_when_it_has_one() {
        let old =
            "{\"frame\":{\"rect\":{\"x\":0.0,\"y\":0.0,\"w\":50.0,\"h\":40.0},\"title\":\"Docs\"}}";
        let mut frame: Shape = serde_json::from_str(old).unwrap();
        assert_eq!(
            frame.slot(),
            None,
            "a frame written before spaces loads unnumbered"
        );
        assert!(!serde_json::to_string(&frame).unwrap().contains("slot"));
        assert!(frame.set_slot(Some(4)));
        assert!(
            serde_json::to_string(&frame)
                .unwrap()
                .contains("\"slot\":4")
        );
        assert!(item(frame.clone()).validate().is_ok());
        for bad in [0, 10] {
            frame.set_slot(Some(bad));
            assert!(item(frame.clone()).validate().is_err(), "{bad}");
        }
        let mut note = Shape::Note {
            at: [0.0, 0.0],
            text: String::new(),
            style: NoteStyle::Plain,
            lang: None,
        };
        assert!(!note.set_slot(Some(1)), "only a frame is a space");
    }

    #[test]
    fn a_note_written_with_the_sticky_flag_loads_with_its_style() {
        let old = "{\"note\":{\"at\":[1.0,2.0],\"text\":\"Start\",\"sticky\":true}}";
        let note: Shape = serde_json::from_str(old).unwrap();
        assert_eq!(
            note,
            Shape::Note {
                at: [1.0, 2.0],
                text: "Start".into(),
                style: NoteStyle::Sticky,
                lang: None,
            }
        );
        assert_eq!(
            serde_json::to_string(&note).unwrap(),
            "{\"note\":{\"at\":[1.0,2.0],\"text\":\"Start\",\"style\":\"sticky\"}}"
        );
        let plain: Shape =
            serde_json::from_str("{\"note\":{\"at\":[0.0,0.0],\"sticky\":false}}").unwrap();
        assert!(matches!(
            plain,
            Shape::Note {
                style: NoteStyle::Plain,
                ..
            }
        ));
        assert!(
            serde_json::from_str::<Shape>("{\"note\":{\"at\":[0.0,0.0],\"style\":\"card\"}}")
                .is_err()
        );
    }

    fn code(text: &str, lang: Option<&str>) -> Shape {
        Shape::Note {
            at: [0.0, 0.0],
            text: text.into(),
            style: NoteStyle::Code,
            lang: lang.map(str::to_string),
        }
    }

    #[test]
    fn typing_into_a_code_block_takes_its_language_from_a_fence_or_a_shebang() {
        let mut block = code("", Some("go"));
        block.set_text("```Python\nprint(1)".into());
        assert_eq!(block, code("print(1)", Some("python")));
        block.set_text("#!/bin/bash\necho".into());
        assert_eq!(block, code("#!/bin/bash\necho", Some("bash")));
        block.set_text("```\nkeep".into());
        assert_eq!(
            block,
            code("keep", Some("bash")),
            "a bare fence keeps the language"
        );
        block.set_text("plain".into());
        assert_eq!(block, code("plain", Some("bash")));
        let mut note = Shape::Note {
            at: [0.0, 0.0],
            text: String::new(),
            style: NoteStyle::Plain,
            lang: None,
        };
        note.set_text("```rust\nx".into());
        assert_eq!(
            note.text(),
            Some("```rust\nx"),
            "a plain note keeps its fence"
        );
        assert!(!note.set_lang("rust".into()));
    }

    #[test]
    fn only_a_code_block_carries_a_valid_language() {
        assert!(item(code("x", Some("c++"))).validate().is_ok());
        assert!(item(code("x", Some("two words"))).validate().is_err());
        let sticky = Shape::Note {
            at: [0.0, 0.0],
            text: String::new(),
            style: NoteStyle::Sticky,
            lang: Some("rust".into()),
        };
        assert!(item(sticky).validate().is_err());
    }

    #[test]
    fn bounds_and_translate_agree() {
        let mut stroke = Shape::Freehand {
            points: vec![[0.0, 5.0], [10.0, -5.0], [4.0, 20.0]],
        };
        assert_eq!(stroke.bounds(), Rect::new(0.0, -5.0, 10.0, 25.0));
        stroke.translate(100.0, 10.0);
        assert_eq!(stroke.bounds(), Rect::new(100.0, 5.0, 10.0, 25.0));
    }

    #[test]
    fn a_rect_contains_another_only_when_it_lies_fully_inside() {
        let outer = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert!(outer.contains_rect(&Rect::new(10.0, 10.0, 20.0, 20.0)));
        assert!(
            outer.contains_rect(&outer),
            "touching edges count as inside"
        );
        assert!(!outer.contains_rect(&Rect::new(90.0, 10.0, 20.0, 20.0)));
        assert!(!outer.contains_rect(&Rect::new(10.0, -1.0, 20.0, 20.0)));
        assert!(!Rect::new(10.0, 10.0, 5.0, 5.0).contains_rect(&outer));
    }
}
