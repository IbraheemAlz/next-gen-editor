---
paths:
  - "crates/layout/**"
  - "crates/render/**"
  - "crates/text-pipeline/**"
  - "crates/format-pdf/**"
  - "crates/engine-wasm/src/**"
  - "ts/public/fonts.json"
  - "tools/harness-fonts/**"
  - "packages/core/src/*ont*"
  - "tools/visual-diff/**"
---

# Render / layout rules

Phase 3 invariants for the box model, the Canvas2D backend, and PDF export.

## Coordinate spaces

- The box tree is `PageBox → ParagraphBox → LineBox → VisualRun →
  PositionedGlyph`. Every box's `origin` is **parent-relative**. Absolute
  positions are reached by accumulating down the tree:
  `page.margins + para.origin + line.origin + run pen + glyph.x_offset`.
- `layout_paragraph` owns **all** geometry. Line stacking (`origin.y`) and the
  alignment offset (`origin.x`) are baked into `LineBox.origin` — the renderer
  is a pure traversal and never re-derives alignment.
- `PositionedGlyph` stores advances/offsets only, no absolute `x`; position is
  the run pen plus the cumulative `x_advance`. The pen advances for glyph id 0
  (`.notdef`) too, even though it is not drawn.
- Issues #359 / #104 / #249 / #852 — a run shows ONE of its two sets
  (size, weight, slant, family), picked by its mark in engine-wasm
  (`StyleContext::run_face`, `text-model.md`); the `StyleSpan` holds that
  one. `push_run_spans` makes a run's spans, one per font its characters show
  (issue #415, `docx.md`). Only DrawingML text, which has no mark (a chart's
  labels), still
  carries a second set (`StyleSpan::cs`). `build_line` and the width probe
  segment by script AND complex-script class (`segment_by_script_class`)
  and shape each piece with `StyleSpan::face_for(complex)` — keep the two
  in step, and never read `span.px_size` / `span.bold` /
  `span.font_family` directly for a piece.
- **A line's text has ONE shaping plan (issue #701).** `build_line`
  (per BiDi run) and the width probe `measure_text` both shape through
  `shape_stretch`: `plan_pieces` cuts the stretch at every script-class
  change, style-span boundary and own-piece object (formatting units),
  then consecutive text pieces with the same shaping inputs — script
  class, resolved face, size — shape as ONE buffer (`shape_group`) and are
  split back into one `VisualRun` per piece by cluster. Colour,
  decorations, highlight, faux synthesis and baseline shift are paint:
  a seam between them never changes a glyph (`كتاب` with a red teh keeps
  its joined forms, `لا` still ligates — the ligature takes the colour of
  its cluster's first character). A cluster straddling a seam belongs to
  the piece its first byte is in; a seam INSIDE a grapheme (a haraka
  painted apart from its letter) shapes at character cluster level so the
  mark keeps its own run, colour and attachment. Where the face or size
  really changes, each buffer gets the rest of the stretch as
  pre- / post-context (`text_pipeline::ShapeContext`) so Arabic letters
  keep their joining forms (a face's `calt` cannot see across). Never
  shape a piece with a bare `shape_text` call in layout again.
- **The language of a text is a shaping input where its face has letters for
  it (issue #1454).** `<w:lang>` lands on `SpanFx::language` / `language_cs`;
  `LoadedFont::with_forms` says `None` for a language the face draws like any
  other, so buffers and plans part only where the letters differ. A word is
  set in the language it begins in (`plan_pieces`): a change inside it parts no
  letters. `text_pipeline::language` names the languages; Arabic is not one, its
  letters are what a font sets untold, and a font that gives the Turkish ş a
  comma (Caladea) is not asked for them.
- **Hidden text never reaches the composer (issue #857).**
  `materialize_span` marks a hidden span (`StyleSpan::fx`,
  `SpanFx::hidden`); both composers lay out the text a reader sees
  (`layout::hidden::Shown`) and the finished box gets its STORED offsets
  back. So hidden text has no glyph, width, height, break opportunity or
  object, and no run's `source_range` covers a byte of it. Glyphs on both
  sides of a seam shape as neighbours but never merge into one
  (`SpanFx::seam`). The caret geometry gives hidden bytes to the line they
  stand on (`give_hidden_bytes_to_lines`). A paragraph hidden with its mark
  is `ParagraphBox::collapsed`: no line, no spacing, no border room.
- **Character spacing, scale and position are advances and offsets of
  shaped text (issue #855).** `engine::CharAdvanced` (`<w:spacing>`,
  `<w:w>`, `<w:position>`) lands on `SpanFx`; `layout::char_fx::
  space_and_scale` runs inside `shape_stretch`, so `build_line`, the width
  probe, justification and the caret slots read the same advances. Shape
  first, then space: the amount follows EVERY cluster, the last one
  included, Arabic letters keep their joined shapes and part with real gaps
  (no Tatweel), and no cluster is condensed past its own width. Spaced text
  outside the complex scripts shapes without `liga` / `clig`
  (`ShapeContext::no_ligatures`), or `ffi` would stay glued in one glyph;
  Arabic keeps them, some of its marks and words are drawn by `liga`. `x_scale`
  stretches advances, offsets and the glyph itself (`GlyphRun::x_scale`:
  Canvas2D fills the outline, Vello a glyph transform, the PDF the text
  matrix), never the height. A raised / lowered run adds what it reaches
  past the line AFTER the line-spacing multiple (`line_pitch::from_faces`) and
  shifts through `baseline_shift_px`. The paragraph cache key hashes all of
  it (`hash_span_style`, exhaustive).
- **What is drawn AT letters is `layout::letter_paint`, for both painters
  (#1342 / #1208 / #912):** the line under them in all 17 kinds, one or two
  lines through them, the box around them, a mark on each, and what outline,
  shadow and relief make of them. Its numbers are those of the PDF Word makes
  (8 to 48 pt letters in four fonts); on the screen Word for the web draws
  every kind of line as a plain one.
  - Neighbours with one kind of line have ONE line at one height, as thick as
    their sizes ask for on average; a pattern has the same length in points at
    every size and goes on where the colour changes (`stretches`).
  - A wave is 2 pt long. Under 8 pixels it is drawn column by column on whole
    pixels, at least 4 long and 2 deep; else, and in the PDF, as one stroke.
  - A box takes room: its line and the space inside it, in the advances where
    it begins and ends (`make_room`, in `shape_stretch`, so the filler, the
    caret and the paint agree), above and below in `line_pitch`.
  - Nothing is drawn at the blank a line was broken at, and a box closes before
    it (`end_with_ink`); the blanks a paragraph ends with have their line (people
    draw a line to write on that way). `<w:ulTrailSpace/>` asks for the underline
    there too (#1483, `LetterFx::blank_lined`).
  - Marks and boxes make a line higher only by what the line spacing does not
    already leave (`LineRoom::spare`). Letters with marks form no ligature.
- **Pairs are kerned and letters joined where the document asks (#912,
  measured in Word's PDF).** `engine::Typography`: `<w:kern>` (from which size
  on), `<w14:ligatures>`; `SpanFx::{unkerned, unjoined}` hand it to the shaper,
  for scripts outside the complex ones only (Arabic always joins and keeps lam
  with alef). Signs behind a Latin word in Arabic text are such text, read from
  right to left: there kerning is switched off letter by letter
  (`shape::PAST_EVERY_TEXT`, #1449), or rustybuzz 0.20.1 answers in the wrong
  order. A FILE that says nothing means neither
  (`Typography::OF_SILENCE`, laid under its styles by
  `word_defaults::complete_run_defaults`); text no file speaks for has both.
  The number of a note follows its text (`shape_mark`); the numbers of lines in
  the margin are never kerned (`decor.rs`). The filler adds the pair a space
  makes with the letter behind it (`Probe::joint`): the line is painted so.
  Word's Arial, Times New Roman and Cambria have no ligatures: a face that
  stands in for them must have none in `liga` either (tested).
- **Letters are drawn out for `w:jc` `lowKashida` / `mediumKashida` /
  `highKashida` and nothing else (#1271, read from Word's own PDFs:
  `tools/layout-compare`, `justify-arabic`, `justify-strokes`).** `both` moves
  the spaces, in Arabic as in Latin text. The three differ in how full a line
  gets before it wraps (`Alignment::fill`: 100, 90, 80 %; none squeezes), not in
  who gets what: which joint, in which turn, says
  `text_pipeline::justify_kashida::joint`, how much the table in
  `layout/src/kashida.rs`. A joint is a JUNCTION of shaped clusters, read off
  ALL their characters, never inside a lam-alef (#700). It is opened by SHAPING
  the line again with a stroke in the text (#1225): beside a stroke Amiri draws
  other letters, and one laid over its own joint crosses them. Strokes are
  `synthetic` glyphs: no text, no caret stop, part of their letter in the PDF.
- **`distribute` (#1271, measured) fills every line, the last one too**
  (`layout::justify::spread`): the spaces take half their width, then every two
  neighbours alike. Arabic letters and all text of a right-to-left run stay
  together; a line in one piece is centred. Whoever asks for a WIDTH only (table
  columns, `tcFitText`) lays out with `StyleContext::measuring`: there it is
  `both`, or the text would be as wide as the endless line.
- **A run's formatting has ONE fold (issue #558).** `docDefaults <w:rPr>
  → pStyle chain <w:rPr>` (`StyleContext::run_base`) `→ the character
  style the run names, else the default one → the run's own span`:
  `StyleContext::text_style` / `engine::StyleCascade::text_style`. The
  character level TOGGLES bold, italic, strike, caps and small caps (issue
  #801, `docx.md`): it is no plain `merged_with`. Span materialization, the paragraph
  mark (an empty line's pitch, the mark on a last line),
  hyphenation and the caret / toolbar read-back all go through it — never
  `run_base.merged_with(span)` by hand. The paragraph cache key hashes the
  default character style and the folded definition of every one the
  paragraph's runs name.
- **Line composition (issues #702 / #703 / #706 / #760 / #761 / #767).**
  `layout::line_fill::LineFiller` is THE greedy filler: `compose_width_lines`
  and the float-wrap composer both fill their lines through it (never add a
  second accumulation loop), so these rules hold for both. Where a line may
  end says `layout::line_opportunities` alone (table columns ask it too):
  UAX #14 and behind every ordinary space, also in front of a mark ("word !",
  #1311: Word's rule, `text_pipeline::break_opportunities`; a no-break space
  holds the two together), but the number of a note stays with the word in
  front of it.
  (1) White space a line ends with HANGS (#702): a segment fits when its
  INK does (`segment_fits`), the alignment offset and the justify target
  use the ink (`hanging_advance` → `alignment_origin_x(.., hang, ..)`,
  `justify::justify` ends its text there), a wrapped line hangs all of
  it, the last line / a line before a soft break only what overflows; an
  RTL line's hanging space is its visually LEFTMOST part (UAX #9 L1), so
  its origin sits `hang` left of the aligned ink. The glyphs stay (caret,
  hit-testing). (2) A forced in-word break lands only on a
  `probe::Stop::cut` (#703): a grapheme-cluster boundary that starts a
  shaped glyph cluster and does not part lam from alef; and a line
  committed while a segment is placed re-tests the rest of that segment
  on the fresh line — never defer it into the next segment's measurement
  (that cut the next word mid-word in every narrow cell). (3) Every line
  is reordered from ONE `ParagraphBidi` per composition (#706), made of the
  text and the marks of its runs (`ParagraphBidi::of_runs`, #852) — never
  call `analyze_bidi` on a line's text. (4) Every line is broken,
  justified and aligned in ITS width (#760): `LineWidths::avail(i)` =
  content width − `first_line_offset_px(i)` of the line's ABSOLUTE index
  (soft-break lines counted; a #460 fragment that does not start the
  paragraph has no first line). The fit test, the soft-hyphen and
  automatic-hyphenation probes, the forced break, `justify::justify`, the
  alignment offset, the empty paragraph's line and the float-wrap
  composer's first band all read it — never `cfg.max_width` or the bare
  content width. (5) The width probe measures what is painted (#767): a
  text glyph's advance is `text_glyph_advance` in both `build_line` and
  `measure_text` (an in-line picture / text box its reserved width, a
  floating object 0), and a forced break that reaches the end of a
  segment's ink takes the whole segment (the picture overflows alone, its
  space hangs). Letters kerned or joined across a break count
  (`Probe::advance`, #704), across a space too where the face does that
  (`Probe::kerns_spaces`: Amiri; Word fills its lines so, #108). (6) Automatic
  hyphenation offers the WHOLE word's points
  (#761): the word starts where its letters do — before `seg_from` when an
  earlier line hyphenated it — and only points past `seg_from` qualify. (7)
  `both` stretches U+0020 and nothing else (#603,
  `break_rules::is_justify_space`, the ONE predicate for the shares of a
  Latin and of a mixed line): a no-break, em or ideographic space keeps its
  width, and a Latin line without a U+0020 is not stretched. The same spaces
  are SQUEEZED when that takes one more word on the line (#1241, measured on
  2,800 line ends; compatibility mode 15): each by at most a quarter, and by
  less than half of what it would gain without the word
  (`break_rules::takes_by_squeezing`, the last line too). Spaces of different
  widths share the room of a line by their widths up to half of them, the rest
  alike (`break_rules::SpaceShares`, #1363, measured). `word_line_ends_tests`
  holds Word's own line ends, of Arabic text too (#108). A soft break
  (U+2028, `<w:cr/>`) stretches the line it ends like a wrapped one, unless
  `<w:doNotExpandShiftReturn/>`
  (`DocumentSettings::do_not_expand_shift_return`); what a break character
  does to the lines around it is `ParagraphConfig::breaks`
  (`layout::BreakRules`), built by `StyleContext::break_rules` and part of
  the paragraph key.
- **Tab stops have ONE model, `layout::tabs` (issues #639 / #807 / #808 /
  #881 / #882 / #884).**
  The filler resolves each tab WHILE it fills the line (`TabRules::reach`,
  from the line's own frame `LineWidths::frame(i)`) and records it
  (`PlacedTab`); the tab pass (`apply_placed_tabs`) only turns the records
  into advances. Never resolve a stop a second time, and never measure a tab
  as a glyph. Positions run from the leading MARGIN along the reading
  direction (right-to-left mirrors). (1) The next stop is the nearest custom
  stop past the pen — a hanging indent is one more left stop at the start
  indent, for the tab behind a list number too — and only when none is
  ahead the next multiple of `<w:defaultTabStop>`.
  (2) Automatic stops reach up to the trailing indent, custom ones up to the
  trailing margin; an aligned stop past the margin is a right stop at the
  indent. (3) With no stop in reach the tab starts the next line; already
  first there, it takes the whole line. (4) A line never ends between a tab
  and the word behind it (#884): a word that does not fit takes the tab
  along, however long it is, and is cut behind a tab that opens its line;
  the text in front of the tab stays. (5) An aligned tab gives way to its
  text; only text behind the last tab is justified. (6) A decimal stop
  aligns the first number's decimal sign, `1,234.50` at the point (#881,
  `integer_end`): the sign is `DocumentSettings::decimal_sign`
  (`<w:decimalSymbol>`, else the default text language's), asked through
  `StyleContext::decimal_sign` and carried by `TabKind::Decimal`; never
  compare with a literal `.` or `,`. (7) In a table cell a decimal stop that
  is the paragraph's ONLY custom stop takes its lines without a tab
  character, wrapped and empty ones too (#882): `StyleContext::in_cell` says
  "cell", `tab_stops_to_layout_px` marks the stop (`leads`), and
  `TabRules::leading` opens each line with it; the line carries that room
  itself (`ComposedLine::lead`, no glyph has it), so alignment, justification
  and the caret of an empty line go through `text_origin_x` / `blank_lead`.
  ECMA-376 defines (1); the rest is Word's print rendering, pinned by
  `word_tabs_docx` in `tab_layout_tests` and by `word_tab_wraps_docx` /
  `word_number_cells_docx` in `tab_detail_tests`. The grid is
  `DocumentSettings::default_tab_stop_twips` (720 when absent, 1..=31 680),
  scaled by `StyleContext::default_tab_px` into
  `ParagraphConfig::default_tab_px` at every place that builds one, and
  hashed by `paragraph_layout_key` (the table key reaches it through that),
  which hashes the stops as LOWERED (`tab_stops_to_layout_px`), not as stored.
  `bar` and `clear` are no stops. A bar is a black half-point line over the
  whole height of its paragraph, its own spacing included, under the text
  (#880, measured): `ParagraphBox::bars`, stamped with the other decorations
  and lowered by `layout::paragraph_decor` (`bar_tabs::bar_lines`) for the
  display list and the PDF alike.
- **Paragraph direction has ONE resolution (issues #195 / #552 / #731).**
  `paragraph_base_direction(p, styles, base)`: the paragraph's own
  `props.direction` (the reader folds style chain + `<w:docDefaults>`
  into it — for a paragraph naming no style, or an undefined one, the
  chain of the DEFAULT paragraph style, `Normal`, issue #556), else what
  its APPLIED style's cascade declares (`StyleCascade::direction`: for a
  paragraph whose props were never cascaded — an HTML paste, a seed page
  — `Normal`'s `<w:bidi/>` for one naming no style, never `Normal`'s for
  one in a style outside `Normal`'s family), else the layout config's
  base, which the shell sends LTR (`App.tsx`,
  `RenderConfig::shell_default`). **Never the paragraph's text (issue
  #731):** Word does not infer a paragraph's direction from its content
  — a paragraph read from `.docx` with no `<w:bidi>` in its chain is LTR
  whatever script it holds (there is no first-strong step). Layout
  (`resolve_base_direction(p, cfg, sctx)`), the caret / toolbar read-back
  (`paragraph_direction_at`), the picture rects and the a11y mirror
  (`A11yDirs`) all call it; the paragraph cache key hashes its answer.
  `Engine::document_direction()` (`document_base_direction`: an unstyled
  paragraph's answer) is the DOCUMENT's direction
  (`SelectionChanged.direction`). Never hard-code a fallback direction or
  read `layout_cfg.base_direction` raw for a paragraph. It says which of
  Left and Right leads on in the text too, out of a table cell as well,
  whichever way the TABLE runs (`Engine::arrow_step`, epic #555).
- **Auto-direction is a WRITE-time decision (issue #731; owner decision
  2026-12-23: Google Docs' behaviour for Arabic typists — Word for the
  web leaves such a paragraph LTR — stored as `<w:bidi/>` so Word shows
  the same paragraph).** Text that
  lands in a paragraph holding no letter (white space, signs, digits and
  inline objects decide nothing: `(ملاحظة)`, `1. بند`, #1245) with no
  direction of its own makes it
  EXPLICITLY RTL (a direct override, the toolbar's `set_direction`, same
  undo step) when the text's first strong character is RTL — ONE rule,
  `typed_text_direction`, at every door: `InsertText` (body, stories, the
  Phase-1 append; an IME commit and a one-line paste are `InsertText`s),
  the multi-line `PastePlain` line by line as if typed with Enter between
  (`multiline_typed_direction`), `PasteHtml`'s landing paragraph, the
  `RenderPage` seed (`seeded_document`). The
  saved `.docx` carries `<w:bidi/>`, so it reopens — in Word too —
  identically. A paragraph that holds a letter or has a direction (read from
  a file, set on the toolbar, copied by Enter) is never flipped; Latin
  text decides nothing. `.txt` / `.html` opens stamp every paragraph
  (`stamp_auto_directions`, #339); a `.doc` never (its paragraphs say
  their direction). The HTML writer (#714 `push_paragraph_attrs`) spells
  the RESOLVED direction as `dir` once per paragraph element (own, else
  the applied style's — never the text's), so a copied RTL paragraph
  pastes RTL; pasted HTML without `dir` follows the target's cascade
  (#714 `HtmlTarget`) and only the paragraph the paste lands in takes the
  typed rule.
- **List indents are logical (issue #778).** A numbering level's `w:ind`
  start / end land in the layout START / END slots in both directions
  (`Paragraph::shown_indent`, no RTL swap): `layout_paragraph` ends an RTL
  line `indent_start_px` from the right edge, and `layout::marker` places
  the number along the reading direction, so an RTL item is indented from
  the right with its number right of its text. Never re-introduce a
  per-direction slot swap for list indents.
- **A page's margins have ONE per-page resolution (issue #354).**
  `layout::Margins::for_page(page_number, mirror)`: under
  `<w:mirrorMargins/>` (`DocumentSettings::mirror_margins`, switched by
  `Command::SetPageSetup`, issue #610;
  `Paginator::with_mirror_margins`) an even-NUMBERED page (the
  formatted number, `pgNumType` restart included — the even / odd band
  parity) swaps its section's left / right margins. It is applied where
  a `PageBox` is minted (the paginator's flush, the Even/Odd-page filler)
  and nowhere else: body, bands, note bands, columns, floats, page
  decor, paint, PDF and hit-testing read `PageBox::margins`. Never swap
  on a call site; flag off is geometry-identical. The formatted number
  itself is `engine::PageNumType::number` (issue #732: saturating), for the
  stamp and the PAGE fields alike. A section without a restart goes on from
  the page in front (`Paginator::finish_counted`), a CONTINUOUS one from the
  page it shares (`continue_page_numbering`, issue #927): the sheet count is
  never a page number.
- **Which side of a sheet a section opens on is ONE rule (issues #74 /
  #876).** `section_start::SheetSides::blank_sheet_before` (engine-wasm)
  puts an EMPTY sheet in front of an `evenPage` / `oddPage` section on the
  wrong side and, in a two-sided document (`<w:mirrorMargins/>` or
  `<w:evenAndOddHeaders/>`), of any section whose first number has the
  parity of the page in front (a restart). The sheet takes the number it
  skips, has no bands, text or page decoration (`blank_sheets`), and
  counts: NUMPAGES is stamped over the whole document
  (`layout::stamp_page_count`), not per section. A section without a
  restart goes on from the NUMBER of the page in front, never from the
  sheet count.
- **An exact margin does not move (issue #872).** `<w:pgMar w:top>` /
  `w:bottom` below zero is Word's "Exactly": `Section::page_geometry()` gives
  the distance, `Section::exact_margins()` says which edges are exact, and
  the paginator's `header_intrusion` / `footer_intrusion` are 0 there, so a
  taller band prints over the text instead of moving it. Where a page's body
  starts and ends is `PageBox::body_top()` / `body_bottom()` (the edges are
  stamped on `PageDecor::exact_margins`): the header / footer click zones
  read it too. Never add a band's height to `margins` on a call site.
- **A drawing of a band that reaches into the body is clicked like its band
  (#602, not measured): `layout::band_drawings`.** A place below the header
  belongs to it only where its drawing is what stands there: in front of the
  band's text (`FloatLayer::BandFront`, a watermark never), filled (an outline
  is looked through), not around the whole text area, and only above and below
  whatever of the body crosses it, which lies over it.
  Read with the page's facts, sent as `Painted.band_drawings`, asked by
  `headerFooterZoneAt(page, point)` behind the margins: the ONE zone question of
  clicks, drags and dropped files.
- **A section's columns have ONE resolution (issue #460).**
  `engine::ColumnLayout::resolve(spec, text_width, scale, rtl)` turns the
  `<w:cols>` model (`ColumnSpec`: `count` / `gutter_pt`, and with
  `w:equalWidth="0"` the `<w:col w:w w:space>` list `cols`, fitted
  proportionally to the text area; `separator` = `w:sep`) and the
  section's `<w:bidi/>` (`Section::bidi`: logical column 0 is the
  RIGHTMOST) into bands; `ColumnLayout::column(i)` is THE "column i x +
  width", text-area relative (so mirrored margins move the columns with
  the text area). The paginator resolves it (`set_section_columns`) and
  stamps the page's `PageDecor::columns` regions at flush; every later
  reader goes through `PageBox::column_band_of(block)` — floats'
  `relativeFrom="column"`, the engine-wasm click bands, the `w:sep` rule
  (`ColumnRegion::separator_rules`, scene + PDF). Never re-derive
  `(width - gutters) / n`. A paragraph fragment entering a column of
  another width is re-laid at that width (`layout::ColumnReflow` →
  engine-wasm `BodyColumnReflow`, `layout_paragraph_fragment`; verified:
  the fresh box must cover exactly the fragment's bytes, else it keeps
  its lines); equal columns never re-lay. A table keeps its widths and its distance from the column's LEFT edge
  wherever it goes on (measured in Word, #721). Sections that share a page: see
  `sections-and-notes.md` (#1003).
- **A column break is a character of its own (issue #871):** U+000E
  (`engine::text_input::COLUMN_BREAK`), read from and written to
  `<w:br w:type="column"/>`; as a line break an edit lost it. The composer
  ends the line at it like at U+2028. Only the body moves on:
  `engine-wasm/src/column_breaks.rs` cuts the laid-out paragraph there and
  calls `Paginator::force_column_break` (the next column; from the last or
  only one, the next page), and the column balance leaves a section with one
  as the flow placed it. In cells, notes, text boxes and bands it ends its
  line and nothing else.
- **A drop cap stands on its paragraph's leading side (issues #328 / #865).**
  `DropCapCarry::cap_x` is its one place: `drop` at the paragraph's indent
  from the column's leading edge (the right one for right-to-left text) with
  the text's cutout beside it, `margin` outside that edge. An alignment moves
  only the text. The letter's line IS its frame, as wide as
  `DropCapCarry::reach` and as high as the lines it stands beside: clicks,
  arrow keys and the selection read that box, never the line box of so
  large a letter (#1047). The letter STANDS on the baseline of line `w:lines`: Word
  lowers it there with `w:position`, so that shift is part of the way, never on
  top of it (`into_frame`). A page break before either paragraph is before both
  (#992), and the paragraph's automatic gap is the frame's. Beside a text of
  fewer lines the letter hangs from the first line's capitals
  (`DropCapCarry::place`) and the lines behind the text run beside it (#983):
  `layout::dropped_letter` knows how deep the letter reaches though its box has
  no height, the wrap loop cuts what follows as a floating object does, a table,
  another letter and the endnotes begin below it. A paragraph that would fit there
  only uncut goes to the next column or page (`WrapCutout::MOVES_ON`), or it would
  come and go with every pass. The letter stands whole on its page or goes to the
  next one with its text (#1192, measured). A command makes the letter as large as reaches from the first line's
  capitals to the last baseline (`Engine::drop_cap_size`): the column's real
  lines, without the paragraph mark, which is in the taller Arabic face in a
  right-to-left paragraph.

## Font substitution and line pitch (issue #329)

- `FontStack::resolve_family` matches a document's family before the
  per-script fallback: exact id → name (id key or the face's `name`-table
  family, `family_key`-folded) → `text_pipeline::SUBSTITUTIONS`, keyed by
  (family, `ScriptClass`) — Arial Latin is Liberation Sans, Arial Arabic
  is Noto Naskh Arabic. A substitute must cover the class. Add rows to
  the table (and the face to `fonts.json` `substitutes`), never a special
  case in layout; `every_shipped_substitute_resolves_through_its_name_table`
  pins the shipped faces against it.
- **The per-script default is declared, never inferred from face ids
  (issue #472).** A run that names no family (or one nothing resolves)
  takes `FontStack::resolve`'s per-script default: the stack's explicit
  **priority** for the script (`FontStack::with_priority(script, &[ids])`,
  loaded faces that cover the script, in declared order), then the
  id-sorted covering faces, then the fallback chain (the primary face,
  then every face by id). Without a priority a dual-script face wins by
  name: Amiri (`amiri` < `liberation`) used to shape the interactive
  editor's Latin text with Amiri's glyphs. Every consumer declares the same
  table: the shell sends `ts/public/fonts.json` `defaults_by_script`
  (`latin: [liberation]`, `arabic: [amiri, noto-naskh]`, `common:
  [liberation]`) as `Command::SetFontPriority` after the boot fonts load (and again after a
  recovery, which wipes the engine's font setup with its font map);
  `tools/harness-fonts` declares it as `DEFAULTS_BY_SCRIPT` (a unit test
  pins the two together) and registers its faces under the manifest ids,
  so no id has to sort a particular way. Build every engine-side stack
  through `Engine::font_stack` (it applies the declared priority) — never
  a bare `FontStack::from_faces(self.fonts.clone(), …)`. The script's
  priority also orders faces that answer to ONE family name in
  `resolve_family`; a substitution row's own family order stays the
  document's mapping and wins over it. The shell's Latin default is also
  its seed face (`cfg.font_id`, the fallback root), so scripts the stack
  does not specialise take it. `Script::EastAsian` (Han, kana, Hangul,
  Bopomofo, issue #415) is a class like Latin and Arabic once ONE loaded face
  has such letters (a host's: none is shipped); before that its text stays in
  the run's font, whose line height it has.
- **ONE walk order for "which face?" (issue #490).** `FontStack::walk_order`
  (the script's explicit priority, then the id-sorted covering faces, then
  the fallback chain) is the only place that order lives: `resolve_detailed`
  takes the FAMILY of its first face whose family has a regular face (issue
  #707, below), `resolve_cluster(text)` the same over the faces that map all
  of the text (issue #790), `resolve_covering(ch)` (the list-marker glyph
  fallback, the stand-in) the first one whose cmap has the glyph, walked for `script_of(ch)` — a bullet
  or a digit is `Script::Common`, so the **`common`** default
  (`defaults_by_script.common`, declared explicitly since #490, also in
  `harness_fonts::DEFAULTS_BY_SCRIPT` and in `corpus-native`'s
  `register_editor_fonts`) decides it, a letter its own script's default.
  A glyph the declared defaults lack still comes from the first covering
  face of the id-sorted tail (primary face first); a glyph only one face
  has comes from that face whatever the order. Never reintroduce a second
  hand-rolled walk over `fallback_chain` / `by_script`.
- **A bold / italic run resolves its FAMILY first (issue #707).** Word's
  order, for every branch of `FontStack::resolve_detailed`: the family (the
  run's own when it resolves — an exact id names its face's family, a name
  or a substitution row picks among the faces answering to it — else the
  script's default family from `walk_order`), then the face of THAT family
  closest to the weight / slant (`closest_style`: no style the run does not
  ask for, the weight before the slant, the nearest `usWeightClass`), then
  faux synthesis of what it lacks. A family is the faces sharing a
  `name`-table family (`FontStack::families`), so a host's
  `LiberationSans-Bold.ttf` serves bold Liberation text under any id. Never
  take a face of another family for being bold or italic (that changed the
  text's family and shaped `.notdef` for a script it lacked); an exact id
  never loses a style its own face has. Issue #709 — an exact id or a
  name matches only a face covering the piece's script (its probe), like
  a substitution row: Arabic text in a run named "Liberation Sans" takes
  the Arabic default family. The line-fit probe (`layout::measure_text`)
  shares `shape_stretch` with `build_line` (#701), so it resolves with the
  span's weight / slant too — a real bold face has its own advances.
- **Bold and italic letters are files of their own, loaded when text needs them
  (issue #474).** `fonts.json` `styles` on a family's row; their ids
  (`liberation:bold-italic`) hold a colon, so no family a document names
  matches one, and none is fetched at boot. A place that picks the face of a
  text run goes through `layout::text_face`: a style the family's face lacks
  is reported like a missing character (`MissingGlyphs.styles`, once per
  document and set of loaded faces; an opened document is read whole, so an
  export waits for far pages too), and the registry loads what the family
  ships, all of one report with ONE repaint. A style nobody ever drew (the
  italic of Noto Naskh, Scheherazade New and Selawik) stays slanted
  (`synth::slant` leans a row by parts of a pixel: by whole ones a stem was a
  staircase, #900). A new file comes in with `tools/style-fonts`. Cairo has its
  styles in its one file (`own-fonts.md`).
  - A style file never draws a character its regular face lacks
    (`FontStack::walk_families`): two Liberation italics have private-use
    signs, and a page must not depend on which file came first.
  - What a user reads (the font box, the replaced fonts) is the family:
    `FontStack::regular_face`, never the id of a style file.
  - The font lists have the names people know from Word (`fonts.json`
    `stands_for`, on the face with the same widths; `harness-fonts` compares
    them with the engine's table), and text gets that name. What draws the font
    at the caret comes with the caret (`BridgeFontSources.*_stand_in`), all of
    the document with `MissingGlyphs.substituted` when an edit brings a font.
  - A family that no loaded face is of is named the same way
    (`MissingGlyphs.families`, issue #1196): a font of the list that the boot
    does not load (Cairo) comes for a document, a paste or a watermark that
    names it (`namedFaces`), and again after a crash.
  - `tools/harness-fonts/tests/style_faces.rs` checks each file against its
    regular face (family, characters, line height). The page images load the
    same files (`ts/src/harness/case-styles.ts`); the native harnesses have
    regular faces only.
- **Symbol-font code pages have ONE table (issue #730).** Word draws its
  default bullet as `lvlText` U+F0B7 in `Symbol`, a tick as U+F0FC in
  `Wingdings`: a private-use code (`U+F000 + code`) or a bare byte that means
  something only through the symbol face's code page, and the editor ships no
  such face. `text_pipeline::symbol_fonts` (`SymbolFont`: Symbol, Wingdings,
  Wingdings 2, Wingdings 3; recognised through `family_key`) is the ONLY
  place that says which Unicode character a code stands for — Adobe's
  Symbol table and Unicode L2/12-368 (WG2 N4384) for the Wingdings pages,
  plus `WINGDINGS_BULLETS`, the ten bullets Word's gallery offers as the
  older, widely drawn character instead of the astral / recent one Unicode
  encoded them as (an entry equal to the table is dead: a test pins it).
  Never add a second table or a per-font special case. It is applied where a
  glyph is RESOLVED or text is READ, and never to the stored text (the
  `.docx` round trip stays byte-identical): the marker resolvers stamp
  `Paragraph::resolved_marker` already mapped (`engine::numbering::
  marker_in_font`, in `render_marker`, from the level's
  `LvlDef::marker_font` = `<w:lvl><w:rPr><w:rFonts>`; the regenerated
  `numbering.xml` writes it back), `<w:sym>` goes through
  `engine::run_content::symbol_char`, layout shapes a run in a symbol font
  NO loaded face answers to (`Resolved::matched` is `None`) one code at a
  time as a `shape_symbol` piece of its own (`unloaded_symbol_font` /
  `symbol_piece`, in `build_line` AND the `measure_text` probe — keep them in
  step; the stored bytes stay the run's `source_range`, so carets and hit
  tests address the text), the a11y mirror, the caret's reading, the
  clipboard's plain text, a `.txt` file and the entries of a contents table read
  through `HiddenText::displayed` / `run_content::displayed_run_text`, which
  take the font of the WHOLE cascade with the page's own `font_stretches`
  (issue #766, `engine/src/symbol_text.rs`; never a run's own formatting, and
  in a cell through `reading_at` / `reading_layers`), and PDF text extraction reads
  `VisualRun::reads_as` (set by `shape_symbol` for a `<w:sym>` and for a
  symbol piece; `format-pdf` `text_map::run_clusters` makes it the cluster's
  exact text, issue #764). A mapped character no loaded face draws
  paints the visible stand-in U+25A1 (`symbol_face`; a marker is shaped like
  text), never nothing — the boot faces draw • ▪ ● ■ □, the Dingbats come
  from the on-demand symbols face (#763). A symbol face that IS loaded shapes
  the text as stored.
- **No character is ever blank (issues #861 / #790).** A text piece whose
  face answers with glyph 0 goes through `layout::glyph_fallback`
  (`fill_gaps`, called at the end of `shape_stretch`, so `build_line` and
  `measure_text` agree). Per GRAPHEME CLUSTER, never per character: another
  loaded face that has ALL of it draws it
  (`FontStack::resolve_cluster`: the one walk, then the family's closest
  weight / slant; neighbours of one face shape as one buffer with the
  stretch as pre / post context, so Arabic joins across the seams); else a
  base some face has keeps its glyph and the rest is a box; else ONE visible
  stand-in U+25A1 at its own advance. Symbols and note marks take the same
  lookup (`symbol_face`). `text_pipeline::needs_glyph` is the ONE list of
  characters that are not meant to be seen (controls, white space, the
  inline-object characters, every default-ignorable: ZWJ, variation
  selectors, bidi controls, soft hyphen) — they never get a box and never
  decide a face. The text itself never changes: carets, Backspace,
  clipboard, a11y, save read the document, PDF extraction writes the
  cluster's `/ActualText`, and the export report counts the clusters not
  drawn (`PdfWarning::MissingGlyphs`). A borrowed glyph or a box carries the
  run's own face as `metrics_font`: it never makes a line taller. A piece
  without glyph 0 never enters the module, so covered text is
  glyph-identical.
- **Both signs of a pair have one font (issue #1489).** Brackets and quotation
  marks (`text_pipeline::is_paired_sign`) come from the font their run names,
  also among Arabic letters another font stands in for: `plan_pieces` cuts them
  out (`signs_apart`). Where only an Arabic font stands in (Traditional Arabic),
  from that one. A full stop stays with its word; a sign the stand-in lacks
  comes from the font of the run too (`GapContext::named`).
- **A big face loads when a character needs it (issue #763).** Never at boot
  and never from a hand-kept list: `fonts.json` `on_demand` rows carry the
  face's EXACT character map as `ranges` (`cargo test -p harness-fonts`
  checks it, `NGE_UPDATE_FONT_RANGES=1` rewrites it). Every place that paints
  the stand-in names the characters (`layout::missing_text`, a thread-local
  set like the degradation notes); an opened document is read whole once
  (`Engine::read_document_glyphs`: every story and text box a reader sees),
  so far pages and a PDF export do not wait for a scroll. A formula is read
  by its own rule: with no math face loaded it asks for that face and names
  nothing, with it only what neither it nor a text face has. The worker
  drains them BEFORE each reply
  (`Event::MissingGlyphs`, each character once per document and set of
  loaded faces: `LoadFont` starts over) and `createFontRegistry` fetches the
  first face left to ask that declares each (`planOnDemand`) and sends a
  `REQUEST_PAINT` as each arrives (ticks do not wait for emoji); the
  worker re-broadcasts the selection after it. A face is asked for once per
  engine (`reset()` on recovery), so nothing loops; one that cannot be fetched
  (an error, or a minute without a byte: `fetchFace.ts`) passes its characters
  on to the next.
  `registry.settled()` is what an export awaits (the face for formulas is one
  of its loads). While faces for text are still arriving (boot, a recovery)
  no other face is fetched: the next one to arrive may have the character, and
  its arrival voids the reports before it. What no face has is
  `registry.unavailable()`, told by the `missing-font` notice of
  `RecoveryBanner`, which names the script (`missingFontNotice.ts`). The
  report of a new document or face comes right before that reply and is
  complete (the document is read again after every `LoadFont`), so the list
  never keeps what a face settled, and it is published only while no face is
  on its way. A new place that paints a stand-in must call `note_text`.
  Declared after Liberation in `defaults_by_script.common`, the symbols faces
  move nothing the boot faces draw
  (`the_on_demand_faces_add_dingbats_and_move_nothing`).
- **Colour emoji are pictures of a colour face (issue #861).** ONE rule says
  which grapheme cluster is an emoji: `text_pipeline::emoji_presentation` (UTS
  #51: default-emoji characters, U+FE0F, skin tones, ZWJ sequences, flags,
  keycaps; U+FE0E asks for the text look). `glyph_fallback` sends such a
  cluster whole to a loaded face with colour bitmaps (`LoadedFont::is_color`,
  `FontStack::resolve_color_cluster`) even when the run's face has a plain
  glyph for it; until one is loaded the cluster is named in
  `MissingText::emoji` and follows the ordinary rules. For everything else a
  colour face comes LAST in every walk and never answers to a family name: it
  maps digits and spaces (for its keycaps) and draws nothing for them. Text
  only it has (a plain `✔`) is a picture for now and still named in
  `MissingText::text`, so the symbols face comes: a page must not depend on
  which face was loaded first. The glyph takes no text colour, no faux weight
  / slant and moves no line. Painters read the glyph's PNG and its place from
  `LoadedFont::color_glyph`: Canvas2D composites it
  (`render/src/color_canvas.rs`, `drawImage`: `put_image_data` would cut its
  corners out of a highlight), Vello draws bitmap strikes itself, a PDF paints
  an image XObject and keeps the text in an invisible layer beside it
  (`format-pdf/src/color_glyphs.rs`; a colour face is never embedded). A new
  painter branches on `is_color` before it asks for an outline or a mask.
- **The emoji face comes in parts of at most 2 MB (issue #908):**
  `tools/emoji-font/split.py` cuts it and says how. A part has EVERY picture
  the face has for its characters, so any part with all characters of an emoji
  draws it; characters of many sequences (skin tones, ZWJ, ❤, a rocket) are in
  several parts. An emoji therefore comes from ONE part: the engine names whole
  emoji (`emoji_clusters`), `planOnDemand` fetches the first part with all of
  one, and nobody looks an emoji up character by character. Until that part is
  loaded, and for a sequence no part has, the pictures of its pieces stand side
  by side (`glyph_fallback::emoji_parts`). Never cut the face by ranges of
  characters, and never name a part in code: the first one holds what text has
  most of, the others follow from the font.
- **Line pitch has ONE model (issue #475).** Every document — read from
  a Word package or built in the editor (the seeded page, `.txt` /
  `.html` opens, the `RenderPage` harness) — lays out with Word's
  font-derived pitch (`layout::FontLinePitch`, engine-wasm
  `paragraph_line_rule`): a line is the largest `ascent + line gap` plus
  the largest `descent` of its runs' faces under
  `LoadedFont::line_metrics` (Windows Word's rule: win extent + GDI
  external leading, typo metrics when `USE_TYPO_METRICS`). What a spacing makes
  of it is `line_pitch::LineRoom::of` alone (#1231 / #1232, measured): an
  `auto` multiple puts its extra space BELOW the text (`LineBox::spare`: a
  page may end in it, never the notes begin in it), one below 1 cuts both
  sides, `atLeast` adds above, `exact` has its baseline at four fifths. White
  space (but a hard blank) counts nowhere: a line without text is as high as
  the sign that ends it, its break or the paragraph mark, which count nowhere
  else. A list number counts with its ascent alone, a picture alone takes a
  line of its run at least. A run is as high as in the font the document names
  (`VisualRun::metrics_font`): that font's clone (`metrics_from`), or its own
  numbers where no shipped face measures like it (`substitution::PUBLISHED`,
  #474 / #1288, read off Word's lines), which count without any stand-in too
  (`published_family`: text in Aptos, Word's bullet in Symbol). A cut has its
  family's (`table_name`: the longest known name its own begins with), bold
  Traditional Arabic its bold file's (`BOLD_FILES`; other bold files agree with
  the regular ones), an East
  Asian font 1.3 times what it asks for, as Word has it. A `<w:sym>` is as high
  as the font IT names, a sign, a check box typed as a character or an emoji
  its text's font does not have as Segoe UI Symbol (`glyph_fallback::SIGNS`),
  loaded or not. Only a font of the document has such numbers: one of the
  editor's own that is not loaded (`substitution::is_own`) is the default's
  text with the default's lines. Ask
  `FontStack::line_metrics(id)`, never the face behind the id. Only `exact`
  is absolute. The configured
  `RenderConfig::line_height` sets no line's pitch any more (it is the
  nominal fallback when no face can be measured), so a document typed
  here lays out identically after `SaveDocx` + reopen (pinned by the
  fuzz-native `a_typed_document_reopens_from_its_docx_with_identical_geometry`).
  Never re-introduce a per-document pitch switch.
- **What stands in for a font nobody has is Word's choice (#1288, measured:
  forty names).** `text_pipeline::stand_in` goes by what the document's font
  table (`word/fontTable.xml`) says: its one `altName`, the charset, serifs or
  not; a font it does not list is Cambria, its Arabic letters Times New Roman.
  The table comes with the document (`DocumentFonts::table`) into the ONE stack
  (`Engine::font_stack`) and is part of its fingerprint. The font is still told
  of as missing (`Resolved::matched` stays `None`).
- **Raised and lowered letters (`<w:vertAlign>`, #1288, measured: fifteen fonts,
  8 to 48 pt) never make a line higher, and alone on it they do not make it
  lower: they count with the size they are made from** (`SpanFx::line_px`; the
  small ones of small capitals too, 0.8 of the size). `layout::char_fx` alone
  knows how they look: as large as the font asks (`text_pipeline::script_scale`,
  0.65 of the text beside or 0.6), to the half point, and as far off the
  baseline (OS/2, `FontStack::script_offsets`), but no higher than the line of
  the text beside and no lower (`script_shift`); raised small capitals stand
  where the large ones do (`SpanFx::capital_px`). A
  `StyleSpan::baseline_shift_px` is therefore only the size of that text (raised
  positive, lowered negative); `TextAttrs::baseline_shift_px` is the distance.
- The rule is the Windows one on purpose (Arabic documents are authored
  there); Mac Word uses `hhea`. Word honours `USE_TYPO_METRICS` (measured on
  Aptos); `text_pipeline::fonts::word_line_metrics` is the one place.

## Canvas2D backend

- **Text is ONE image per run, over whatever is there (issue #900,
  `render/src/canvas2d_text.rs`).** `put_image_data` REPLACES every pixel of
  its rectangle and knows neither the clip nor the transform. Written letter by
  letter, each letter wiped the ink of the one before where their boxes
  overlap, and in Arabic one letter stands inside the box of the next ("لا" had
  no alef, for months, in the reference pictures too). So `merge_run` adds up
  the masks of a run, cut to the clip, and `Painted` keeps an account of
  everything on the canvas: on bare paper and on one even colour the image is
  written as it is, over anything else (an underline, a picture, the run
  before, the edge of a highlight) it is blended (`Stamp`). Whatever draws on
  the canvas tells `Painted`; the scene needs to know nothing about it. A
  line's highlights are painted before all of its letters. The proof is
  `letters_on_canvas_tests` (browser): every pixel of every mask is there. A
  reference picture proves nothing about one word: 2 % of a page is a paragraph.
- **A lost 2D context repaints on restore (issue #502).** A page canvas
  whose context is lost and restored comes back blank, and the #497
  per-canvas display-list memo would skip an unchanged page forever. The
  worker (`ts/src/engine/canvas-context.ts`, `CanvasContextWatcher`)
  listens for `contextlost` / `contextrestored` on every `OffscreenCanvas`
  it holds (an `isContextLost()` poll only where a surface lacks the
  events) and, on a restore, calls `Engine::forget_canvas_memo(idx)` (that
  one canvas; the other pages keep skipping) and repaints. Every change
  broadcasts the additive `Event::CanvasContext` (Dev HUD "Canvas context"
  row, telemetry `ERROR / CANVAS_CONTEXT_LOST`). Not a `Command`: it is a
  worker-side canvas fact, never document state. A new path that draws on
  a page canvas outside `render_document` must clear its memo the same way.
- **A page that is painted may not be shown (issue #1458).** A browser that
  starts cold can take a canvas into a store that it reads back and never puts
  on the screen: its graphics process was not up at the first letter. No event
  says so and the worker cannot see it, so the document looks at its canvases
  once the first page is painted (`ts/src/engine/page-shown.ts`, one pixel of
  each: painted paper is opaque) and sends `RESHOW_PAGES` until it is there. A
  canvas given a size, be it the one it has, gets a new store.
- **A canvas can also lose its picture without a word (issue #1390).** So
  the frame behind the loading screen (#54) and a return to the tab paint
  pages that did not change: `EngineClient.repaintPages` makes the engine
  forget what a run of canvases showed, then asks for a paint. An edit, a
  scroll and a plain `REQUEST_PAINT` go on leaving out unchanged pages.
- A clip covering the whole page is a no-op: every run intersects it, nothing
  is culled, so a full repaint is byte-identical to the unclipped path. Pure
  render refactors must keep the visual-diff goldens at 0.000 %.

## Layout self-defense (issue #87)

**An imperfect layout that terminates beats a perfect one that hangs.**
Every convergence loop in `crates/layout` (and the layout helpers in
`engine-wasm`) is bounded twice: by construction — each re-push consumes
content (a paragraph tail has fewer lines, a table continuation fewer
rows) or the oversize guard clips — and by the `layout::watchdog`
backstop, which counts *churn rounds* (the same content re-placed on a
fresh page without consuming any of it; a fresh page is the most room
the paginator can ever offer, so a repeat is a proof of non-progress)
and escalates: **(a) drop optional constraints** (keep-with-next chains,
repeated table header rows), **(b) freeze** — pin the block atomically
at the cursor, clipping, **(c) force-validate** — the page cap: append
the rest without page breaks and accept the state. Progress (a smaller
re-push, a new top-level block) resets counter and stage. A strict
switch (`Paginator::with_strict_watchdog`) turns every recovery into a
hard failure so CI catches a new loop instead of a silent recovery.

- Never add a retry / re-push / negotiation loop without a local
  termination rule *and* a `DegradeReason` for the escape hatch. The
  escape hatch must paint something; it must never drop content.
- Every degradation is reported: the paginator's notes ride
  `Event::Painted.layout_degraded` (and the synthetic side-channel).
  A degraded paint is telemetry, never a blocking error.
- **The flow is a loop and the remainder MOVES (issue #666).**
  `Paginator::push_block_inner` loops over `place_step`: each round
  places what fits and returns the rest (`Repush` — a paragraph tail, a
  table continuation, a moved block), so a block spanning P pages costs
  one stack frame, not P (the 1 MB wasm stack trapped near a thousand,
  and recovery replayed the trap). Splits move lines / rows
  (`split_paragraph_owned` is THE paragraph split, `emit_table_fragments`
  takes the table by value); only the flow items up to the first that
  cannot fit are built (`band_flow_items(lines, limit)`, the table's
  units) — the fitter never reads past it; the watchdog's attempt table
  is a hash map. The head cut off at a forced page break is a piece of
  ONE block: its first round is not re-counted and its later rounds add
  the waiting tail's lines to their fingerprint (`fingerprint_base`) —
  equal heads used to read as churn and freeze the rest of the paragraph
  on one page. Never add a recursive re-push.
- **An oversize item clips ALONE (issue #665).** On a fresh page whose
  room the first flow item (a line, or a wrap band) of a paragraph
  exceeds, only that item is pinned (`OversizeLine`); the rest of the
  paragraph continues on the next column / page (strictly shorter, so the
  loop terminates). Pinning the whole remainder stacked every following
  line past the bottom margin, never painted.
- **Balanced columns are the flow in shorter columns (issues #669 / #1056):**
  `layout/src/column_balance.rs`, see `sections-and-notes.md`.
- **A cap inside a layout FUNCTION reports through its return value
  (issue #347).** `layout::layout_paragraph_wrapped`'s defensive band cap
  (past it the remainder is composed ignoring the float cutouts) used to
  drop the wrap silently; it now returns `WrappedParagraph { paragraph,
  degraded: Some(DegradeReason::FloatWrapCapped) }` (`#[must_use]`), and
  the engine reaches it ONLY through `lay_out_wrapped`, which notes the
  reason into the sub-paginator sink (`note_layout_degradation`, so the
  strict test sink panics on it). No finite plan reaches the real cap, so
  tests force it through `layout_paragraph_wrapped_with_cap` /
  `ForcedWrapBandCap` - a new cap in a layout function gets the same
  treatment: a reason, a return channel the caller cannot ignore, and a
  forced-cap test.
  The strokes of a drawn-out Arabic line (#1159) are the other one: past
  `MAX_LINE_STROKES` the rest of its room stays white
  (`KashidaCapped`); `paragraph_cache` keeps the note with the paragraph and
  says it again on a hit, and notes and bands lay their lines out through the
  same `lay_out_wrapped`.
- **A line reads what it holds, never the rest of the text (#1160).** Text
  without a place to break is one segment: the filler asks
  `Probe::opening` whether its first letters are wider than the line and
  cuts it at once, and `char_break_fit_width` starts at the letter that
  opening names. What is at a place of the text (span, object, hyphenation
  range) is looked up in its sorted list, never searched from the front. A
  test counts the glyphs shaped (`SHAPED_GLYPHS`).
- **What is shaped once is not shaped again (#1293).** The shaper says at
  every glyph whether the text on either side of it, shaped by itself, looks
  as it does here (`ShapedGlyph::{ends_clean, begins_clean}`). `Probe::fits`
  and `Probe::cut` read widths and the places of a forced break off the
  opening and shape the last letters only, from a stop that is clean on both
  sides and `UNSETTLED` stops in front of the end. What the shaper does not
  say, and whoever changes `shape_stretch` or the probe keeps true:
  - letters join across the border of two buffers, over marks too
    (`text_pipeline::joined_across`);
  - signs are set by the first letter of their buffer: a row of dots is wider
    alone than in front of a name, so where it is cut depends on whether the
    name was in sight (`Probe::is_settled`; how far an opening looks ahead is
    not free to change);
  - beside East Asian letters a sign behind an ASCII one is Latin, and by
    itself it is not (`Probe::last_clean`, #415);
  - a text alone on its line can have fewer directional runs, and other letters
    its leading signs go by (`Probe::stands_alone`).

  The way before is kept as `probe::before`, the yardstick: `CASES=2000 SEED=7
  cargo test -p layout a_paragraph_is_what` lays random paragraphs out both
  ways. `word_cost_tests` counts the work.
- **What a face says about a kind of text is read once (#1287).** The lookups
  that a script, a direction and a set of features ask for cost more than
  shaping a word, and a word in many looks is shaped letter by letter:
  `text_pipeline`'s `ShapePlans` keeps them with the face. Never call
  `rustybuzz::shape`, which reads them anew each time.
- **Verified fast paths.** An incremental relayout (`LazyLayoutState` /
  `ExpandLayout` bands, the paragraph layout LRU, any future
  single-paragraph tier) is a *prediction*. Run the real layout, check
  its invariants against the previous result (`layout::verify_prefix`:
  page count, page geometry, per-block origin + size, end position;
  `cached_paragraph_is_consistent` at the paragraph tier) and demote to
  a full reflow on mismatch — never trust the prediction. A stale-layout
  bug becomes a perf blip plus a `FastPathMismatch` / `CacheMismatch`
  note, not corruption.
- **The cull counts a line at most one page (issue #501).** The viewport
  cull compares "finished pages + the paginator's in-progress cursor" with
  its budget; a line taller than its page (clipped by the oversize guard)
  leaves the cursor at the line's full height, so a size no page can hold
  put the running height past EVERY finite target and the band stopped
  behind that block for ever (#499). The comparison uses
  `Paginator::cursor_y_within_page` (the cursor bounded by the page), so
  each such block adds at most one page and a finite target keeps working;
  a cursor inside the page is unchanged, so no normal band moves. Command
  sizes are now bounded at the door (`engine::MAX_FONT_SIZE_PT`, see
  `docx.md`), but a restored snapshot or an old logged command can still
  hold any size: the clamp is the structural defence, the progress-bounded
  expansion below the backstop.
- **One expansion routine (issues #499 / #501).** Every growth of the lazy
  band that must reach a depth - a caret move, a click on a page past the
  band (`lazy_nav.rs`), and the scroll-driven paint (`RequestPaint`,
  `ExpandLayout`, the paint after `SetViewport`: `do_request_paint` ->
  `Engine::lazy_expand_to_viewport`, a cache hit while the band reaches
  `min_target_y`) - goes through `Engine::lazy_nav_expand_until` (the #499
  progress bound and `NavExpansionStalled` fallback, below). Never add a
  second grow-until loop beside it. The test hook `CULL_CLAMP_OFF`
  (`cfg(test)`) switches the #501 clamp off so `oversize_line_tests` can
  still prove the fallback now that the clamp makes the stall unreachable
  from a line.
- A band's geometry must be self-consistent where it stops: never cull
  right behind a keep-with-next paragraph (issue #95), and mark pages
  that a pending pass will still rewrite — a continuous section's column
  balance — as provisional (`LazyLayoutInfo::open_from_page`, verified
  with `layout::verify_prefix_open`, issue #93) instead of letting every
  expand demote.
- The nominal path stays output-identical: `geometry_fingerprint` pins
  the pre-watchdog geometry for every paginator and engine fixture. A
  self-defense change that moves a pinned fingerprint moves the goldens.
- **A deeper cull target is not a full layout (issue #499).** The
  viewport cull compares the paginator's RUNNING height (an oversize
  line's cursor can run far past its page), not the band's page sizes,
  so a band can stay put under any finite target. A loop that grows the
  band (`lazy_nav_expand_until`) is bounded by band PROGRESS — more pages
  or fewer unlaid blocks per round, else ONE target-less
  `build_pages(None)` noted `NavExpansionStalled` — never by "the target
  will get big enough".
- **Bound slow progress, not only churn (issue #318).** The watchdog
  catches non-progress; a recursion that re-does a subtree per ancestor
  pass makes progress and still never finishes (nested-table autofit
  was `F(2·depth)` grid layouts). Any per-level re-measure of a subtree
  goes through a memo scoped to ONE top-level layout (engine-wasm
  `TableLayout`: inner table per width, column solve per width,
  intrinsic widths per cell — keyed by the subtree's address in the
  immutably borrowed tree, verified on every hit), and recursion over
  document nesting is capped (`MAX_TABLE_LAYOUT_DEPTH` = 32: deeper
  tables flatten to their paragraphs, `NestingCapped`). A probe pass
  that only needs a size takes it from the size's own computation
  (a nested table's width is its column sum) — never from a full
  layout at a width the final pass will not use.
- **Caches that outlive a paint are keyed by CONTENT (issue #379).**
  Beneath the per-call `TableLayout` memo sits the content-keyed table
  cache (`engine-wasm/src/table_cache.rs`, inside `LayoutCache` with the
  paragraph LRU; `LayoutCache::clear` drops both). Its key is a
  fingerprint of every layout input — cell paragraphs by their
  `paragraph_layout_key`, the table / row / cell / `RenderConfig`
  structs by **exhaustive destructuring** (no `..`), so a new model
  field fails to compile there until it is hashed or shown
  layout-inert. The hit check is structural, not a re-layout: a field
  missing from the key is a stale paint the check can miss, so the key
  is the real guard. A failed hit notes `TableCacheMismatch` (the
  paragraph tier keeps `CacheMismatch`); notes a layout emitted are
  stored with the entry and replayed on a hit, so a cached paint reports
  what a fresh one would. `tools/corpus-native` re-lays every document
  warm (`engine_repaint_consistent`) to prove warm == cold.
  **No command clears it, undo and redo neither (issues #346 / #1319).** A
  content key makes the document of a command, or the restored one, hit exactly
  the entries laid out under the same content (redo of a tab-kind change is a
  real hit) and miss the rest. A stale entry is a field missing from a key,
  never a reason for a `clear`: thrown away with it was every other paragraph, 1
  to 7 seconds in a book for a heading, a list level or a larger font.
  `cache_after_commands_tests` holds both halves: over random documents and
  commands warm == cold (a new formatting command joins its `formatting`), and a
  command on one paragraph lays out that one. What does clear says why where it
  stands: another document, other faces, another configuration or zoom.
  `paragraph_cache_key_tests::undo_and_redo_of_a_tab_kind_change_…` /
  `…_tab_leader_…` pin warm == cold through `SetTabStops` → `Undo` →
  `Redo` (they fail the moment the tab kind / leader leaves the key —
  the leader is geometry-neutral, so the test compares the glyph field).
- **Field overlays have ONE builder (issues #126 / #782).**
  `engine-wasm/src/field_layout.rs` `layout_fields` is the only place that
  turns a paragraph's fields into the overlays the paginator evaluates;
  every layout path (body, cells, bands, notes, text boxes) calls it, and a
  paragraph laid out again for a field keeps the MODEL's offsets (carets and
  hit tests address the stored text). Never build a field overlay beside it.
- **Table-style formatting has ONE resolver (issue #356).**
  `engine::resolve_table_format` (`engine/src/table_style.rs`) turns a
  table's `<w:tblStyle>` (folded `basedOn` chain; the default table style
  when it names none or an undefined one), `<w:tblLook>` (hex mask or
  attributes) and band sizes into, per model cell, its regions, its
  shading, its four painted edges (the table's `<w:tblBorders>` folded in
  — `TableBox::outer_borders` stays empty) and its paragraph / run LAYER;
  precedence ECMA-376 §17.7.6 (whole table < column bands < row bands <
  first / last column < first / last row < corners < the cell's own
  `<w:tcPr>`). `resolve_table_layers` / `resolve_cell_layer` /
  `DocumentTree::table_layer_at` are the same rules without the paint
  half. The layer enters every cell-paragraph read through the cascade
  (`StyleCascade::in_table_cell`: `docDefaults → table style → pStyle
  chain → direct`, §17.7.2): layout / autofit / the cache check through
  `StyleContext::in_cell` + `cell_paragraph`, the caret / toolbar
  through `DocumentTree::run_cascade_at` / `resolve_text_style_at`, the
  a11y mirror and the font-substitution report the same way; the
  paragraph DIRECTION through #731's `StyleCascade::direction` (chain →
  layer → paragraph defaults) in layout, the a11y `dir`, the caret's
  arrow flip and the picture rects. The model
  never holds it (`StyleCascade::recompute` excludes it; `<w:cnfStyle>`
  is transported, never read), so the writer stays byte-neutral. The
  #379 table key hashes the folded style, the look, the band sizes and
  each styled cell's paragraphs AS LAID OUT under the layer. Never paint
  a cell from `CellProperties::{shading, borders}` directly.
- **The gap between two paragraphs has ONE rule, in every flow (issues
  #826 / #623 / #816 / #818 / #821 / #842 / #879).** Word leaves the LARGER of
  the space after the first and the space before the second (measured in Word for the web):
  `layout::GapRule`, asked by the paginator (`Paginator::with_gap_rule`:
  body, column balance, keep chains, a cut note's slices) and by
  `layout::StackCursor`, the stacker of everything that does not paginate
  (table cells, note / text-box stories, header / footer bands). Never add
  `after + before` anywhere. `GapRule::Sum` is the compatibility setting
  `<w:doNotUseHTMLParagraphAutoSpacing/>`
  (`DocumentSettings::no_html_auto_spacing`; Word's page with it on: 10 + 16
  = 26 pt), taken from `StyleContext::gap_rule`.
  What each paragraph asks for has ONE read too, engine-wasm
  `paragraph_gap::gaps_px`: its cascaded `<w:spacing>`, an automatic gap as
  14 pt, and `<w:contextualSpacing/>` dropping the paragraph's OWN gap
  towards a neighbour of the same applied style (`StyleCascade::same_style`;
  a drop-cap frame is stepped over). An automatic gap needs something above
  it (measured on the page Word prints): none on top of a cell, note, text box
  or band, none between two items of one list (same `numId`, any level), none
  where the paragraph opens a page or a column (`ParaFlow::auto_before`, the
  paginator's part). Under the LAST paragraph of a flow it counts, but for a
  table cell's (`Place::in_cell`). Under the setting there are none at all, the
  numbers beside the switches count.
  A cell passes the paragraph AS IT LAYS OUT
  (`StyleContext::cell_paragraph`: "Table Grid"'s after = 0 decides).
  The boxes carry each paragraph's own gaps (`ParaFlow::space_before /
  space_after`), not the resolved distance: whoever re-stacks them asks the
  rule again, and the hit bands (`block_hit_claims`) give the upper one its
  part first.
  The outer gaps stay: the first paragraph's space-before under a page's /
  cell's / band's top, the last one's space-after above a cell's bottom
  padding and in a band's height (`layout::stacked_height`, never a sum of
  block heights). The notes of one band are one stack (#980): the rule is
  asked between two of them, and the last one's space-after lies above the
  bottom margin. Whether a note FITS is asked of its text alone, its space is
  cut with the page (`paginate.rs` `NoteRoom`, the one place that turns a
  note into room; notes in columns: `sections-and-notes.md`). A block that MOVED to a fresh page or column opens it
  without its space-before, and so does one a page break puts there: behind a
  page break character always (`Paginator::cur_follows_break`), behind
  `<w:pageBreakBefore/>` since compatibility mode 15
  (`DocumentSettings::page_break_before_keeps_space`; a document that names no
  mode is one of the older ones). The first paragraph of the document or of a
  section keeps it, and where a continuous section starts in the middle of a
  page the two gaps ADD (`set_section_cursor`).
  A table row cut BETWEEN two paragraphs shares their gap instead (Word's
  page: 10 after, 20 before): the space-after stays above the break and the
  continued cell opens with the rest, `GapRule::added_before`. So a paragraph
  ends above the break only where its space-after has room too: when it has
  not, the last line goes on together with the space (in the body the line stays
  and the space is cut at the page's end). Widow control and "Keep lines
  together" hold as in the body (#172 / #1450, Word's page):
  `table_split::lines_that_stay`, by the one rule `ParaFlow::lines_above`. A
  cell that could keep nothing above the break takes its whole row along; on a
  page of the row's own the space and both switches give way, or the cut would
  never land. The #379 table key hashes the resolved gaps, the rule and both
  switches, and the verified hit checks them.
- **A list marker never prints over its text (issue #819).** A list item
  with no room in front of it (`<w:ind w:left="0" w:firstLine="0"/>`) starts
  its first line with the marker (`layout::marker`, see
  `lists-and-dates.md`), so the line is broken in the width left. Where the
  indent comes from is ONE resolution, `Paragraph::shown_indent` (layout, the
  ruler's read-back, Backspace out of a list): the paragraph's own
  `<w:ind>` part by part, then the numbering level (when the paragraph names
  the list itself; a list its STYLE binds ranks below the style's indent),
  then the style.
- **A page break inside a cell does nothing (issue #256).** Word prints
  `before`, a page break, `after` as `beforeafter`: no page, no line. The
  text keeps the U+000C (it saves back); whatever SHOWS a cell paragraph
  reads it through engine-wasm `cell_breaks`: layout by
  `StyleContext::cell_paragraph` (so both caches key it), where the break is
  `layout::INERT_BREAK`, one byte like the break (every offset holds, the
  caret stops on both sides), with no width, no ink and no line break
  opportunity; the column widths and the a11y mirror without it. Never lay a
  cell paragraph out from the model's text.
- **A nested table stays inside its host cell (issue #607).** A
  `<w:tblGrid>` width is a preference, never content (`GridRole`): a cell
  is at least as wide as its longest word and its nested tables' words
  (a fixed-layout one: its grid); it GROWS to the width the nested tables
  ask for (`table_asked_width`, through every level) while the band has
  room; and a nested table whose grid does not fit narrows its columns
  towards their content (`GridRole::Yields`). Only a fixed-layout host
  narrower than a nested word is overflowed (words are never broken, #7).
  A page-level table's grid gives way too, to a word only (#820, `tables.md`).
- **Stated widths decide an autofit table (issues #625 / #864,
  `engine-wasm/src/table_widths.rs`).** As soon as `<w:tblW>` or any
  `<w:tcW>` says something, the columns are what the cells ask (never
  narrower than their longest word, measured as formatted), `auto` cells
  follow their content, and the table is as wide as `<w:tblW>` asks, else as
  its columns together when each asks for a width; it is not stretched to the
  margins otherwise. A surplus or shortage goes to the columns that asked for
  nothing first. A table that states nothing keeps the older solve. Both
  properties are layout inputs of the #379 table key. What takes the room its
  line has left asks for no width (`table_widths::asked_line_width`: a
  horizontal line, a positional tab, the empty part of a display formula),
  and a column's own room is what `TableRooms` takes from it, never the cell
  margins alone. A row height shown or evened out is the one `<w:trHeight>`
  would say, without the borders' room (`Engine::measure_table`).
- **Paragraph decorations are stamped by ONE helper (issue #455).**
  `pBdr` borders, `shd` shading, the lines of bar tab stops (#880) and the
  tracked-mark pilcrow colour are
  not inputs of the TEXT layout, so `paragraph_layout_key` leaves them out
  and the paragraph LRU holds an undecorated box (a border's room, #648, is
  added by the stamp, and its joins by the stacking loop: both above the
  LRU); every path that puts a paragraph on a
  page copies them from the model through
  `paragraph_decor::stamp_paragraph_decor` (the body loop, the note /
  text-box story loop, the header / footer band loop
  `lay_out_header_footer_box`, the table-cell loop incl. its nesting-cap
  flatten branch, and the #43 field reshape's body swap) — never a hand
  copy. Issue #504: the reshape swaps a re-laid PAGE / NUMPAGES paragraph
  in through `transplant_reshaped_paragraph`, which takes only the
  re-shaped lines / size / direction / marker from the fresh (bare, LRU)
  box, keeps every placement stamp of the placed box (fields, page-break
  lines, keep / widow / page-break-before, spacing, origin, source id, the
  borders with their room and join) and re-stamps the fill and the mark; its destructure is exhaustive, so a new
  `ParagraphBox` field must be classified there. The band reshape re-lays
  the whole band through the band loop, so it needs nothing extra. The
  #379 table cache stores the STAMPED cell boxes, so
  `paragraph_content_key` mixes `paragraph_decor::decor_key` into every
  cell paragraph's key and the verified hit checks `decor_matches`; a new
  decoration goes into all three functions.
- **The caches are observable in production (issue #500).** Both caches
  keep always-on counters (paragraph `ParagraphCacheStats`, table-box
  `TableCacheStats`: a table hit is a verified served box, a miss is
  everything laid out fresh) and `LayoutCache::observed()` feeds
  `EngineStats.{paragraph,table}_cache_{bytes,entries,hits,misses}` on the
  `REQUEST_STATS` reply (`Event::Painted` carries no stats). The shell
  surfaces them as `createEditorState().layoutCacheStats()`, the Dev HUD
  "Layout caches" row and `PAINT_TIMING.layout_caches` in telemetry — a
  hit rate that collapses (#497) shows there before it shows as a slow
  paint. Counters count since the engine was created (a recovery's fresh
  engine restarts at 0) and survive `LayoutCache::clear`.
- **The paragraph cache is weighted in BYTES, not entries (issue #457).**
  `engine-wasm/src/paragraph_cache.rs` (`ParagraphCache`, inside
  `LayoutCache`): an estimated-bytes budget over the cached
  `ParagraphBox`es (`paragraph_box_bytes` — inline `size_of`s, every
  `Vec` / `String` / `Box` behind a glyph, line or field, a fixed
  per-allocation allowance; the table cache's `table_box_bytes` shares
  it), `PARAGRAPH_CACHE_BUDGET_BYTES` = 192 MiB, an entry ceiling of
  65 536 as a sanity bound only, and a box over an eighth of the budget
  is never cached. The old 4096-ENTRY LRU was smaller than the
  paragraphs of a long document (the `250p` / `500p` perf fixtures had
  5 000 / 10 000 before issue #476 re-calibrated them to 1 500 / 3 000),
  and a document-order sweep over an LRU smaller than its working set
  hits NOTHING — a warm full re-layout (PDF export, `ExpandLayout` to
  the end, the save restamp) cost the same as a cold one. 10 000
  paragraphs are ~113 MiB of boxes at native pointer width (~87 MiB on
  wasm32), so the budget fits a 500-page document with headroom;
  re-measure (the `dense-5000` / `dense-10000` harness documents keep
  the old fixtures' shape) with
  `cargo test -p engine-wasm --release profile_paragraph_cache -- --ignored --nocapture`
  (sizing + warm/cold) before moving the budget, and re-run
  `node tools/memory-profile/run.mjs --budgets`. A scene larger than
  the budget thrashes exactly like the old cap did — the budget is the
  trade, not a guarantee. A new owned field on `ParagraphBox` /
  `LineBox` / `VisualRun` / `PositionedGlyph` that holds heap memory
  must be added to `paragraph_box_bytes`, or the budget under-counts it.

## Borders (issues #487 / #644 / #647 / #648 / #875)

- **ONE border-stroke routine.** Every border — table lines, paragraph
  `<w:pBdr>`, the `<w:pgBorders>` box — is lowered by
  `layout::border_pieces` (`layout/src/border_paint.rs`) into axis-aligned
  `BorderPiece`s (centre line + width + colour: a 3-D style has three):
  `render::scene` fills each as a `FillRect` (Canvas2D and Vello read the
  same display list), `format-pdf::stroke_borders` strokes its centre line
  with butt caps (same area, one path per colour and width; inside the
  decoration pass, so a tagged export wraps it as an `/Artifact`). Never
  add a per-painter pattern table.
- **The band table is MEASURED (#644): Word's own page rendering, read at 4
  px per pt.** The lines of a compound border come in ONE order, top to
  bottom and left to right, on all four sides (never mirrored by which side
  is outside), and its thin lines are 0.75 / 1.5 pt whatever `w:sz` is;
  waves and slanted stripes do not scale at all. Do not "correct" a width
  by reasoning: measure it (`border_paint_tests` pins the table).
- **Compound lines close with each other:** where two edges meet, the k-th
  line from outside ends at the other edge's k-th line (`BorderEdge::meets`;
  `None` = flush). So a `double` box is two closed rectangles.
- **A shadow (`w:shadow`) and a 3-D line (`w:frame`) show below a box and
  where its reading ends (#1170):** right, or left of a right-to-left
  paragraph; `border_paint::box_edge_pieces`, for paragraphs and pages, never
  for a table, so `DecorEdge::pieces` / `PageBorderBox::pieces` give both
  painters the same. The band is as thick as the whole stroke, in its colour,
  and takes no room: read from the standard, not measured in Word.
- What a `w:val` means is `engine::BorderLine` (`engine/src/border_line.rs`,
  `BorderStyle::line()` / `from_token()` / `token()`): the readers store
  a line style in its canonical `ST_Border` spelling and an artwork name
  verbatim, the writer emits `token()`. A token missing from its table is
  an artwork border (`BorderLine::Art`, painted solid, #644).
- **A table paints its GRID, not its cells: `layout::table_border_pieces`
  (`layout/src/table_border.rs`), after the content.** Every line once: of
  the two cells beside it the thicker stroke, then the darker one, then the
  earlier cell's (ECMA-376 §17.4.66), compared in points: never in painted
  pixels, or the winner changes with the zoom. The
  horizontal line owns each junction and runs from outer edge to outer edge;
  compound lines close per cell (`double` everywhere = one rectangle per
  cell and one around the table; the middle lines of three are one grid).
- **A table's borders take room (#875), resolved ONCE per table:
  engine-wasm `TableRooms` (`TableLayout::styled`), folded into the cells'
  `padding_*`.** A row starts with its top border's FULL thickness (the
  thickest of its cells; `atLeast` counts without it, `exact` with it); a
  bottom border has room only where nothing follows: `TableRowBox::close` /
  `close_last_row` (end of the table, and of every part the page fitter
  cuts, which reserves `closing_room()`). Behind a cut a row stands under a
  repeated header row or under none: `stand_under` gives it the room of the
  line drawn there (`border_above`). A vertical line is centred on its
  grid line and never widens the grid: `layout::cell_inset` = max(cell
  margin, half the line). A table is placed, and fills 100 %, by the OUTER
  edges of its frame (`outside`; older modes: `tables.md`). Never
  read `CellMargins` for a cell's padding directly.
- A page border's `w:space` ends at the border: from the page edge to its
  OUTER side, from the text to its INNER side (`decor::page_border_box`).
- **Points painted outside the box geometry scale with the page (#647).**
  `PageBox::scale` (layout units per point, `Paginator::with_scale`) is the
  only source: border widths take `BorderUnits::screen(page.scale)`, the
  note separator `NoteBand::separator_rule(page)`, the column rule
  `COLUMN_RULE_WIDTH * page.scale`, and the paginator reserves the note
  separator's gap scaled too. Never a literal px in `scene.rs`; a new
  point-sized decoration joins `border_scale_tests` (scene at scale 16 =
  the one at scale 8, times two, but for whole pixels, #989).
- **A paragraph border takes room, in ONE module (#648):
  `layout::para_border`.** `ParagraphBox::set_borders` grows the box by
  `w:space` + thickness above and below and moves the lines down, so every
  reader of line origins (paginator, hit bands, caret, selection, floats,
  PDF) sees it; the left / right lines stand outside the text area (indents,
  hanging first line, list marker) and never move text. Read the text alone
  with `text_top()` / `text_height()` (wrap cutouts, the paragraph frame of a
  float, the field reshape's height check). The room uses
  `BorderUnits::layout` (no minimum line), so page breaks do not depend on
  the zoom; what the painter rounds a line by (#989) goes OUTWARD.
- **Identical neighbours are one box.** Same strokes, same indents, stacked
  directly in one column / cell: no border between them, or the `w:between`
  rule (`CellBorders::inside_h`) with its space on both sides; the gap
  between them (`GapRule`, #826) lies inside: the rule decides it first,
  then the shared line gives its room back. Whoever stacks blocks joins
  them: `layout::StackCursor` (cells, notes and their page cuts, text
  boxes, bands) through `layout::join_stacked`; the paginator at its
  cursor (`join_border_box`, taken back by `undo_join` when the block moves
  on; `place_atomic` is its only placement step), balanced columns with it.
  A viewport band that stops inside a group is provisional
  (`open_from_page`), never deferred.
- **A break leaves the box OPEN on both sides (#823, measured).** No bottom
  border above a page / column / row cut, no top border below it, no room
  for either; the side lines run to the end of the text; a group's
  `w:between` rule opens the next part. Whoever cuts says so in
  `ParagraphBorders::cut`: `split_paragraph_owned` (halves of one
  paragraph), `para_border::cut_apart` (two members: cells, notes), the
  paginator at the first block of a column or page
  (`opens_column`). Only a paragraph's LAST line needs `closing_room()`.
- **What a `<w:shd>` paints is ONE function, `engine::Shade::of` (#1060).** The
  model keeps what the file says (the fill, `ShadingPattern` with its colours of
  the theme); the theme is asked when it is painted (`BorderStroke::in_theme`
  for lines). `Shade::rgba` is its one colour (a `pct25` mixed, a line pattern's
  average): the ground of the text, HTML and the tools read it. `Shade::lines`
  are the stripes and crosses, cut by `layout::shade` for scene and PDF from the
  page's corner, so two cells side by side go on without a seam; too fine for
  the zoom, the average is drawn. Never read `shading` or a line's `color` of
  the model without them.
- **Shading without borders runs from indent to indent (#822, measured):**
  1.5 pt outside the text area (`layout::text_inset`, the borders' rule: a
  hanging first line counts, a first-line indent does not), clipped to the
  cell. The spacing down to a shaded paragraph with EQUAL indents is filled
  in the upper one's colour. `ParagraphFill` carries it; with borders the
  fill is the border box.
- **The box is painted by its FIRST member**: `layout::paragraph_decor(blocks,
  i, units, clip)` gives scene and PDF the same fills and edges; `clip` is
  the cell's box (`TableCellBox::decor_clip`: a side line past the cell edge
  is dropped). Beside a float the outline and the fill follow the shortened
  lines, no side line there (`para_border::Steps`, #823). Never stroke a
  `ParagraphBox` rect.
- **In a cell it stands between the lines of the cell:** those are painted over
  it on whole pixels, their room in the layout is exact. `layout::seen_in_cell`
  says between which heights a line inside is seen, `seen_between` moves an edge
  in by what was rounded.
- **What belongs to a text stands on whole pixels too (#1213).** The canvas cuts
  the place of a letter to a pixel row, so everything counts from that row,
  `BorderUnits::row`: a vowel sign over the letter (`mark_row_tests.rs`, #900),
  `layout::letter_paint` (above), `render/src/text_lines.rs`
  (leaders, the lines of a formula), the highlight, the rules of formulas,
  check boxes, the lines between columns and above notes. `span` / `line` /
  `thick` round (two that touch still do), nothing is a literal pixel. Turned
  text has no rows: `units_under` hands it exact units, as the PDF's painter
  has. `whole_pixel_tests` reads whole pages: a new kind of line joins it. A
  drawing's paths stay where they are, its `DrawingItem::Rule` does not: Word's
  horizontal line (#1372).
- What text lands on is noticed by the back end (`canvas2d_text::Painted`, #900,
  above); the scene says nothing about it.

## Drawn check boxes (issues #862 / #275)

- `layout::check_box` is the ONE description of a drawn box (side, place
  under the baseline, stroke, mark): a legacy form field's
  (`InlineObjectInfoKind::FormBox`: 0.8 of the text's size or of its own
  `w:size`, at the pen) and a box character (U+2610 to U+2612 and their
  like) the run's OWN face lacks, in a full-width cell. Such a run holds one
  glyph of id 0 with an advance and says the character in `reads_as`;
  `VisualRun::check_box_at` gives the lines to the scene
  (`push_check_box`) and to the PDF (`format-pdf/src/check_boxes.rs`, list
  bullets too), which has the character in its text layer as it has an
  emoji's (`color_glyphs`: an invisible space with `/ActualText`, #1014).
  Another loaded face never draws it and none is fetched for it
  (`without_drawn_boxes`): one `✔` elsewhere must not restyle every check
  box. U+25A1 (the stand-in) and a box with U+FE0F (an emoji) are no drawn
  boxes.
- A legacy list is its chosen entry, set like any text (a face per script,
  reading order, spacing: `paragraph::entry_runs`, asked by `build_line` and
  the width probe; #1014) and ONE caret object
  (`InlineObjectInfoKind::FormText`): all its runs stand for the anchor's
  bytes, and `build_line_run_geom` makes one `RunGeom` with two stops of them.

## Picture frames (issue #191)

- **The model, `ImageRect.rect` and every painter speak of the UNROTATED
  frame; what a picture COVERS is the turned frame's bounding box.** A float:
  `FloatBox::origin` / `size` are the frame, `FloatBox::painted_rect()` the box
  (wrap cutouts, the footnote clamp). An object in the line: its glyph reserves
  its ROOM (`x_advance` / `inline_object_height`), so line breaking and line
  height need no rule of their own, and `PositionedGlyph::picture_frame_at`
  answers where the frame stands in it (the glyph's offsets). Never derive one
  from the other on a call site.
- **The room in the line is what the FILE says (#945 / #1276, measured in Word
  for the web):** the extent, on its side for an object turned by 45 to 135 or
  225 to 315 degrees (`ImageFraming::line_box`), plus `<wp:effectExtent>` as it
  stands on all four sides, the lower edge on the baseline. For pictures,
  shapes and text boxes alike; no turn, border or shadow is worked out. ONE
  door: `engine-wasm/src/object_room.rs` over
  `format_docx::schema::effect_extent`, which also the cache key asks. Not
  measured: the four angles themselves, a shadow, tight wrap, an old file whose
  numbers count from the unturned extent. Not built: text AROUND a float still
  goes by its own bounding box (#945), and Word cuts a picture at the edges of a
  line that has no room for it.
- **One matrix, one crop window.** `ImageFraming::matrix_y_down` is "mirror,
  then turn clockwise" (exact at right angles); `ImageCrop::window()` is for
  painters that sample a source rectangle, `picture_rect()` for those that
  clip. Padding is never painted, and a crop that leaves nothing paints
  nothing. A picture enters the display list only through
  `render::scene::push_picture` (`DrawImage { crop }` inside a
  `PushTransform`; one with a border, a shape or a shadow as a drawing:
  `pictures.md`), a PDF only through `emit_image` (clip + `cm` inside the
  picture's own `q` / `Q`, so inside its `/Figure`), HTML (export and
  clipboard) only through `engine::FramedImg` (a clipping, turned `<span>`
  around an `<img>` that keeps the whole picture's proportions).
- **What floats lies in one of four layers (`layout::FloatLayer`, #1009,
  measured):** a header's and footer's behind their text, the same in front of
  it, then the body's behind its shading and text, the body's in front. So
  nothing of a header covers the page's text, whatever its `behindDoc` says.
  Scene, PDF and the click sorts read `FloatBox::layer()`, never `behind_doc`.
  Word also pales the bands while the body is edited (#1243).
- A fixed offset places the frame, an alignment keyword the painted box; a
  wrap polygon turns with the picture (#868, measured).
- The layout cache keys hash the framing (a crop moves no geometry). A test of
  that needs a page WITHOUT a wrapping float: one makes every paragraph of its
  page lay out again uncached, which hides a key that misses a field (#870).
- The shell turns the selection overlay with ONE CSS rotation
  (`ImageRect.rotation_deg`), reads a drag along the frame's own axes and
  hit-tests the turned shape (`ts/src/input/picture-frame.ts`).

## Text around objects (issues #82 / #138 / #1283)

- **One loop, `layout::wrap`.** A finished page says what its objects cut out of each paragraph (`derive_plan`), the
  text is laid out again, until the two agree (`WrapConvergence`). The body runs round every object of its page, those
  of the header and footer too: it begins at its margin and the object stays (measured in Word's reading view).
- **What a header or a footer holds is gone around while the page is filled** (`paginate/beside_bands.rs`, #1360): it is
  known before the text is, so a paragraph, the rest of a split one and a chain that moves on are laid out around it
  where they are placed (`ColumnReflow::relayout_beside`), and a letterhead of any length takes one pass. In the loop
  one page settled per pass, and a paragraph cut for the next page fitted at the foot of this one again. The plan
  leaves out what the paginator did (`ParaFlow::bands`); it still does a page of several columns or one that is
  centred, a dropped letter and a paragraph over 24 KiB. A picture as large as the page is stood over.
- **A header or footer, a table cell and a text box are pages of their own for that loop:** `layout::story_wrap` makes
  the page, engine-wasm `story_wrap::settle` drives it, and the function that lays the story out anyway takes the
  `WrapPlan`; never add a second one. In a band every object counts where it is painted, a logo placed from the page
  too. In a cell only one placed from its column or its text does: placed from the page it is somewhere else for every
  row.
- **`Through` lets text into the openings of the wrap polygon, `Tight` stays outside its left and right extents** (#139,
  ECMA-376; `layout::wrap_through`): an opening counts where it is free at every height of the line. The inch below
  closes narrow ones too; a polygon of too many corners is wrapped by its extents.
- **A cell is as high as its objects:** `cell_content_height` is the one measure for row heights, `vAlign` and page
  cuts, and a row moves on whole before a cut goes through one. What a cell's text is cut by follows from the cell and
  its width, so the table caches key it already; but such a paragraph never only moves to another width
  (`ParaFlow::fits_from` is off).
- **Text goes beside an object only where an inch is left** (`ROOM_BESIDE_PT`, #1283; Word's documented rule, not
  measured), counted from the edge of the column or from the next object. The plan closes the narrow strips, the line
  composer knows nothing of it; its own limit (1.5 line heights) is for dropped letters and indents.
- Limits: a band is laid out once per kind of page, so in a section with mirrored margins an object placed from the
  page cuts the header's text as on the first page; a note shows no floating picture.

## Formulas (issue #858)

- **A formula is one box in the line.** `layout::math::layout_formula` sets an
  `engine::math::MathFormula` into a `MathBox` (glyph runs, filled rules,
  ascent / descent about the text's baseline); the paragraph gives it one
  glyph (`InlineObjectInfoKind::Math`, `VisualRun::math`) as wide as the box,
  so line breaking, carets and alignment need no rule of their own. A display
  formula (`m:oMathPara`) has a line to itself and is as wide as THAT line,
  which only the filler knows (a float, an indent, a list number take room of
  it): `line_fill` widens the box (`MathBox::in_line`) and `m:jc` places the
  content inside. The empty part is `MathBox::slack`, which autofit columns
  take off (`engine-wasm` `formula::line_slack`).
- **The rules are the published ones, one module each** (`crates/layout/src/
  math/`): `atoms.rs` — classes and the spacing table of The TeXbook
  (Knuth, ch. 18); `setter.rs` — styles D / T / S / SS, fractions, scripts,
  roots, limits (App. G; [MathML Core](https://w3c.github.io/mathml-core/)
  §3.2.4.3, §3.3.2, §3.3.3, §3.4); `glyphs.rs` — letters, grown glyphs (a
  variant, else an assembly, §5.3), words. Every distance is a constant of the
  face's OpenType [`MATH`](https://learn.microsoft.com/en-us/typography/opentype/spec/math)
  table (`text_pipeline::math_font`); a face without the table answers from its
  metrics. Never put a literal distance into the setter where the table has one.
- Inline, a sum and an integral keep their limits beside them whatever
  `m:limLoc` says, and a fraction is script size; `m:limLow` stays below. That
  is Word's picture (reading view, 2026-12-24).
- **The face for formulas serves ordinary text last (issue #1029).** A face
  with a `MATH` table (`FontStack::math_face`; `fonts.json` names it under
  `math`) is no script's default and ends the fallback chain: text gets from
  it what no text face has (a plain `∈`, `⇒` or `ℝ`), so nothing another
  face draws changes when a formula brings it. It and the colour faces are
  faces of LAST RESORT (`LoadedFont::is_last_resort`): what only they draw is
  still named to the shell, which fetches a text face that has it, or a page
  would depend on which face was loaded first. It loads for such a
  character (its `on_demand` row) or for
  the first formula of a document, on whatever page it stands: opening the
  document notes it (`formula::want_face`, `Engine::take_math_font_wanted`),
  and so does laying one out in the text faces. The worker posts
  `MATH_FONT_WANTED` BEFORE the reply, right after the missing glyphs
  (`broadcastWantedFaces`), and the font registry loads it and repaints like
  any other face the document needs, so an export waits for it.
- **Glyphs of a formula stand inside each other's boxes** (a root's degree, a
  limit), at every size: a formula run has `GlyphRun::overlaps`, and Canvas2D
  fills its outlines instead of merging masks (#900).
- Letters outside the mathematical alphabets (words, Arabic) shape as text,
  joined, upright, in the paragraph's families. What their face lacks comes
  from the gap filler of ordinary text (`glyph_fallback::fill_gaps`, which asks
  the face for formulas first), never from a second walk; an emoji among them
  is a picture in a PDF (`color_glyphs`), its face is never embedded.
- PDF: a formula is one `/Span << /ActualText >>` with its linear text, in a
  tagged export a `Formula` element with `/Alt`; its rules are artifacts
  (`format-pdf/src/formula.rs`).
- The setter recurses at most `2 x MAX_MATH_DEPTH + 2` deep: the tree is
  bounded where it is built (`docx.md`, "Formulas"), and the parts of grown
  brackets where they are made (`MAX_FORMULA_PARTS`). What Word does beyond
  this (`m:mathPr`) is #899.
- **A formula wider than its column is still ONE box, of several lines**
  (`Setter::breaks`, #899): a line of the formula breaks in front of an
  operator of its own level. A formula in a text goes to the next line first
  and breaks only when it is wider than the whole column; Word starts it
  where the text is. The place at a break is shown at the end of the line
  above, where a typed character appears (`MathBox::shown`).
- The underline and the strike-through of a formula follow its lines and parts
  (`MathBox::underlines` / `strikes`), in both painters: its run is as wide as
  the column.
- Golden `formulas`; `engine-wasm` `formula_tests.rs`; e2e `formulas.spec.ts`.

## Page colour, watermark, horizontal line (issue #860)

- **The paper is not always white.** `PageDecor::background` (stamped from
  `DocumentSettings::shown_page_color()`: a colour AND
  `<w:displayBackgroundShape/>`) is the first thing scene, Vello and PDF paint,
  edge to edge. Whatever blends with "the paper" (glyph edges on Canvas2D, the
  flattened alpha of PDF/A-1b and PDF/X-3) mixes with it, never with white. A
  print goes without it: `Engine::export_pdf_on_white` lays the document out as
  if it had none (#937), `PdfExportOptions::with_page_background` only skips the
  fill.
- **What lies over it (#935)** is `PageDecor::fill`, one drawing for each size of
  page (`engine-wasm/src/page_fill.rs`), painted right behind the colour. The
  pictures of a texture stand on whole pixels, or the page shines through between
  them. A `frame` picture is stretched over the page, as the standard says; how
  Word fits one is not measured.
- **A watermark is ONE path** in a behind-text header float
  (`engine-wasm/src/page_marks.rs` `watermark_drawing`): the shaped line's
  advance fills the shape's width and its faces' `em_extents` the height, each
  scaled on its own, then the shape is turned. It reserves no room in the
  header, is never hit-tested, and is an `/Artifact` in a PDF.
- **A washed-out picture (#934, #1033)** has the colours Word gives it,
  `engine::washed_out` per channel (measured: 0.3 x value + 205), and keeps its
  alpha. The page never shows through, so it is no see-through picture: the
  canvas draws a second bitmap with those pixels (`DrawImage::washout`,
  `render/src/washout.rs`), a PDF an image object of its own (`image_key`) with
  those samples, a JPEG with them in its `/Decode`. A picture watermark is one,
  floating in the headers and known by its name (`engine/src/watermark.rs`).
  Its size and colour are read back off that object (`picture_watermark_in`);
  `SetPictureWatermark` without a picture changes the one that is there (#1347).
- **A horizontal line is an in-line object as wide as its text line; what is
  painted, selected and resized is its BAR** (`engine::HorizontalLine::bar`, the
  one place that knows Word's width and alignment rule). `ImageRect` reports the
  bar, the a11y mirror a separator, a tagged PDF a decoration, HTML an `<hr>`,
  plain text nothing.

## Shapes and vector drawings (issue #856)

- **One model, one lowering, one item.** `engine::Drawing` (flat list of
  `Shape`s in the object's own EMU space: frame + turn + flips, geometry,
  fill, line, text) → `layout::paint_shape` (preset formulas or a path →
  `PathItem`s and the text rectangle) → `layout::DrawingBox { size, items,
  key }`, whose `DrawingItem`s (path, picture, text; what follows cut to a
  rectangle or an outline; a shadow) are all a painter sees:
  `render::scene` lowers them to `DrawPath` / `DrawImage` / glyph runs for
  Canvas2D and Vello, `format-pdf/src/drawing.rs` to operators. A new kind of
  drawing (charts, #859) BUILDS a `DrawingBox`; it never adds a display
  command or a painter branch. A path's paint is a `Brush` (solid / linear /
  radial), its stroke a `PathStroke`; both may be translucent, which PDF/A-1b
  and PDF/X-3 flatten on the page's colour, else white; reported
  (`PdfWarning::TransparencyFlattened`) only where the paint lies over
  something (`DrawingResources::cover`, #1021): a watermark hides nothing.
- **Presets are data.** `layout/src/preset_shapes.txt` holds all 187 shapes
  of ECMA-376's `presetShapeDefinitions.xml` as guide formulas;
  `shape_geometry.rs` is the ONE evaluator (also of `a:custGeom`). Never write
  a preset as code. An unknown name draws its rectangle.
- **A resize shows what the save writes** (`Drawing::on_resize`): a shape and a
  group are stretched; a drawing canvas grows around its shapes, as in Word
  (the canvas itself is the first of them, painted or not); SmartArt keeps its
  size, because a save does not scale its `dsp:` part (#1030).
- **A drawing is painted at the size of `<wp:extent>`** (`layout::fitted`
  scales the shapes, never their line widths), THEN turned about its centre;
  where its file asks for no room ("Picture frames"), a turned shape or its
  line lies over its neighbours. A shape's line is centred on its edge (a compound one in the
  shares of `shape::stripes`, not measured), the border of a picture that
  stands by itself lies around it. How a drawing is turned as a
  whole is `Drawing::turn` (#1099: its one shape's turn, a group's own;
  `ImageRect::{framing, rotation_deg}`); a turned group is stretched in its own
  space. A text box WITH text is drawn upright, shape and text, until its story
  can turn (#166): `shape_layout::shown`, the one place.
- **An outer shadow is a pile of fills** (#942, `layout::shape_shadow`): the
  silhouette, each fill smaller than the one below it, whose transparencies add
  up to the blur, so no painter needs a filter. A picture throws the shadow of
  its frame, a shape without a fill that of its line. Where a PDF may not be
  transparent, each fill has the colour of all below it on the paper and what
  is under 5 % stays out. How wide Word's blur is was not measured (`RADIUS`).
- **A PDF shading pattern stands on the page, not under the current `cm`.**
  Whoever turns a drawing's surroundings (the text of a turned shape) also
  sets `DrawingResources::outer`, or its gradients stay unturned.
- **Text in a shape.** The one text of an object is a text box's story
  (`InlineKind::TextBox`, `Shape::own_story`): `shape_layout::fit_text_box`
  sets it into the shape's text rectangle and the drawing paints fill and
  outline. Every other text is `Shape::text`, laid out into a
  `DrawingItem::Text` (painted, not editable, #940). Both go through the
  story paragraph loop; the shape's font colour is a default UNDER the text's
  own formatting.
- Cache keys: `hash_inline_object` hashes the drawing, and the paragraphs of
  every text inside it are mixed in with their own `paragraph_layout_key`
  (they read styles). `drawing_box_bytes` weighs a box for the budget.
- What is not understood is a light frame that NAMES it
  (`UnsupportedDrawing::label`), never a grey block.

## Charts (issue #859)

- **A chart is an `InlineKind::Image` without a picture whose `media_key` names
  the chart part** (`InlineKind::chart_part`); what the part says is
  `engine::chart::ChartSpec` in the ONE derived table `DocumentTree::charts`
  (never serialized; `chart_commands.rs` changes it with the part it was read
  from, a recovery rebuilds it from the retained package and the media of each
  step, `chart::restore_charts`). No spec, no plot, an unread kind
  or too many points = the chart's own frame with "Chart: <title>" in it, never
  a grey box.
- **ONE drawing module, `engine-wasm/src/chart/`.** `draw.rs` turns a spec into
  one `layout::DrawingBox` (paths + laid-out paragraphs), so Canvas2D, Vello and
  PDF paint the same items and a label shapes like any text. Its constants are
  measured off Word's page rendering, in points; `scale.rs` holds the axis
  arithmetic (Microsoft's published automatic limits, 1 / 2 / 5 steps, label
  skipping). A new kind is a `PlotKind` variant (the matches name every place)
  plus one paint function over `Plane` / `Along`; never a second axis layout.
- Names under a plot stand on one line, else break between words, else turn by
  45 then 90 degrees, else every n-th one shows: they never overlap
  (`category_row`, the one place). Data labels are collected (`note`) and
  painted over the whole plot, held inside the chart's box.
- **Two pairs of axes are two `Pair`s over ONE `Plane`** (`draw/axes.rs`, issue
  #948): each has a scale of its own from its own plots, `Room` says what every
  side of the plane needs and is the only place that takes room away, for an
  axis, its title, a data table (`draw/table.rs`) alike. A plot asks its own
  pair where a value is, never the first one. A trend line (`draw/trend.rs`)
  counts for the scale of its pair, a forecast adds empty categories.
- **A place given by hand (`ChartPlace`) changes what it names and nothing
  else**: a title or legend that was moved leaves the plot as wide as it was, a
  plot at a place takes its labels with it (`outer`) or has them outside
  (`inner`). Single labels, the words of a label and a slice pulled out are of a
  POINT (`ChartLabels::at`, `ChartSeries::explosion`): never read them off the
  series.
- **The first plot WITH a series decides the kind** (`Painter::chart` hands it
  down). A file may name a group and put nothing into it: never index
  `spec.plots[0]` or its series, a panic there is a crash on open that the
  recovery repeats. The same goes for a number format, which is the file's own
  text (`format_number`; add an odd one to its list of hostile formats).
- **Built once per key.** `ChartSpec::key` hashes everything the spec holds and
  is part of the paragraph / table layout keys (`chart_key`); the drawing memo
  adds size, scale and `FontStack::fingerprint`. A new `ChartSpec` field that
  changes the picture is in the key by construction (the key hashes the part's
  bytes and the theme), a new layout input is not: add it to `drawn`.
- The words for a chart (a11y `role="img"`, the PDF `/Figure`'s `/Alt`) are
  `chart_description`; an author's own `descr` wins.

## PDF export

- PDF user space has its origin **bottom-left, y-up**; the layout engine is
  **top-left, y-down**. Invert every glyph: `pdf_y = page_height - layout_y`.
  X needs no inversion.
- Fonts embed as `Type0` / `CIDFontType2` with `Identity-H` encoding and
  `CIDToGIDMap /Identity`, **subset** to the glyphs the document shows (issue
  #327, the `subsetter` crate — `format-pdf/src/font_program.rs`). The
  subset renumbers glyph ids, so the 2-byte content-stream codes are the
  SUBSET's ids, never the shaped ones: always emit a shown glyph through
  `FontObj::show_code` (it assigns the id on first use — that is how the
  subset learns which glyphs it needs), and key `/W`, `/ToUnicode` and the
  PDF/A-1b `/CIDSet` by code. Subset names carry a deterministic six-letter
  `ABCDEF+` tag. A face the subsetter rejects falls back to full embedding
  with codes == shaped glyph ids (the pre-#327 output).
- A CFF-outline face (`OTTO` `.otf`, `CFF ` table, no `glyf`) embeds as
  `CIDFontType0` + `FontFile3 /Subtype /CIDFontType0C` (the bare CFF program
  the subsetter rewrote CID-keyed with an identity charset) and **no**
  `CIDToGIDMap` (only `CIDFontType2` may carry one) — issue #361,
  `font_program::Outlines`. TrueType output must stay byte-identical when
  touching the CFF branch.
- CFF test fonts are synthesized at test time from the shipped OFL `.ttf`s
  (`format-pdf/src/cff_test_font.rs`) — never commit a font binary. Keep a
  `Notice`/`Copyright` in any synthesized Top DICT: veraPDF 1.30 mis-scales
  CFF widths when the subset's `FontMatrix` directly follows `ROS`.
- **The `/FontDescriptor` is derived from the face, in ONE place (issue
  #392)** — `font_descriptor::descriptor_metrics`, for both outline
  flavours and both embeddings: the WHOLE face's `head` box (the subsetter
  copies `head` / the CFF `FontBBox`, so the program declares the same
  box), typo-or-`hhea` ascent / descent, `OS/2` cap / x height (else the
  `H` / `x` outline), `post.italicAngle`, `StemV` from a CFF `StdVW` else
  the weight class, flags from `post` / `OS/2` family class / PANOSE.
  Always **Symbolic** (an `Identity-H` CIDFont is addressed by CID, never
  by standard Latin names; veraPDF accepts either flag). Never hard-code
  a descriptor value again.
- Tests that inspect content-stream text decode codes through the font's
  own `/ToUnicode` (`format_pdf::test_support::{to_unicode_cmaps,
  decode_codes}`) — comparing them against `LoadedFont::glyph_id` is wrong
  for a subset font. A test of what a READER extracts uses
  `test_support::extracted_pieces` / `extracted_text` (`/ActualText`
  honoured; pieces are in visual order, so reverse an RTL line).
- **The text layer has ONE cluster model (issue #680).**
  `text_map::run_clusters` groups a run's glyphs into clusters (glyphs
  sharing a source offset) with the text each stands for; the
  `/ToUnicode` harvest (`text_map::harvest`, run BEFORE the contents are
  built) and `show_run` both use it. One decode per glyph id per font,
  from SHOWN glyphs only (a single-glyph cluster's text, first seen wins;
  else the character the face's cmap draws with it; else the cluster's
  leftover text); a cluster whose shown glyphs that map cannot spell
  (a glyph shared by different text; right to left see #797 below)
  is wrapped in `/Span << /ActualText >>` — after `SemCtx::glyph`, so it
  nests inside a tagged export's sequence. A U+FFFC segment keeps its
  glyph decodes (a note reference uses its marker text). What a run shows
  instead of its source bytes is `VisualRun::reads_as`: a symbol's
  character, or the text with a field's value of this page (#784,
  `field_layout::to_source_offsets`; a band's box addresses the part's own
  text too). Never add a second glyph → text path.
- **A line is one line to a reader (issue #797).** Readers collect codes from
  left to right, turn a right-to-left line round letter by letter, and PDFium
  (Chrome, Edge) begins a new line where a code leaves the baseline. So (1) no
  code stands for several right-to-left letters: a glyph they share (لله in Noto
  Naskh, لا in Cairo) keeps its last letter, the others follow as invisible text,
  each behind its own vowel signs (`letter_slots.rs`), and the strokes of a drawn-out
  line in front of it are the code of the first one; (2) every code stands at the pen on the
  baseline: what is drawn beside it (a vowel sign, a lifted letter, the alef of
  لا) is a composite glyph with the way in it (`moved_glyphs.rs`, TrueType only),
  with a thousandth of an em of room (pdf.js), never to the right of the next code
  (condensed text), and one point down among the letters
  (PDFium in a heading; the first letter of محمد, high in Amiri, gets one too); (3) an `/ActualText` is turned round with its line too, and
  pdf.js cuts the line there, so right-to-left text must do without: the harvest
  gives signs to the glyphs without room, the order of the signs of one letter does
  not count (`text_map::same_text`), and what several glyphs draw for ONE letter (the
  lam of لك in Amiri, a Kashida) is one composite that reads as it
  (`moved_glyphs::joined`; a joiner, a no-break space too); (4) a letter whose room
  on the line is far from its own (a twentieth of an em or a third of its own more, a
  sixth of an em less: spaced text, زي and ذك in Amiri; in condensed text every one, or
  Firefox finds no gap behind it) is a composite with that advance;
  the room of spaced text is its letter's, never a sign's (`layout::char_fx`), and a
  space narrower than its font's stands in one `TJ` with a letter, for PDFium passes
  over an object without ink (`narrow_space.rs`, issue #1504); (5) a right-to-left line
  has ONE font and ONE size (issue #1361, `line_font.rs`): pdf.js begins a new piece
  where either changes and never sorts the pieces, so a line with a number in it was
  copied in the wrong order. What another face draws is taken into the font of the
  line's letters, as a simple glyph (`MovedGlyphs::take`); another size is in the text
  matrix; in a left-to-right line only the stretch that is turned round. CFF faces and
  those that may not be cut keep their own font. All of it changes the
  copy of the face that is subset,
  `/W` and the program alike. Look at a change here with PDFium, pdf.js, poppler
  and MuPDF.
- Text below the frame of a box is not in the file (`shown_above`), as on the
  canvas: a clip hides it from the eye only.
- **Pictures are prepared, compressed and dropped one at a time (issue
  #710).** `encode_image` deflates a decoded image as soon as it is
  prepared (a JPEG is BORROWED from the media blob), and the export's
  aggregate budgets (`MAX_EXPORT_IMAGE_PIXELS` decoded,
  `MAX_EXPORT_IMAGE_BYTES` embedded) end in a typed
  `ImageSkipReason::ExportBudgetExhausted` — never hold raw samples past
  their image, never trap. Everything the export drops is a
  `PdfWarning` (#681 text, #711 figures / unpacked file); surfacing them
  in the UI is #190.
- Position every glyph with an explicit text matrix, not the PDF font's
  advances: our `x_advance` carries justification + Kashida adjustments the
  font's intrinsic widths do not.
- **Tagging is opt-in and byte-neutral when off (issue #360).** Only
  `PdfExportOptions::tagged` (always on for `PdfProfile::Ua1`, the tagged
  PDF/A-2u) writes marked content, the structure tree and the PDF/UA
  identification; every other profile must stay byte-identical — sha256
  the tier-a exports before/after (`write_tier_a_exports` in
  `engine-wasm/src/pdf_semantics_tests.rs`). In a tagged export every
  painting operator is inside either a `BDC` with an `/MCID` (real content,
  recorded through `SemCtx` — `tagging.rs`) or an `/Artifact` sequence;
  a new paint pass must pick one (`artifact_begin` / `decoration_pass`),
  or veraPDF's PDF/UA-1 §7.1 check fails. A tagged PDF 1.5+ file is
  re-laid out by `objstm::pack` (object stream + xref stream), so tests
  that search a tagged file for dictionary text go through
  `test_support::searchable_text`.
- **The structure tree tells a text in the order it is read; the page keeps it as
  it is painted (issue #1321).** A right-to-left line stands in the file from its
  end. Every reader of the PAGE turns it round and needs it so: other codes'
  order or a mark inside a line costs pdf.js the spaces between the words and
  PDFium the vowel signs. A reader of the TREE takes the codes as they stand. So
  where the two orders differ (`reading_order.rs` knows each cluster's place in
  the source), the element says its text as `/ActualText`, and its sequences move
  into a `Span` below it that says nothing and that the `/ParentTree` names:
  MuPDF would turn a text it finds right above a sequence round once more. An
  element with other children, or on two pages, has such a pair for each stretch
  of text. Left-to-right text gets nothing and keeps its bytes. A new way to
  write text calls `SemCtx::cluster_done`, or its words are missing there; tests
  read the tree with `test_support::structure_tree`. Known price: Firefox gives a
  screen reader that text a second time, as the paragraph's description.
