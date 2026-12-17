// SPDX-License-Identifier: GPL-3.0-only
//! RISC OS Draw files (filetype &AFF): parsing and writing.
//!
//! All numbers are little-endian 32-bit words. Coordinates are draw units,
//! 1/640 of a point (46080 per inch), with y pointing up. Objects this
//! module does not interpret (sprites, text areas, JPEGs, options, other
//! programs' extensions) are kept byte for byte, so files survive a
//! load/save round trip.

use std::fmt;

/// The RISC OS filetype of Draw files, DrawFile.
pub const FILETYPE: u16 = 0xAFF;

/// Draw units per inch.
pub const UNITS_PER_INCH: i32 = 46080;

const MAGIC: &[u8; 4] = b"Draw";
const HEADER_LEN: usize = 40;
const OBJECT_HEADER_LEN: usize = 24;

const FONT_TABLE: u32 = 0;
const TEXT: u32 = 1;
const PATH: u32 = 2;
const GROUP: u32 = 6;
const TAGGED: u32 = 7;
const TRANSFORMED_TEXT: u32 = 12;

/// A point in draw units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Point { x, y }
    }
}

/// A bounding box in draw units, `x0,y0` bottom left, exclusive top right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bbox {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Bbox {
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Bbox { x0, y0, x1, y1 }
    }

    /// The smallest box holding both.
    pub fn union(self, other: Bbox) -> Bbox {
        Bbox::new(
            self.x0.min(other.x0),
            self.y0.min(other.y0),
            self.x1.max(other.x1),
            self.y1.max(other.y1),
        )
    }

    /// Whether `p` lies inside.
    pub fn contains(&self, p: Point) -> bool {
        (self.x0..=self.x1).contains(&p.x) && (self.y0..=self.y1).contains(&p.y)
    }

    /// Whether the boxes overlap.
    pub fn intersects(&self, other: &Bbox) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    /// Moved by `dx, dy`.
    pub fn offset(self, dx: i32, dy: i32) -> Bbox {
        Bbox::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
}

/// A Draw colour word `0xBBGGRR00`; [`Colour::NONE`] is transparent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub u32);

impl Colour {
    pub const NONE: Colour = Colour(0xFFFF_FFFF);
    pub const BLACK: Colour = Colour(0);
    pub const WHITE: Colour = Colour(0xFFFF_FF00);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Colour {
        Colour((b as u32) << 24 | (g as u32) << 16 | (r as u32) << 8)
    }

    /// Red, green and blue, or `None` when transparent.
    pub fn components(self) -> Option<(u8, u8, u8)> {
        if self == Colour::NONE {
            return None;
        }
        let [_, r, g, b] = self.0.to_le_bytes();
        Some((r, g, b))
    }
}

/// One element of a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Move(Point),
    Line(Point),
    /// A Bézier curve: two control points and the end point.
    Curve(Point, Point, Point),
    Close,
}

impl Element {
    const END: u32 = 0;
    const MOVE: u32 = 2;
    const CLOSE: u32 = 5;
    const CURVE: u32 = 6;
    const LINE: u32 = 8;

    /// The points of the element.
    pub fn points(&self) -> Vec<Point> {
        match *self {
            Element::Move(p) | Element::Line(p) => vec![p],
            Element::Curve(a, b, c) => vec![a, b, c],
            Element::Close => Vec::new(),
        }
    }

    /// The element with every point mapped by `f`.
    pub fn map(self, f: impl Fn(Point) -> Point) -> Element {
        match self {
            Element::Move(p) => Element::Move(f(p)),
            Element::Line(p) => Element::Line(f(p)),
            Element::Curve(a, b, c) => Element::Curve(f(a), f(b), f(c)),
            Element::Close => Element::Close,
        }
    }
}

/// How lines join, see [`Path::join`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Mitred,
    Round,
    Bevelled,
}

/// How lines end, see [`Path::start_cap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
    Triangle,
}

/// A dash pattern: lengths of dash and gap alternately, from `offset`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dash {
    pub offset: u32,
    pub pattern: Vec<u32>,
}

/// A path object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    /// The object type word above its low byte: the DrawPlus layer in
    /// bits 0 to 4, other programs' flags above.
    pub high: u32,
    pub bbox: Bbox,
    pub fill: Colour,
    pub outline: Colour,
    /// Line width in draw units; 0 is the thinnest line the device draws.
    pub width: u32,
    /// The style word without the dash flag (that is `dash`); use the
    /// accessors.
    pub style: u32,
    pub dash: Option<Dash>,
    pub elements: Vec<Element>,
}

impl Path {
    const DASHED: u32 = 1 << 7;
    const EVEN_ODD: u32 = 1 << 6;

    /// How segments join.
    pub fn join(&self) -> Join {
        match self.style & 3 {
            0 => Join::Mitred,
            1 => Join::Round,
            _ => Join::Bevelled,
        }
    }

    /// The cap at the end of open sub-paths.
    pub fn end_cap(&self) -> Cap {
        cap(self.style >> 2)
    }

    /// The cap at the start of open sub-paths.
    pub fn start_cap(&self) -> Cap {
        cap(self.style >> 4)
    }

    /// Whether filling uses the even-odd rule rather than non-zero.
    pub fn even_odd(&self) -> bool {
        self.style & Self::EVEN_ODD != 0
    }

    /// Triangle cap width and length, in sixteenths of the line width.
    pub fn triangle(&self) -> (u8, u8) {
        ((self.style >> 16) as u8, (self.style >> 24) as u8)
    }

    /// Style word for the given settings; triangle size 1 by 1 widths.
    pub fn style_word(join: Join, start: Cap, end: Cap, even_odd: bool) -> u32 {
        let cap = |c: Cap| c as u32;
        let rule = if even_odd { Self::EVEN_ODD } else { 0 };
        join as u32 | cap(end) << 2 | cap(start) << 4 | rule | 0x1010 << 16
    }
}

fn cap(bits: u32) -> Cap {
    match bits & 3 {
        0 => Cap::Butt,
        1 => Cap::Round,
        2 => Cap::Square,
        _ => Cap::Triangle,
    }
}

/// An affine transformation: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`,
/// with `a..d` in 16.16 fixed point and `e, f` in draw units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform(pub [i32; 6]);

impl Transform {
    pub const IDENTITY: Transform = Transform([0x10000, 0, 0, 0x10000, 0, 0]);
}

/// A text object, possibly transformed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The object type word above its low byte: the DrawPlus layer in
    /// bits 0 to 4, other programs' flags above.
    pub high: u32,
    pub bbox: Bbox,
    /// Present for transformed text objects (type 12).
    pub transform: Option<Transform>,
    /// Font flags of transformed text: bit 0 kern, bit 1 right to left.
    pub font_flags: u32,
    pub colour: Colour,
    /// Background colour hint for anti-aliasing.
    pub background: Colour,
    /// Text style word; the low byte is the font number, 0 is the
    /// system font.
    pub style: u32,
    /// Font size in draw units (1/640 pt), width and height.
    pub size: (u32, u32),
    /// Start of the baseline.
    pub origin: Point,
    /// Latin-1 text without the terminating NUL.
    pub text: Vec<u8>,
}

impl Text {
    /// Font number in the drawing's font table.
    pub fn font(&self) -> u8 {
        self.style as u8
    }

    /// The text as a string (Latin-1).
    pub fn string(&self) -> String {
        self.text.iter().map(|&b| char::from(b)).collect()
    }
}

/// A group of objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The object type word above its low byte: the DrawPlus layer in
    /// bits 0 to 4, other programs' flags above.
    pub high: u32,
    pub bbox: Bbox,
    /// Twelve bytes, space padded.
    pub name: [u8; 12],
    pub objects: Vec<Object>,
}

/// An object with a tag word and extra data from another program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tagged {
    /// The object type word above its low byte: the DrawPlus layer in
    /// bits 0 to 4, other programs' flags above.
    pub high: u32,
    pub bbox: Bbox,
    pub tag: u32,
    pub object: Box<Object>,
    pub extra: Vec<u8>,
}

/// An object kept as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opaque {
    /// The object type word above its low byte: the DrawPlus layer in
    /// bits 0 to 4, other programs' flags above.
    pub high: u32,
    pub kind: u32,
    pub bbox: Bbox,
    /// Everything after the object header.
    pub data: Vec<u8>,
}

/// Font number and name pairs, e.g. `1 Homerton.Medium`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontTable(pub Vec<(u8, String)>);

impl FontTable {
    /// The name of font `number`.
    pub fn name(&self, number: u8) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, name)| name.as_str())
    }

    /// The number of font `name`, adding it when missing.
    pub fn number(&mut self, name: &str) -> u8 {
        if let Some((n, _)) = self.0.iter().find(|(_, f)| f == name) {
            return *n;
        }
        let n = self
            .0
            .iter()
            .map(|(n, _)| *n)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.0.push((n, name.into()));
        n
    }
}

/// Any Draw object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    FontTable(FontTable),
    Text(Text),
    Path(Path),
    Group(Group),
    Tagged(Tagged),
    Opaque(Opaque),
}

impl Object {
    /// The object type word above its low byte, 0 for the font table.
    pub fn high(&self) -> u32 {
        match self {
            Object::FontTable(_) => 0,
            Object::Text(t) => t.high,
            Object::Path(p) => p.high,
            Object::Group(g) => g.high,
            Object::Tagged(t) => t.high,
            Object::Opaque(o) => o.high,
        }
    }

    /// Sets the object type word above its low byte.
    pub fn set_high(&mut self, high: u32) {
        match self {
            Object::FontTable(_) => {}
            Object::Text(t) => t.high = high,
            Object::Path(p) => p.high = high,
            Object::Group(g) => g.high = high,
            Object::Tagged(t) => t.high = high,
            Object::Opaque(o) => o.high = high,
        }
    }

    /// The DrawPlus layer, 0 to 31.
    pub fn layer(&self) -> u8 {
        (self.high() & 0x1F) as u8
    }

    /// Moves the object to DrawPlus layer `layer` (0 to 31).
    pub fn set_layer(&mut self, layer: u8) {
        self.set_high(self.high() & !0x1F | u32::from(layer & 0x1F));
    }

    /// The bounding box; `None` for the font table.
    pub fn bbox(&self) -> Option<Bbox> {
        match self {
            Object::FontTable(_) => None,
            Object::Text(t) => Some(t.bbox),
            Object::Path(p) => Some(p.bbox),
            Object::Group(g) => Some(g.bbox),
            Object::Tagged(t) => Some(t.bbox),
            Object::Opaque(o) => Some(o.bbox),
        }
    }
}

/// The options object (type 11): paper, grid and zoom as last saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// A0 to A5 as 0 to 5.
    pub paper: u8,
    pub landscape: bool,
    /// Paper limit flags other than landscape, kept as read.
    pub limits: u32,
    /// Grid spacing in `grid_cm` units (centimetres or inches).
    pub grid_spacing: f64,
    pub grid_divisions: u32,
    pub grid_isometric: bool,
    pub grid_auto_adjust: bool,
    pub grid_shown: bool,
    pub grid_locked: bool,
    pub grid_cm: bool,
    pub zoom: (u32, u32),
    pub zoom_locked: bool,
    pub toolbox: bool,
    /// Entry mode bits: which tool was chosen.
    pub entry_mode: u32,
    pub undo_size: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            paper: 4,
            landscape: false,
            limits: 0,
            grid_spacing: 1.0,
            grid_divisions: 2,
            grid_isometric: false,
            grid_auto_adjust: false,
            grid_shown: false,
            grid_locked: false,
            grid_cm: true,
            zoom: (1, 1),
            zoom_locked: false,
            toolbox: true,
            entry_mode: 0x80,
            undo_size: 5000,
        }
    }
}

impl Options {
    pub const KIND: u32 = 11;
    const LANDSCAPE: u32 = 0x10;
    const BODY_LEN: usize = 64;

    /// Reads an options object's data (after the object header).
    pub fn parse(data: &[u8]) -> Option<Options> {
        if data.len() < Self::BODY_LEN {
            return None;
        }
        let w = |i: usize| {
            u32::from_le_bytes([
                data[4 * i],
                data[4 * i + 1],
                data[4 * i + 2],
                data[4 * i + 3],
            ])
        };
        let limits = w(1);
        Some(Options {
            paper: ((w(0) >> 8).saturating_sub(1)).min(5) as u8,
            landscape: limits & Self::LANDSCAPE != 0,
            limits: limits & !Self::LANDSCAPE,
            grid_spacing: f64::from_bits(u64::from(w(2)) << 32 | u64::from(w(3))),
            grid_divisions: w(4),
            grid_isometric: w(5) != 0,
            grid_auto_adjust: w(6) != 0,
            grid_shown: w(7) != 0,
            grid_locked: w(8) != 0,
            grid_cm: w(9) != 0,
            zoom: (w(10).clamp(1, 8), w(11).clamp(1, 8)),
            zoom_locked: w(12) != 0,
            toolbox: w(13) != 0,
            entry_mode: w(14),
            undo_size: w(15),
        })
    }

    /// The data of an options object; doubles are stored high word first.
    pub fn to_bytes(&self) -> Vec<u8> {
        let bits = self.grid_spacing.to_bits();
        let landscape = if self.landscape { Self::LANDSCAPE } else { 0 };
        let words = [
            (u32::from(self.paper) + 1) << 8,
            self.limits | landscape,
            (bits >> 32) as u32,
            bits as u32,
            self.grid_divisions,
            u32::from(self.grid_isometric),
            u32::from(self.grid_auto_adjust),
            u32::from(self.grid_shown),
            u32::from(self.grid_locked),
            u32::from(self.grid_cm),
            self.zoom.0,
            self.zoom.1,
            u32::from(self.zoom_locked),
            u32::from(self.toolbox),
            self.entry_mode,
            self.undo_size,
        ];
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// A whole Draw file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawing {
    pub version: (u32, u32),
    /// Twelve bytes, space padded.
    pub creator: [u8; 12],
    pub bbox: Bbox,
    pub objects: Vec<Object>,
}

impl Default for Drawing {
    fn default() -> Self {
        Drawing {
            version: (201, 0),
            creator: *b"DrawPlus    ",
            bbox: Bbox::default(),
            objects: Vec::new(),
        }
    }
}

impl Drawing {
    /// The options object, if the file has one.
    pub fn options(&self) -> Option<Options> {
        self.objects.iter().find_map(|o| match o {
            Object::Opaque(o) if o.kind == Options::KIND => Options::parse(&o.data),
            _ => None,
        })
    }

    /// Replaces the options object, adding one after the font table if
    /// there is none; returns where it was added.
    pub fn set_options(&mut self, options: &Options) -> Option<usize> {
        let data = options.to_bytes();
        let existing = self.objects.iter_mut().find_map(|o| match o {
            Object::Opaque(o) if o.kind == Options::KIND => Some(o),
            _ => None,
        });
        match existing {
            Some(o) => {
                o.data = data;
                None
            }
            None => {
                let at = usize::from(matches!(self.objects.first(), Some(Object::FontTable(_))));
                self.objects.insert(
                    at,
                    Object::Opaque(Opaque {
                        high: 0,
                        kind: Options::KIND,
                        bbox: Bbox::default(),
                        data,
                    }),
                );
                Some(at)
            }
        }
    }

    /// The first font table, which names the fonts text objects use.
    pub fn fonts(&self) -> Option<&FontTable> {
        self.objects.iter().find_map(|o| match o {
            Object::FontTable(t) => Some(t),
            _ => None,
        })
    }
}

/// Why a Draw file could not be read.
#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub offset: usize,
    pub msg: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Draw file, offset &{:X}: {}", self.offset, self.msg)
    }
}

impl std::error::Error for Error {}

/// Reads a Draw file.
pub fn parse(bytes: &[u8]) -> Result<Drawing, Error> {
    let r = Reader { bytes };
    if bytes.get(..4) != Some(MAGIC.as_slice()) {
        return Err(r.error(0, "not a Draw file"));
    }
    let version = (r.word(4)?, r.word(8)?);
    let creator = r.array12(12)?;
    let bbox = r.bbox(24)?;
    let objects = r.objects(HEADER_LEN, bytes.len())?;
    Ok(Drawing {
        version,
        creator,
        bbox,
        objects,
    })
}

/// Reads one object, e.g. the one inside a library object.
pub fn parse_object(bytes: &[u8]) -> Result<Object, Error> {
    Reader { bytes }
        .object(0, bytes.len())
        .map(|(object, _)| object)
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn error(&self, offset: usize, msg: impl Into<String>) -> Error {
        Error {
            offset,
            msg: msg.into(),
        }
    }

    fn slice(&self, at: usize, len: usize) -> Result<&[u8], Error> {
        self.bytes
            .get(at..at + len)
            .ok_or_else(|| self.error(at, "file ends early"))
    }

    fn word(&self, at: usize) -> Result<u32, Error> {
        let b = self.slice(at, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn int(&self, at: usize) -> Result<i32, Error> {
        self.word(at).map(|w| w as i32)
    }

    fn point(&self, at: usize) -> Result<Point, Error> {
        Ok(Point::new(self.int(at)?, self.int(at + 4)?))
    }

    fn bbox(&self, at: usize) -> Result<Bbox, Error> {
        Ok(Bbox::new(
            self.int(at)?,
            self.int(at + 4)?,
            self.int(at + 8)?,
            self.int(at + 12)?,
        ))
    }

    fn array12(&self, at: usize) -> Result<[u8; 12], Error> {
        let mut a = [0; 12];
        a.copy_from_slice(self.slice(at, 12)?);
        Ok(a)
    }

    fn objects(&self, mut at: usize, end: usize) -> Result<Vec<Object>, Error> {
        let mut objects = Vec::new();
        while at < end {
            let (object, size) = self.object(at, end)?;
            objects.push(object);
            at += size;
        }
        Ok(objects)
    }

    fn object(&self, at: usize, end: usize) -> Result<(Object, usize), Error> {
        let word = self.word(at)?;
        let kind = word & 0xFF;
        let size = self.word(at + 4)? as usize;
        let min = if kind == FONT_TABLE {
            8
        } else {
            OBJECT_HEADER_LEN
        };
        if size < min || !size.is_multiple_of(4) || at + size > end {
            return Err(self.error(at, format!("object of type {kind} has bad size {size}")));
        }
        let body = at + min..at + size;
        let object = match kind {
            FONT_TABLE => Object::FontTable(self.font_table(body)?),
            TEXT => Object::Text(self.text(at, body, false)?),
            TRANSFORMED_TEXT => Object::Text(self.text(at, body, true)?),
            PATH => Object::Path(self.path(at, body)?),
            GROUP => Object::Group(Group {
                high: 0,
                bbox: self.bbox(at + 8)?,
                name: self.array12(body.start)?,
                objects: self.objects(body.start + 12, body.end)?,
            }),
            TAGGED => Object::Tagged(self.tagged(at, body)?),
            _ => Object::Opaque(Opaque {
                high: 0,
                kind,
                bbox: self.bbox(at + 8)?,
                data: self.bytes[body].to_vec(),
            }),
        };
        let mut object = object;
        object.set_high(word >> 8);
        Ok((object, size))
    }

    fn font_table(&self, body: std::ops::Range<usize>) -> Result<FontTable, Error> {
        let mut fonts = Vec::new();
        let mut at = body.start;
        while at < body.end && self.bytes[at] != 0 {
            let number = self.bytes[at];
            let name = self.string(at + 1, body.end)?;
            at += 1 + name.len() + 1;
            fonts.push((number, name.iter().map(|&b| char::from(b)).collect()));
        }
        Ok(FontTable(fonts))
    }

    fn string(&self, at: usize, end: usize) -> Result<&[u8], Error> {
        let rest = self.bytes.get(at..end).unwrap_or_default();
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| self.error(at, "string without terminator"))?;
        Ok(&rest[..len])
    }

    fn text(
        &self,
        at: usize,
        body: std::ops::Range<usize>,
        transformed: bool,
    ) -> Result<Text, Error> {
        let mut p = body.start;
        let mut transform = None;
        let mut font_flags = 0;
        if transformed {
            let mut m = [0; 6];
            for (i, v) in m.iter_mut().enumerate() {
                *v = self.int(p + 4 * i)?;
            }
            transform = Some(Transform(m));
            font_flags = self.word(p + 24)?;
            p += 28;
        }
        Ok(Text {
            high: 0,
            bbox: self.bbox(at + 8)?,
            transform,
            font_flags,
            colour: Colour(self.word(p)?),
            background: Colour(self.word(p + 4)?),
            style: self.word(p + 8)?,
            size: (self.word(p + 12)?, self.word(p + 16)?),
            origin: self.point(p + 20)?,
            text: self.string(p + 28, body.end)?.to_vec(),
        })
    }

    fn path(&self, at: usize, body: std::ops::Range<usize>) -> Result<Path, Error> {
        let style = self.word(body.start + 12)?;
        let mut p = body.start + 16;
        let mut dash = None;
        if style & Path::DASHED != 0 {
            let offset = self.word(p)?;
            let count = self.word(p + 4)? as usize;
            if count > (body.end - p) / 4 {
                return Err(self.error(p, "dash pattern too long"));
            }
            let pattern = (0..count)
                .map(|i| self.word(p + 8 + 4 * i))
                .collect::<Result<_, _>>()?;
            dash = Some(Dash { offset, pattern });
            p += 8 + 4 * count;
        }
        Ok(Path {
            high: 0,
            bbox: self.bbox(at + 8)?,
            fill: Colour(self.word(body.start)?),
            outline: Colour(self.word(body.start + 4)?),
            width: self.word(body.start + 8)?,
            style: style & !Path::DASHED,
            dash,
            elements: self.elements(p, body.end)?,
        })
    }

    fn elements(&self, mut p: usize, end: usize) -> Result<Vec<Element>, Error> {
        let mut elements = Vec::new();
        while p < end {
            let tag = self.word(p)? & 0xFF;
            let element = match tag {
                Element::END => break,
                Element::MOVE => Element::Move(self.point(p + 4)?),
                Element::LINE => Element::Line(self.point(p + 4)?),
                Element::CURVE => {
                    Element::Curve(self.point(p + 4)?, self.point(p + 12)?, self.point(p + 20)?)
                }
                Element::CLOSE => Element::Close,
                _ => return Err(self.error(p, format!("unknown path element {tag}"))),
            };
            p += 4 + 8 * element.points().len();
            elements.push(element);
        }
        Ok(elements)
    }

    fn tagged(&self, at: usize, body: std::ops::Range<usize>) -> Result<Tagged, Error> {
        let tag = self.word(body.start)?;
        let (object, size) = self.object(body.start + 4, body.end)?;
        Ok(Tagged {
            high: 0,
            bbox: self.bbox(at + 8)?,
            tag,
            object: Box::new(object),
            extra: self.bytes[body.start + 4 + size..body.end].to_vec(),
        })
    }
}

/// Writes a Draw file.
pub fn write(drawing: &Drawing) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes.extend_from_slice(MAGIC);
    w.word(drawing.version.0);
    w.word(drawing.version.1);
    w.bytes.extend_from_slice(&drawing.creator);
    w.bbox(drawing.bbox);
    drawing.objects.iter().for_each(|o| w.object(o));
    w.bytes
}

/// One object as stored in a file.
pub fn object_bytes(object: &Object) -> Vec<u8> {
    let mut w = Writer::default();
    w.object(object);
    w.bytes
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn word(&mut self, w: u32) {
        self.bytes.extend_from_slice(&w.to_le_bytes());
    }

    fn int(&mut self, i: i32) {
        self.bytes.extend_from_slice(&i.to_le_bytes());
    }

    fn point(&mut self, p: Point) {
        self.int(p.x);
        self.int(p.y);
    }

    fn bbox(&mut self, b: Bbox) {
        [b.x0, b.y0, b.x1, b.y1]
            .into_iter()
            .for_each(|i| self.int(i));
    }

    fn string(&mut self, s: &[u8]) {
        self.bytes.extend_from_slice(s);
        self.bytes.push(0);
    }

    fn pad(&mut self) {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
    }

    /// Writes an object header, then the body, then patches the size.
    fn framed(&mut self, kind: u32, bbox: Option<Bbox>, body: impl FnOnce(&mut Self)) {
        let start = self.bytes.len();
        self.word(kind);
        self.word(0);
        if let Some(b) = bbox {
            self.bbox(b);
        }
        body(self);
        self.pad();
        let size = u32::try_from(self.bytes.len() - start).expect("object below 4 GB");
        self.bytes[start + 4..start + 8].copy_from_slice(&size.to_le_bytes());
    }

    fn object(&mut self, object: &Object) {
        match object {
            Object::FontTable(t) => self.framed(FONT_TABLE, None, |w| {
                for (number, name) in &t.0 {
                    w.bytes.push(*number);
                    let latin1: Vec<u8> = name.chars().map(|c| c as u32 as u8).collect();
                    w.string(&latin1);
                }
            }),
            Object::Text(t) => {
                let kind = if t.transform.is_some() {
                    TRANSFORMED_TEXT
                } else {
                    TEXT
                };
                self.framed(kind | t.high << 8, Some(t.bbox), |w| w.text(t));
            }
            Object::Path(p) => self.framed(PATH | p.high << 8, Some(p.bbox), |w| w.path(p)),
            Object::Group(g) => self.framed(GROUP | g.high << 8, Some(g.bbox), |w| {
                w.bytes.extend_from_slice(&g.name);
                g.objects.iter().for_each(|o| w.object(o));
            }),
            Object::Tagged(t) => self.framed(TAGGED | t.high << 8, Some(t.bbox), |w| {
                w.word(t.tag);
                w.object(&t.object);
                w.bytes.extend_from_slice(&t.extra);
            }),
            Object::Opaque(o) => self.framed(o.kind | o.high << 8, Some(o.bbox), |w| {
                w.bytes.extend_from_slice(&o.data);
            }),
        }
    }

    fn text(&mut self, t: &Text) {
        if let Some(Transform(m)) = t.transform {
            m.into_iter().for_each(|v| self.int(v));
            self.word(t.font_flags);
        }
        self.word(t.colour.0);
        self.word(t.background.0);
        self.word(t.style);
        self.word(t.size.0);
        self.word(t.size.1);
        self.point(t.origin);
        self.string(&t.text);
    }

    fn path(&mut self, p: &Path) {
        self.word(p.fill.0);
        self.word(p.outline.0);
        self.word(p.width);
        let dashed = if p.dash.is_some() { Path::DASHED } else { 0 };
        self.word(p.style & !Path::DASHED | dashed);
        if let Some(d) = &p.dash {
            self.word(d.offset);
            self.word(u32::try_from(d.pattern.len()).expect("dash pattern below 4 G"));
            d.pattern.iter().for_each(|&l| self.word(l));
        }
        for e in &p.elements {
            match *e {
                Element::Move(a) => self.tagged_points(Element::MOVE, &[a]),
                Element::Line(a) => self.tagged_points(Element::LINE, &[a]),
                Element::Curve(a, b, c) => self.tagged_points(Element::CURVE, &[a, b, c]),
                Element::Close => self.word(Element::CLOSE),
            }
        }
        self.word(Element::END);
    }

    fn tagged_points(&mut self, tag: u32, points: &[Point]) {
        self.word(tag);
        points.iter().for_each(|&p| self.point(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(fill: Colour) -> Path {
        Path {
            high: 0,
            bbox: Bbox::new(0, 0, 1000, 1000),
            fill,
            outline: Colour::BLACK,
            width: 640,
            style: Path::style_word(Join::Round, Cap::Butt, Cap::Triangle, true),
            dash: None,
            elements: vec![
                Element::Move(Point::new(0, 0)),
                Element::Line(Point::new(1000, 0)),
                Element::Curve(
                    Point::new(1000, 500),
                    Point::new(500, 1000),
                    Point::new(0, 1000),
                ),
                Element::Close,
            ],
        }
    }

    fn sample() -> Drawing {
        let text = Text {
            high: 0,
            bbox: Bbox::new(0, 0, 9000, 6400),
            transform: None,
            font_flags: 0,
            colour: Colour::BLACK,
            background: Colour::WHITE,
            style: 1,
            size: (6400, 6400),
            origin: Point::new(0, 1000),
            text: b"Caf\xe9".to_vec(),
        };
        let turned = Text {
            transform: Some(Transform([0, 0x10000, -0x10000, 0, 100, 200])),
            font_flags: 1,
            ..text.clone()
        };
        let dashed = Path {
            dash: Some(Dash {
                offset: 3,
                pattern: vec![1280, 640, 320],
            }),
            ..square(Colour::NONE)
        };
        Drawing {
            bbox: Bbox::new(0, 0, 9000, 6400),
            objects: vec![
                Object::FontTable(FontTable(vec![
                    (1, "Homerton.Medium".into()),
                    (2, "Trinity.Bold.Italic".into()),
                ])),
                Object::Text(text),
                Object::Group(Group {
                    high: 0,
                    bbox: Bbox::new(0, 0, 1000, 1000),
                    name: *b"shapes      ",
                    objects: vec![
                        Object::Path(square(Colour::rgb(255, 0, 0))),
                        Object::Path(dashed),
                    ],
                }),
                Object::Tagged(Tagged {
                    high: 0,
                    bbox: Bbox::new(0, 0, 9000, 6400),
                    tag: 0x1234,
                    object: Box::new(Object::Text(turned)),
                    extra: vec![1, 2, 3, 4],
                }),
                Object::Opaque(Opaque {
                    high: 0,
                    kind: 5,
                    bbox: Bbox::new(1, 2, 3, 4),
                    data: vec![9; 16],
                }),
            ],
            ..Drawing::default()
        }
    }

    #[test]
    fn round_trips() {
        let drawing = sample();
        let bytes = write(&drawing);
        assert!(bytes.len().is_multiple_of(4));
        assert_eq!(parse(&bytes), Ok(drawing.clone()));
        assert_eq!(write(&parse(&bytes).expect("parses")), bytes);
    }

    #[test]
    fn writes_the_documented_layout() {
        let drawing = Drawing {
            objects: vec![Object::Path(Path {
                elements: vec![
                    Element::Move(Point::new(1, 2)),
                    Element::Line(Point::new(3, 4)),
                ],
                ..square(Colour::NONE)
            })],
            ..Drawing::default()
        };
        let bytes = write(&drawing);
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&w| u32::from_le_bytes(w))
            .collect();
        let path = &words[10..];
        let want = [
            2,
            68,
            0,
            0,
            1000,
            1000,
            0xFFFF_FFFF,
            0,
            640,
            0x1010_004D,
            2,
            1,
            2,
            8,
            3,
            4,
            0,
        ];
        assert_eq!(path, want, "{path:x?}");
    }

    #[test]
    fn style_word_accessors() {
        let cases = [
            (Join::Mitred, Cap::Butt, Cap::Butt, false),
            (Join::Round, Cap::Round, Cap::Square, true),
            (Join::Bevelled, Cap::Triangle, Cap::Round, false),
        ];
        for (join, start, end, even_odd) in cases {
            let p = Path {
                style: Path::style_word(join, start, end, even_odd),
                ..square(Colour::NONE)
            };
            let got = (p.join(), p.start_cap(), p.end_cap(), p.even_odd());
            assert_eq!(got, (join, start, end, even_odd));
            assert_eq!(p.triangle(), (16, 16));
        }
    }

    #[test]
    fn colours() {
        let cases = [
            (
                Colour::rgb(0x12, 0x34, 0x56),
                Colour(0x5634_1200),
                Some((0x12, 0x34, 0x56)),
            ),
            (Colour::WHITE, Colour(0xFFFF_FF00), Some((255, 255, 255))),
            (Colour::NONE, Colour(0xFFFF_FFFF), None),
        ];
        for (colour, word, rgb) in cases {
            assert_eq!(colour, word);
            assert_eq!(colour.components(), rgb, "{word:x?}");
        }
    }

    #[test]
    fn rejects_broken_files() {
        let good = write(&sample());
        let mut bad_size = good.clone();
        bad_size[HEADER_LEN + 4] = 7;
        let cases = [
            (b"Drab".to_vec(), 0, "not a Draw file"),
            (good[..30].to_vec(), 28, "file ends early"),
            (bad_size, HEADER_LEN, "object of type 0 has bad size"),
        ];
        for (bytes, offset, msg) in cases {
            let err = parse(&bytes).expect_err(msg);
            assert_eq!(err.offset, offset, "{err}");
            assert!(err.msg.starts_with(msg), "{err}");
        }
    }

    #[test]
    fn options_round_trip_and_read_riscos_doubles() {
        let o = Options {
            paper: 3,
            landscape: true,
            limits: 0x100,
            grid_spacing: 0.5,
            grid_shown: true,
            zoom: (2, 1),
            ..Options::default()
        };
        let bytes = o.to_bytes();
        assert_eq!(
            &bytes[..16],
            [0, 4, 0, 0, 0x10, 1, 0, 0, 0, 0, 0xE0, 0x3F, 0, 0, 0, 0]
        );
        assert_eq!(Options::parse(&bytes), Some(o));
        assert_eq!(Options::parse(&bytes[..60]), None);
        let mut d = Drawing::default();
        assert_eq!(d.options(), None);
        d.objects.push(Object::FontTable(FontTable::default()));
        d.set_options(&o);
        d.set_options(&Options { paper: 2, ..o });
        assert_eq!(d.objects.len(), 2);
        assert_eq!(d.options().map(|o| o.paper), Some(2));
        assert!(matches!(
            &d.objects[1],
            Object::Opaque(Opaque { kind: 11, .. })
        ));
    }

    #[test]
    fn layers_and_flags_live_above_the_type_byte() {
        let mut d = sample();
        d.objects[1].set_layer(2);
        d.objects[4].set_high(0x0103);
        let bytes = write(&d);
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let text_at = HEADER_LEN + word(HEADER_LEN + 4) as usize;
        assert_eq!(word(text_at), 0x201, "text on layer 2");
        let back = parse(&bytes).expect("parses");
        assert_eq!(back, d);
        assert_eq!((back.objects[1].layer(), back.objects[4].layer()), (2, 3));
        let Object::Opaque(o) = &back.objects[4] else {
            panic!("sprite stays opaque")
        };
        assert_eq!((o.kind, o.high), (5, 0x0103));
    }

    #[test]
    fn looks_up_fonts() {
        let d = sample();
        let fonts = d.fonts().expect("has a font table");
        let cases = [
            (1, Some("Homerton.Medium")),
            (2, Some("Trinity.Bold.Italic")),
            (3, None),
        ];
        for (n, want) in cases {
            assert_eq!(fonts.name(n), want);
        }
    }
}
