//! Shared bridge types referenced by both `Command` and `Event`.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::command::BridgeBorderStroke;

/// Caret/anchor position in the document model: a `BlockPath` that
/// terminates at a `Block::Paragraph` plus a byte offset inside that
/// paragraph's UTF-8 text.
///
/// **Phase 5 PR 4.** Migrated from the paragraph-flat `{ para, offset }`
/// shape so the caret can sit inside a table cell. Cross-paragraph
/// ranges whose endpoints share a parent container behave the same as
/// the paragraph-flat path; cross-container ranges (cell ↔ body) fall
/// back to in-container clamping at PR 4 — full cross-container
/// linear semantics land with Phase 5c.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct LogicalPos {
    pub path: BlockPath,
    pub offset: u32,
}

/// Address of a `Block` inside the document. Walks from the root
/// `blocks` container; the final step terminates at a block (or, when
/// followed by a `Cell` step, descends into a table cell). Phase 5
/// PR 3 mirrors `engine::BlockPath` over the wire.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BlockPath {
    pub steps: Vec<PathStep>,
}

#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PathStep {
    /// Index into the current `Vec<Block>` / `Vector<Block>`.
    Block { idx: u32 },
    /// Step from a `Block::Table` into one of its cells. Issue #484 —
    /// `col` is the cell's INDEX in its row (the address of the cell's
    /// content), not its grid column: once a row holds a `gridSpan` cell
    /// the two part ways. Table commands and the `TableCells` selection
    /// take grid columns; `SelectionChanged.cell_properties.address`
    /// translates the caret's cell.
    Cell { row: u32, col: u32 },
}

impl BlockPath {
    pub fn top(idx: u32) -> Self {
        Self {
            steps: vec![PathStep::Block { idx }],
        }
    }

    /// Empty path — the document root container. `[]` matches no
    /// block; useful as a sentinel.
    pub fn root() -> Self {
        Self { steps: Vec::new() }
    }

    /// Parent container path — every step but the last.
    pub fn parent(&self) -> Self {
        let mut steps = self.steps.clone();
        steps.pop();
        Self { steps }
    }

    /// The final step's block index when this path terminates at a
    /// `Block`-step. `None` for empty paths or paths whose last step
    /// is a `Cell`.
    pub fn last_block_index(&self) -> Option<u32> {
        match self.steps.last()? {
            PathStep::Block { idx } => Some(*idx),
            PathStep::Cell { .. } => None,
        }
    }

    /// Compare two paths in document order (depth-first walk). Earlier
    /// blocks sort before later; a parent sorts before its first
    /// child. Used to put selection endpoints in canonical order.
    pub fn cmp_doc_order(&self, other: &Self) -> core::cmp::Ordering {
        use core::cmp::Ordering;
        let n = self.steps.len().min(other.steps.len());
        for i in 0..n {
            let ord = match (&self.steps[i], &other.steps[i]) {
                (PathStep::Block { idx: a }, PathStep::Block { idx: b }) => a.cmp(b),
                (PathStep::Cell { row: r1, col: c1 }, PathStep::Cell { row: r2, col: c2 }) => {
                    r1.cmp(r2).then_with(|| c1.cmp(c2))
                }
                /* Shape mismatch between two well-formed paths is
                unreachable (a Cell step always follows a Block step
                that descends into a table). Fall through to comparing
                by index when it happens. */
                (PathStep::Block { idx: a }, PathStep::Cell { row: b, .. }) => a.cmp(b),
                (PathStep::Cell { row: a, .. }, PathStep::Block { idx: b }) => a.cmp(b),
            };
            if ord != Ordering::Equal {
                return ord;
            }
        }
        self.steps.len().cmp(&other.steps.len())
    }

    /// `true` when this path is a prefix of `descendant` (or equal).
    pub fn is_ancestor_of(&self, descendant: &Self) -> bool {
        if self.steps.len() > descendant.steps.len() {
            return false;
        }
        self.steps
            .iter()
            .zip(descendant.steps.iter())
            .all(|(a, b)| a == b)
    }
}

/// Half-open span between two logical positions.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct LogicalRange {
    pub start: LogicalPos,
    pub end: LogicalPos,
}

/// What flavour of selection is currently active (RFC §4.4).
///
/// `Linear` is the classic text-span selection — the caret highlights
/// a contiguous byte range. `TableCells` is the cell-rectangular
/// selection a user drags inside a table: every cell in the rectangle
/// `(from_row, from_col) ..= (to_row, to_col)` is highlighted as a
/// whole. Issue #484 — the columns are GRID columns (the coordinates
/// `MergeCells` and every other table command take), and the rectangle
/// holds every merged cell it touches whole, so it can be passed to
/// `MergeCells` as is. `table_path` is the innermost table holding both
/// endpoints (issue #175: at any depth).
///
/// `Object` (issues #1024 / #903) is one picture, shape or line of
/// [`ImageRect`] selected as an object: the range covers exactly its
/// character, no caret and no highlight (`rects`) is shown, what is typed or
/// put in goes behind it and formatting is its paragraph's. `marked`: it was
/// marked from the text (issue #1388: Shift and an arrow, a drag), so the
/// selection has a moving end and the next Shift+arrow goes on from there; one
/// taken as a whole (a click, Tab, an Undo, put in just now) grows to the side
/// of the key.
///
/// `Equation` (issue #898) is a caret (`anchor` = `caret`) or a selected part
/// INSIDE an equation, whose character the range covers: typing, the keys and
/// the clipboard act on the equation's content.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SelectionKind {
    #[default]
    Linear,
    TableCells {
        table_path: BlockPath,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
    },
    Object {
        #[serde(default)]
        marked: bool,
    },
    Equation {
        anchor: EquationPos,
        caret: EquationPos,
    },
}

/// Issue #1298 — what a style formats: whole paragraphs, or the text it is put
/// on.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum StyleKind {
    Paragraph,
    Character,
}

/// Issue #898 — a place in an equation. `path` leads to a row: the line, then
/// for each object on the way its item in the row and the argument of it that
/// is entered. `at` counts the items of the row in front of the place: a
/// character each, an object (a fraction, a root) as one.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct EquationPos {
    pub path: Vec<u32>,
    pub at: u32,
}

/// Issue #898 — where an equation on a line of its own stands (`<m:jc>`).
/// `CenterGroup`, what Word starts with, centres its lines as one block.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum EquationAlign {
    #[default]
    CenterGroup,
    Center,
    Left,
    Right,
}

/// Issue #898 — the equation the selection is in, or that it covers and
/// nothing else.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct EquationState {
    /// Its frame, one per line it stands on (document device px).
    pub rects: Vec<Rect>,
    /// What it reads as, in linear form; empty while nothing is typed.
    pub text: String,
    /// It stands on a line of its own.
    pub display: bool,
    pub align: EquationAlign,
}

/// Axis-aligned rectangle in CSS pixels.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A point in canvas device pixels — a pointer hit-test coordinate
/// (PHASE_4_HEADLESS_UI.md §7).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Issue #44 — one inline image's on-canvas rectangle plus the address
/// needed to resize it. `rect` is absolute document device px (same
/// space as `Event::SelectionChanged.rects`; the shell divides by
/// `devicePixelRatio` for its DOM overlay). `path` + `at` (the `U+FFFC`
/// sentinel byte offset) address the image for `Command::ResizeImage`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ImageRect {
    pub path: BlockPath,
    pub at: u32,
    /// Issue #224 — deprecated: this is already the `DocumentTree::media`
    /// key (issue #188), not an OOXML relationship id (part-scoped ids can
    /// collide across parts, e.g. a header's `rId5` and the body's
    /// `rId5`). Kept populated for one release; use [`Self::media_key`].
    pub rel_id: String,
    /// Issue #224 — the `DocumentTree::media` key this rect's picture
    /// paints from. Same value [`Self::rel_id`] already carried; this is
    /// the correctly-named field going forward. Always populated (issue
    /// #214's audit: no reason to make tsify-next mark this optional when
    /// the engine always emits it).
    pub media_key: String,
    /// The picture's frame. Issue #191 — always the UNROTATED frame: a
    /// turned picture is this rect turned by [`Self::rotation_deg`] about
    /// its centre, so the handles sit on the picture's own corners and
    /// `new_emu = emu × new_px / old_px` keeps holding.
    pub rect: Rect,
    /// Issue #191 — the picture's clockwise rotation in degrees
    /// (`0.0..360.0`); absent / `0` for an upright one. What a crop or a
    /// mirror did to it is in [`Self::framing`].
    #[serde(default)]
    pub rotation_deg: f32,
    /// Issue #853 — the crop, turn and mirror of a picture, exactly as the
    /// document holds them. A drawing has no crop, only a turn and mirrors
    /// (issue #1099), and all zero is what one says that cannot be turned.
    #[serde(default)]
    pub framing: PictureFraming,
    /// Issue #1099 — `SetImageFraming` turns and mirrors it: a picture, a
    /// shape, a line, a group. Not a text box (its text would stay upright,
    /// #166), a chart, a drawing canvas or a horizontal line.
    #[serde(default)]
    pub can_turn: bool,
    /// Current display extent in EMU (`<wp:extent>`). Lets the resize
    /// handles scale by a pure CSS-px ratio (`new_emu = emu × new_px /
    /// old_px`) — zoom / DPR independent, no reconstruction of the layout
    /// scale chain in the shell.
    pub width_emu: i64,
    pub height_emu: i64,
    /// Issue #69 — `true` for a floating (`<wp:anchor>`) image. Floats
    /// are positioned against a reference frame instead of flowing with
    /// the text, so the shell's body-drag repositions them through
    /// `Command::MoveImage`; inline images (`false`) only resize.
    pub floating: bool,
    /// Issue #69 — top-left corner of the reference frame the float's
    /// offsets are measured from, in the same absolute device-px space as
    /// `rect` (`0.0` for `simplePos` floats, whose frame is the page
    /// corner). The shell turns a dragged rect back into frame-relative EMU
    /// offsets with the pure ratio `width_emu / rect.w` — zoom / DPR
    /// independent, like the resize handles. Issue #137 — of a picture in
    /// the line of text: the frame it gets when it is made floating, its
    /// column's left edge and its paragraph's top.
    pub frame_x: f32,
    pub frame_y: f32,
    /// Issue #137 — `Command::SetImageWrap` can take the object out of the
    /// line of text here, or put it there. `false` in a footnote or endnote
    /// (in Word too) and for a horizontal line.
    #[serde(default)]
    pub can_float: bool,
    /// Issue #853 — the floating picture stands at an ALIGNMENT on that axis
    /// ("centred on the page"), not at a distance: a crop or a resize leaves
    /// it aligned, a drag or a typed distance places it.
    #[serde(default)]
    pub aligned_h: bool,
    #[serde(default)]
    pub aligned_v: bool,
    /// Issue #82 — the floating image's text-wrap mode (`None` for an
    /// inline image, which flows with the text). Drives the wrap menu's
    /// checked state; changed through `Command::SetImageWrap`.
    #[serde(default)]
    pub wrap: Option<ImageWrapMode>,
    /// Issue #206 — the text-box story the picture lives in: empty for a
    /// body (or table-cell) picture; otherwise one [`TextBoxHop`] per box
    /// descended into, outermost first (a picture in a box nested in a
    /// box carries two). `path` is then rooted in the LAST hop's story
    /// (`Block(i)` = that story's i-th block). Hand it back verbatim as
    /// the `story` of `Command::ResizeImage` / `MoveImage` /
    /// `SetImageWrap` to address the picture.
    #[serde(default)]
    pub story: Vec<TextBoxHop>,
    /// Issue #206 — the owning story's id in the `outer/inner` form
    /// `SelectionChanged.editing_story.rid` and the a11y text-box regions
    /// use (`"1@0"`, `"1@0/1@0"`); empty for a body picture.
    #[serde(default)]
    pub story_rid: String,
    /// Issue #554 — the picture's paragraph runs right-to-left (its
    /// effective base direction, as `SelectionChanged.direction` reports
    /// it for a caret there). The shell needs it to turn an arrow key on a
    /// selected inline picture into the caret at the picture's VISUAL left
    /// or right edge: in an RTL paragraph the sentinel's byte offset `at`
    /// is the right edge and `at + 3` the left one. Absent / `false` for
    /// an LTR paragraph and for floating pictures (they have no edge in
    /// the text flow).
    #[serde(default)]
    pub rtl: bool,
    /// Issue #573 — the kind of story `path` is rooted in: `None` for a
    /// body (or table-cell) picture, `TextBox` for a picture inside a
    /// text-box story (then [`Self::story`] is its chain), `Header` /
    /// `Footer` for a picture of the header / footer part being EDITED
    /// (`path` rooted in that part, [`Self::story_rid`] = its rid,
    /// `SelectionChanged.editing_story.rid`). A header / footer picture is
    /// listed only while its part is the active story (clean-room cursor
    /// memo §2: only the active story's drawings are hit-testable), on
    /// the story's anchor page; the image commands address it with an
    /// empty `story` (positions resolve in the active part).
    #[serde(default)]
    pub story_area: Option<crate::HeaderFooterArea>,
    /// Issue #162 — the header or footer the object stands in, also when it
    /// stands in a text box there: [`Self::story`] then starts in that part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<crate::HeaderFooterArea>,
    /// Issue #896 — Word's horizontal line: it has a size, and nothing else a
    /// picture tool could change (no description, no wrap, no place).
    #[serde(default)]
    pub line: bool,
    /// Issue #167 — a text box: a click inside it puts the caret into its
    /// text, only its border takes hold of the object. It has no crop and,
    /// until its text can turn (#166), no turn.
    #[serde(default)]
    pub text_box: bool,
    /// Issue #1304 — how it is painted; absent for what
    /// `Command::SetShapeLook` cannot paint: a picture, a chart, a group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub look: Option<crate::ShapeLook>,
    /// Issue #123 — of an object behind the text: the lines of text over it,
    /// each from its first letter to its last, in the space of
    /// [`Self::rect`]. A press on one is the text's, beside them the object is
    /// taken. Empty for every other object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_over: Vec<Rect>,
    /// Issue #947 — a chart: `Command::GetChart` tells its numbers.
    #[serde(default)]
    pub chart: bool,
    /// Issue #1237 — another file can take its place
    /// (`Command::ReplacePicture`): a picture, or the frame of a linked one.
    #[serde(default)]
    #[tsify(optional)]
    pub can_replace: bool,
}

/// Issue #853 — how a picture sits in its frame (`<a:srcRect>`, `<a:xfrm rot
/// flipH flipV>`): mirrored first, then turned clockwise about the centre of
/// the frame. The default is the whole picture, upright.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct PictureFraming {
    /// What each edge cuts away, in 1000ths of a percent of the picture's
    /// own size on that axis; negative = an empty margin on that side.
    pub crop_left: i32,
    pub crop_top: i32,
    pub crop_right: i32,
    pub crop_bottom: i32,
    /// Clockwise turn in 60 000ths of a degree; a command may name any
    /// angle, the document holds the equal one in one turn.
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// Issue #853 — the size of a picture's unrotated frame in EMU.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PictureSize {
    pub width_emu: i64,
    pub height_emu: i64,
}

/// Issue #853 — where a floating picture goes: the distance of its frame's
/// left / top edge from what the axis is measured from
/// ([`ImageRect::frame_x`] / [`ImageRect::frame_y`]), in EMU. An absent axis
/// stays as it is, an alignment included.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct PictureOffset {
    #[tsify(optional)]
    pub h_emu: Option<i64>,
    #[tsify(optional)]
    pub v_emu: Option<i64>,
}

/// Issue #853 — the bytes of a picture's file.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct PictureData {
    pub mime: String,
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub bytes: Vec<u8>,
}

/// Issue #853 — what the picture tools ask about ONE picture before they
/// open ([`crate::Command::GetPictureDetails`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PictureDetails {
    /// The size Insert > Picture would give it here: its pixels at the
    /// density the file declares, scaled down to the room there is. Absent
    /// while the picture was not decoded (or cannot be).
    #[tsify(optional)]
    pub natural_size: Option<PictureSize>,
    /// Issue #1097 — the turn and the mirror Insert > Picture would give it: a
    /// photo stands the way its file says it was held. Absent for a picture
    /// that is upright as it is.
    #[tsify(optional)]
    pub natural_framing: Option<PictureFraming>,
    /// The picture's file, when it was asked for and the document has it: for
    /// a browser, so a photo's mark is gone and its pixels show as stored.
    #[tsify(optional)]
    pub data: Option<PictureData>,
    /// Issue #896 — its alternative text (empty: it has none); absent for an
    /// object that cannot be described, a horizontal line.
    #[tsify(optional)]
    pub description: Option<String>,
    /// Marked as decorative; absent where the object cannot be marked.
    #[tsify(optional)]
    pub decorative: Option<bool>,
}

/// Issue #947 — the kinds a chart can be made into.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
}

/// Issue #947 — the side of a chart its legend stands on.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum ChartLegendPlace {
    Bottom,
    Top,
    Left,
    Right,
    TopRight,
}

/// Issue #947 — one series of a chart ([`ChartData`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ChartSeriesData {
    pub name: String,
    /// One number per category; absent = an empty cell.
    pub values: Vec<Option<f64>>,
    /// Which series it was in what [`crate::Command::GetChart`] told, by its
    /// place in that list: it keeps its colour and its workbook column. Absent
    /// = a new one.
    #[serde(default)]
    #[tsify(optional)]
    pub source: Option<u32>,
}

/// Issue #947 — what "Edit data" shows of a chart, and gets back.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ChartData {
    /// Absent for a chart of several kinds, which keeps them.
    #[serde(default)]
    #[tsify(optional)]
    pub kind: Option<ChartKind>,
    /// Absent = it has none.
    #[serde(default)]
    #[tsify(optional)]
    pub title: Option<String>,
    /// Absent = it has none.
    #[serde(default)]
    #[tsify(optional)]
    pub legend: Option<ChartLegendPlace>,
    /// Its points say their numbers.
    #[serde(default)]
    pub labels: bool,
    pub categories: Vec<String>,
    pub series: Vec<ChartSeriesData>,
}

/// Issue #206 — one step into a text-box story: the text box anchored at
/// byte `at` (its `U+FFFC` sentinel) of the paragraph at `path`. The
/// first hop's `path` is body-rooted; every later hop's is rooted in the
/// previous hop's story. Depth is bounded by the text-box nesting cap
/// (two) — a longer chain addresses nothing.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TextBoxHop {
    pub path: BlockPath,
    pub at: u32,
}

/// Issue #82 — how a picture goes with the text, as Word's "Wrap Text" menu
/// names it. `BehindText` / `InFrontOfText` are both `<wp:wrapNone/>`, told
/// apart by `behindDoc`; `Inline` (issue #137) is a picture in the line of
/// text, every other one floats.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum ImageWrapMode {
    Square,
    Tight,
    Through,
    TopAndBottom,
    BehindText,
    InFrontOfText,
    Inline,
}

/// Document container format.
///
/// Issue #1193 — the four kinds of Word file are one format, so each opens
/// whatever its name says; a save writes the kind it is asked for.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "snake_case")]
pub enum DocFormat {
    #[default]
    Docx,
    Pdf,
    PlainText,
    Html,
    /// A template.
    Dotx,
    /// A document that may hold macros (kept, never run).
    Docm,
    /// A template that may hold macros.
    Dotm,
}

/// 8-bit-per-channel RGBA color.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Issue #938 — the ten colours of a document's theme, in the order of a
/// palette's columns (`engine::theme_palette::PALETTE_SLOTS`).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ThemeSlot {
    Background1,
    Text1,
    Background2,
    Text2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
}

/// Issue #938 — a colour of the document's theme, or a shade of it.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ThemeColor {
    pub slot: ThemeSlot,
    /// Percent lighter (above zero) or darker (below); 0 is the colour itself.
    #[serde(default)]
    pub shade: i8,
}

/// Issue #938 — one place of a palette and the colour it shows.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
pub struct ThemeSwatch {
    pub theme: ThemeColor,
    pub color: Color,
}

/// Issue #860 — a text watermark as Word's dialog describes it; the engine
/// sizes it to the page.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeWatermark {
    pub text: String,
    /// The font family; absent for the document's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub font: Option<String>,
    /// `a` is not read: see `semitransparent`.
    pub color: Color,
    pub semitransparent: bool,
    /// Bottom left to top right; `false` is horizontal.
    pub diagonal: bool,
}

/// Issue #1261 — what `Command::SetFormattingMarks` writes on the dotted line
/// of a break; an empty name leaves the dots alone.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct FormattingMarkNames {
    pub page: String,
    pub column: String,
    pub section_next_page: String,
    pub section_continuous: String,
    pub section_even_page: String,
    pub section_odd_page: String,
}

/// Issue #1347 — how the picture behind every page stands: what
/// `Command::SetPictureWatermark` was told, or a file says.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
pub struct BridgePictureWatermark {
    /// 1 is the picture's own size; absent for one as large as the page's
    /// margins allow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub scale: Option<f32>,
    pub washout: bool,
}

/// Issue #860 — what decorates every page (`SelectionChanged.page_marks`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct BridgePageMarks {
    /// The page colour that shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub watermark: Option<BridgeWatermark>,
    /// The watermark is a picture (Word's "Picture watermark"): there is one
    /// to remove, but no text to show in the menu.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub picture_watermark: bool,
    /// Issue #1347 — that picture's size and colour, for the dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub picture: Option<BridgePictureWatermark>,
    /// Issue #1050 — a header or footer shows the number of its page: there
    /// is one to remove.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub page_numbers: bool,
}

/// Underline decoration style: every kind a `.docx` names (`ST_Underline`).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum UnderlineStyle {
    None,
    Single,
    Double,
    Dotted,
    Dashed,
    Wavy,
    /// Issue #1208 — nothing under the spaces.
    Words,
    /// The heavy kinds are twice as thick.
    Thick,
    DottedHeavy,
    DashedHeavy,
    DashLong,
    DashLongHeavy,
    DotDash,
    DotDashHeavy,
    DotDotDash,
    DotDotDashHeavy,
    WavyHeavy,
    WavyDouble,
}

/// Issue #912 — `<w:em>`: the mark over (`UnderDot`: under) every letter.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum EmphasisMark {
    #[default]
    None,
    Dot,
    Comma,
    Circle,
    UnderDot,
}

/// Issue #912 — `<w14:ligatures>`: which kinds of letters grow together.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct Ligatures {
    pub standard: bool,
    pub contextual: bool,
    pub historical: bool,
    pub discretional: bool,
}

/// Sub-/super-script positioning.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum VerticalScript {
    Normal,
    Superscript,
    Subscript,
}

/// Directionality of a selection or a resolved text run.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum Direction {
    Ltr,
    Rtl,
}

/// Issue #705 — one text column of a section: its width and the space
/// between it and the next column (0 after the last one), in points.
/// `Command::SetColumns.cols` sets a list of them,
/// `BridgeSectionGeometry.cols` reports the section's.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeColumn {
    pub width_pt: f32,
    pub space_pt: f32,
}

/// Issue #874 — the margins of a section's page, in points
/// (`Command::SetPageSetup`); a side left out keeps the one it has (issue
/// #998: several sections need not agree on it). `left_pt` / `right_pt` are
/// the inside / outside margins of a document with mirrored margins, as in
/// the file.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgePageMargins {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub top_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub right_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub bottom_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub left_pt: Option<f32>,
}

/// The two sides of a sheet of paper, in points, in any order
/// (`Command::SetPageSetup.paper`).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PaperSize {
    pub width_pt: f32,
    pub height_pt: f32,
}

/// Paragraph text alignment (Backlog #9). `Start` / `End` are
/// writing-direction-relative — they resolve against the paragraph's base
/// direction at layout time; `Center` and `Justify` are absolute. `Left` and
/// `Right` are the sides of the page, what the tools mean (issue #1200): each
/// paragraph's own direction decides whether one is its start or its end, so
/// one command puts Arabic and English paragraphs on the same side.
/// `Distribute` and the three Kashida values are justified too (issue #1271):
/// `<w:jc>` `distribute`, `lowKashida`, `mediumKashida`, `highKashida`.
/// Serializes as the bare variant string (`"Start"`, `"Center"`, …).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum Alignment {
    Start,
    End,
    Center,
    Justify,
    Left,
    Right,
    Distribute,
    LowKashida,
    MediumKashida,
    HighKashida,
}

/// Unicode script, reported when a glyph needs a font the engine lacks.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum Script {
    Common,
    Latin,
    Greek,
    Cyrillic,
    Arabic,
    Hebrew,
    Han,
    Hiragana,
    Katakana,
    Hangul,
    Devanagari,
    Thai,
    Unknown,
}

/// Issue #472 — the default faces for one script: what text in `script`
/// is shaped with when its run names no font family (or a family nothing
/// resolves), in preference order. `ids` are loaded font ids. The engine
/// keeps the scripts its font stack distinguishes - `Latin`, `Arabic`,
/// `Common` (script-neutral text), the East Asian ones (`Han`, `Hiragana`,
/// `Katakana`, `Hangul`: one list, reported as `Han`) - and treats every
/// other script as `Unknown` (one shared list). An id that is not loaded, or
/// does not cover Latin / Arabic / East Asian text for those scripts, is
/// skipped when the list is applied (see
/// `text_pipeline::FontStack::with_priority`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct FontPriority {
    pub script: Script,
    pub ids: Vec<String>,
}

/// Resolved (fully-specified) inline text attributes at a position or range.
/// The sparse-patch counterpart is [`crate::TextAttrsPatch`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TextAttrs {
    pub bold: bool,
    pub italic: bool,
    pub underline: UnderlineStyle,
    pub strike: bool,
    pub font_family: String,
    pub font_size: f32,
    /// The colour the text is shown in.
    pub color: Color,
    /// Issue #1070 — nothing gives the text a colour, or it says "automatic":
    /// `color` is black or white, by what the text stands on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub color_automatic: bool,
    pub bg_color: Option<Color>,
    pub script: VerticalScript,
    pub language: String,
    /// `<w:caps/>` — render every glyph in its uppercase form. Wins
    /// over `small_caps` per OOXML §17.3.2.7 when both are set.
    pub caps: bool,
    /// `<w:smallCaps/>` — render lowercase as smaller uppercase glyphs.
    pub small_caps: bool,
    /// Issues #857 / #855 — hidden text, character spacing, scale, position.
    #[serde(default)]
    pub effects: TextEffects,
}

/// Issues #857 / #855 — the character formatting of Word's Font dialog that
/// changes how text stands on the page, not which letters it is. The
/// sparse-patch counterpart is [`crate::TextEffectsPatch`].
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TextEffects {
    /// `<w:vanish/>` — the text is in the document but not shown.
    pub hidden: bool,
    /// `<w:spacing>` — added after every character, points; negative
    /// condenses.
    pub spacing_pt: f32,
    /// `<w:w>` — the characters' width in percent of their own.
    pub scale_pct: f32,
    /// `<w:position>` — how far above the baseline, points; negative lowers.
    pub position_pt: f32,
    /// Issue #1208 — `<w:dstrike/>`.
    pub double_strike: bool,
    /// `<w:u w:color>`; absent: the line has the colour of the text.
    #[tsify(optional)]
    pub underline_color: Option<Color>,
    pub outline: bool,
    pub shadow: bool,
    pub emboss: bool,
    pub imprint: bool,
    /// `<w:bdr>` — the box around the text; absent: none.
    #[tsify(optional)]
    pub border: Option<BridgeBorderStroke>,
    /// Issue #912 — `<w:em>`.
    pub emphasis: EmphasisMark,
    /// `<w:kern>` — text of this size and above is kerned, points; 0: none.
    pub kerning_from_pt: f32,
    pub ligatures: Ligatures,
}

impl Default for TextEffects {
    fn default() -> Self {
        Self {
            hidden: false,
            spacing_pt: 0.0,
            scale_pct: 100.0,
            position_pt: 0.0,
            double_strike: false,
            underline_color: None,
            outline: false,
            shadow: false,
            emboss: false,
            imprint: false,
            border: None,
            emphasis: EmphasisMark::None,
            kerning_from_pt: 0.0,
            ligatures: Ligatures::default(),
        }
    }
}

/// Issue #99 — a crash-loop renderer downgrade. When the engine worker
/// traps repeatedly while painting with Vello, the shell stops re-probing
/// the GPU on recovery and boots the next worker generation on Canvas2D.
/// The worker hands this record to `Command::Recover`; the engine echoes
/// it on `Event::Recovered` so the shell (Dev HUD) and telemetry (the
/// `Crash` sample) learn why the session no longer runs on Vello.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct RendererDowngrade {
    /// Backend the trapping generations painted with (`"vello"`).
    pub from: String,
    /// Backend the recovered generation was forced onto (`"canvas2d"`).
    pub to: String,
    pub reason: RendererDowngradeReason,
    /// Consecutive traps on `from` that triggered the downgrade.
    pub consecutive_traps: u32,
}

/// Issue #99 — why a [`RendererDowngrade`] happened. One arm today; the
/// enum keeps the wire shape open for e.g. a lost-device downgrade.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RendererDowngradeReason {
    /// N consecutive worker traps on the same GPU backend — re-probing it
    /// on every recovery would crash-loop.
    CrashLoop,
}

/// Issues #862 / #448 — what [`crate::Command::SetControlValue`] puts into a
/// content control or legacy form field.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ControlValue {
    /// A check box: ticked, not ticked, or (absent) the other state.
    Check {
        #[serde(default)]
        #[tsify(optional)]
        checked: Option<bool>,
    },
    /// A drop-down list or combo box: item `index` of
    /// [`ControlKind::DropDownList`] / [`ControlKind::ComboBox`] `items`.
    Item { index: u32 },
    /// A date control: a Gregorian day (the control may show it in another
    /// calendar).
    Date { year: i32, month: u32, day: u32 },
}

/// Issue #862 — one entry of a list control.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct ControlItem {
    /// The text the list shows and the document gets.
    pub text: String,
    pub value: String,
}

/// Issue #862 — what a control is, with the data its popup needs.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ControlKind {
    RichText,
    PlainText,
    CheckBox {
        checked: bool,
    },
    DropDownList {
        items: Vec<ControlItem>,
        /// The entry the control shows, if it shows one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        selected: Option<u32>,
    },
    ComboBox {
        items: Vec<ControlItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        selected: Option<u32>,
    },
    Date {
        /// The stored day, Gregorian: `[year, month, day]`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        day: Option<ControlDay>,
        /// Shown in a Hijri calendar.
        hijri: bool,
        /// Issue #827 — in the Umm al-Qura one, the civil calendar of Saudi
        /// Arabia.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[tsify(optional)]
        umm_al_qura: bool,
        /// `w:lid` (`ar-SA`); empty when the control names none.
        language: String,
    },
    Picture,
    RepeatingSection,
    RepeatingSectionItem,
    Other,
}

/// Issue #862 — a Gregorian day.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlDay {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

/// Issue #862 — how a control shows itself (`w15:appearance`).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ControlAppearance {
    /// A frame with the title, while the caret is inside.
    #[default]
    Frame,
    /// A tag at each end.
    Tags,
    /// Nothing.
    Hidden,
}

/// Issues #862 / #448 — the content control (or legacy form field) the
/// selection is in, innermost first ([`crate::Event::SelectionChanged`]
/// `control`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct ControlState {
    pub kind: ControlKind,
    /// `w:alias` (a legacy field: its name); empty when it has none.
    pub title: String,
    /// `w:tag`.
    pub tag: String,
    /// The content, for [`crate::Command::SetControlValue`] `at`.
    pub range: LogicalRange,
    /// The content's rectangles, one per line, in the coordinates of
    /// `SelectionChanged.rects`; an empty control has one without width.
    pub rects: Vec<Rect>,
    /// Around whole paragraphs: the frame runs to the text margin.
    pub block: bool,
    /// The content is the placeholder.
    pub placeholder: bool,
    /// The content cannot be edited: by the control's own lock, or by that of
    /// a control around it.
    pub content_locked: bool,
    /// Issue #1045 — neither can the table the selection is in: such a
    /// control is around the table.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub table_locked: bool,
    /// The control cannot be deleted.
    pub control_locked: bool,
    pub appearance: ControlAppearance,
    /// `w15:color`: the frame's colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub color: Option<Color>,
    /// The paragraph reads from right to left.
    pub rtl: bool,
    /// The reply to a click that hit the content itself (not the empty
    /// part of the line beside it): a check box is ticked by it.
    pub clicked: bool,
}
