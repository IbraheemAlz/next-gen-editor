---
description: .docx round-trip invariants — preserve everything except what was edited.
paths:
  - "crates/format-docx/**"
  - "tools/roundtrip/**"
---

# `.docx` round-trip rules

## Archive handling
- The reader (`crates/format-docx/src/reader.rs`) stashes **every** non-`word/document.xml` archive entry verbatim in `DocxArchive.other_entries`. The writer (`crates/format-docx/src/writer.rs`) emits those entries byte-identical.
- Don't re-serialize `[Content_Types].xml`, `_rels/.rels`, `word/_rels/document.xml.rels`, or any media/headers/footers. Pass-through only. ONE thing takes rows and entries out (`gone_parts.rs` over `rows::cut_relationships` / `cut_content_types`): a note that was deleted, or converted into the other part (#1117, #1340), a picture that another file took the place of (#1237), and a picture, a chart, an embedded object, a SmartArt or a link that was deleted from the text, a header or a footer (#299, #1443), because it must not travel on in the file. A new kind of relationship a person can delete joins `gone_parts::DELETABLE`.
- **A new row in either goes through ONE helper, `opc::rows` (issue #636).** `add_relationships(part, xml, &[NewRel])` / `add_content_types(xml, &[NewType])` insert before the root's REAL end tag (tokenized: a self-closing root is opened up, a prefixed one — `<rel:Relationships>`, `<ct:Types>` — gives the new rows its prefix, `</Relationships >` / a comment naming the end tag are no trap); every source byte stays. No readable root = `DocxError::MalformedXml` naming the part, the save refused — never the part unchanged (the body then named an id nothing declared, a new part nothing reached). A row is "already there" by its PARSED value: a relationship the content names (`NewRel::named` — picture, link, header / footer) by its id, an implicit one (comments, notes, settings, styles, numbering) by type + target. Fresh ids come from one `RelIds` counter (never overflows, never repeats). Both parsers read by LOCAL name. A part the save CREATES needs both rows — `write_docx_raw`'s `implicit_parts` is the list; `styles.xml` / `numbering.xml` minted for a package without one used to get neither (only our reader's fixed-name fallback found them). A new picture never takes a media name some row already points at (its part missing). Harness: `tools/roundtrip` step 72; `docx_roundtrip`'s `check_inserted_picture` + seeds `repro_636_*`; e2e `package-rows.spec.ts`.
- Use `zip = "2"` with `default-features = false, features = ["deflate"]`. Compression method: `Deflated`.

## XML serialization
- `<w:t xml:space="preserve">` on **every** engine-authored text element. Without `preserve`, leading/trailing whitespace gets collapsed; matters for Arabic diacritics + RTL trailing space. Exception (issue #199): a run regenerated inside a *source* run keeps the source `<w:t>`'s attributes, and a source bare `<w:t>` gains `preserve` only when its text now has edge whitespace — the invariant's purpose, without re-spelling every Word run.
- XML escapes: `&` → `&amp;`, `<` → `&lt;`, `>` → `&gt;`. Quotes don't matter inside character data.
- **Forbidden characters (issue #467).** Every text writer goes through `writer::push_escaped` / `push_escaped_attr` (the comments and numbering writers share them — no private copies): a character XML 1.0 cannot carry (`engine::text_input::is_xml_char` is false: C0 other than TAB / LF / CR, `U+FFFE`, `U+FFFF`) is written as `U+FFFD`, never raw, and counted into `WriteNote::ForbiddenCharactersReplaced` on the save report (`save_docx_with_notes` / `write_docx_with_notes`). The input boundary (`engine::text_input`) keeps them out of the model; this only catches a text door that bypassed it, so a note on a real save is a bug to chase. Issue #485 — the save report is no longer dropped: `Engine::save_docx_bytes` lowers it (`engine-wasm/src/save_report.rs`) onto `Event::DocumentSaved.notes`, and the shell shows it. `format_docx::first_forbidden_character` scans every XML part of a package (the fuzz / unit invariant "no saved package holds one").
- Header: `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + `<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">`.
- Footer: `<w:sectPr>…</w:sectPr></w:body></w:document>`. **A document made here says its page (issue #1295):** without a
  size Word takes its own paper. One opened from a file says what its file says and what was changed, never the page we
  assumed for it (`emit_trailing_sect_pr`).

## Parser (`quick-xml`)
- `Reader::config_mut().trim_text(false)` — preserve whitespace inside `<w:t>`.
- Match on `e.name().as_ref() == b"w:t"` (byte comparison, namespace prefix included).
- Track `in_text_elt` flag; `Event::Text(t)` only counts inside a `<w:t>` element.
- Close paragraph on `</w:p>`; emit `<w:p>` boundaries into the `DocumentTree`.
- **Byte space (issue #110).** quick-xml strips a leading UTF-8 BOM from
  its input but does **not** count it in `buffer_position()`. Every
  passthrough / grab-bag capture slices the raw part with reader offsets,
  so a part parser must `strip_utf8_bom` first (`parts/document.rs`) —
  never index the un-stripped bytes. Captures go through
  `grab_bag::slice_element`, which refuses a range that does not start
  with the expected start tag and end on `>` (regenerate beats splicing
  a misaligned range). docx4j / Apache POI write BOM-prefixed parts.
- **Nesting cap (issue #111).** `parts/table.rs` recurses one frame per
  nested `<w:tbl>` and re-scans the remaining subtree at each level; the
  walk stops at `MAX_TABLE_NESTING_DEPTH` (64), keeps the deeper subtree
  as an opaque passthrough block, and reports
  `DocxWarning::TableNestingTooDeep` on `DocxArchive::warnings`. Never add
  an unbounded recursion over attacker-shaped input (POI ships a 5000-deep
  17 KB file).
- **Package limits (issue #348).** Every ZIP entry is read through
  `opc::limits::read_entry_bounded` (`take(limit + 1)`) — never
  `Vec::with_capacity(file.size())`: the central directory's declared size
  is attacker-controlled (a 4 GiB claim trapped the wasm worker).
  `PackageLimits` (64 MiB part / 128 MiB package / 10k entries / XML depth
  256 / 4M elements per part; `read_docx_with_limits`, overridable from
  `Command::OpenDocument.limits`) is checked before any typed walk — the
  XML shape caps run over every part the reader may walk (every `.xml` /
  `.rels` entry but custom XML data and `docProps/*` other than
  `core.xml` — the #353 main part can live anywhere), and depth inside a
  table nested past the #111 cap is not counted (it is opaque bytes). A tag
  holds at most 512 attributes (`MAX_XML_ATTRIBUTES`, issue #1393):
  `attributes()` compares each name with all before it, so whoever reads a
  part that is not measured (`parts/bound_data.rs`, a UTF-16 one in the
  repair) asks `has_too_many_attributes` first. Overflow is
  `DocxError::PackageTooLarge` → `Event::Error { kind: PackageTooLarge }`
  (the shell's File-menu banner), never a trap.
- **Well-formedness (issues #439 / #434).** quick-xml tolerates what it
  never decodes (bytes that are not UTF-8, a raw `&`, control
  characters, junk outside the root, a truncated part), and the writer
  used to replay such bytes from skipped / verbatim regions — text drift
  on a zero-edit save, saves its own reader refused. Every
  WordprocessingML part the reader walks (the main part, the #394
  sibling list, the comment side parts) now goes through
  `opc::well_formed::repair_part` after the #348 shape caps and BEFORE
  the #325 normalisation and any capture. Well-formed → untouched (the
  byte-identical fast path). LEXICAL defects are repaired in place
  (invalid UTF-8 → U+FFFD; an `&` starting no predefined entity /
  character reference → `&amp;` — DTD entities are never expanded; `<`
  in a value → `&lt;`; `]]>` → `]]&gt;`; excluded characters, raw or
  referenced → U+FFFD; malformed / repeated attributes dropped; text
  outside the root and a misplaced declaration dropped; `--` in a comment
  split; elements open at EOF closed; issue #435 — a prefix no `xmlns:`
  binds is bound on the root, to its conventional URI in the part's
  family (`mc`, `wp`, `w14`, … — `mce::conventional_uri`,
  `family::uri_for_prefix`) or to a placeholder `urn:x-nge-undeclared:…`
  that names no namespace, so the first read sees what every later read
  will — the reader used to skip such an element while the writer bound
  the conventional URI on save; `w` / `xml` stay implicit) and reported as
  `DocxWarning::MalformedPart { repaired: true }`: the part is
  regenerate-only like a #325 normalised one (a sibling's repaired bytes
  replace its `other_entries` row). STRUCTURAL defects (an end tag that
  closes the wrong element or nothing, markup cut inside a tag, a second
  root, no root, issue #468 — an element or attribute name that is no XML
  1.0 `Name`, `well_formed::is_xml_name`: a byte flip put `;` `=` `"` or a
  leading digit in it, UTF-32) have no faithful repair: the part is left as
  it is with `repaired: false` — the main part's typed parse refuses it
  (typed error → `DocumentUnreadable`), a sibling reads as before. Issue
  #468 — a UTF-16 part (BOM, LE or BE) is DECODED to UTF-8 before the scan
  (`char::decode_utf16`; an unpaired surrogate / odd trailing byte → U+FFFD;
  `encoding="UTF-16"` rewritten to `UTF-8`), reported `repaired: true` with
  the encoding named, and held to the #348 shape caps again; the decoded
  bytes replace the source's, so every save writes it as UTF-8. A main part
  whose root is no `document` (junk spliced in front wraps the real root —
  the writer's synthesized root cannot re-declare the wrapped root's
  bindings) goes through `well_formed::unwrap_main_root`: exactly ONE
  WordprocessingML `document` inside (outermost, either family) → the part
  is unwrapped to it (wrapper and siblings dropped, declarations the wrapper
  chain contributed added to the element's start tag, `repaired: true`);
  none or several → `DocxError::MalformedXml` (typed `DocumentUnreadable`),
  never a part the writer cannot declare; a root that is no WordprocessingML
  at all still reads as `NotWordprocessingMl`. Seeds
  `fuzz/corpus/docx_reader/wf_*.docx` (`fuzz::well_formed_docx_seeds`, pinned
  by `well_formed_seeds_are_committed`; `run_docx_roundtrip` also takes a raw
  `PK` package). `check_part_xml_well_formed` (the
  save-side gate) runs the same scan (`well_formed::defects`), and the
  `docx_roundtrip` fuzz target asserts a save's re-read needs no repair.
  Harness: `tools/roundtrip` step 60 (`malformed.rs`); seeds
  `fuzz/corpus/docx_roundtrip/repro_*`. Issue #468 — a `<!DOCTYPE>` is a
  lexical defect too (dropped from the prolog, XML declaration kept), and
  the same scan is the PRODUCTION save gate: `write_docx_inner` scans the
  main part in memory before it is deflated and every other XML part whose
  bytes differ from the source package's (`well_formed::verify_saved`);
  a defect is `DocxError::MalformedXml` naming the part and the first
  offending offset, which the engine answers as `Event::Error { kind:
  Internal }` with no bytes and the document untouched. Cost on the 12.6 MB
  corpus part: ~ the scan itself (≈ 17 % of save time, half of it quick-xml
  tokenization) — item 6 of #468 (fold it into `check_xml_part`) is the fix.
- **"Open what can be read" (issue #496): a repair on request, never by
  itself.** `OpenDocument.limits.repair` (absent = refused as before) →
  `read_docx_repaired`: `opc::salvage` makes a sound list of parts out of the
  damaged bytes and hands it to the SAME reader; `opc::mend` closes a part's
  markup. The main part is tried as it is, mended, then as its words alone.
  What a lost part leaves behind is made good, or Word refuses the saved file: a
  grey picture, an empty header or note, no relationship that leads nowhere. A
  picture, shape, chart or formula that lost a part (the text breaks off in it,
  a tag or an attribute cannot be read, its start is gone) goes as a whole
  (`mend.rs`, #1422) and is reported as a missing picture; the text of its
  boxes stays, behind the paragraph. A setting (`<w:jc>`) that lost the start of
  its `<w:pPr>`, or of the paragraph around that, gets it again: `SETTINGS` in
  `mend.rs`, by the lists of `schema/ct_*.rs`, so a new setting belongs in those.
  Sound markup goes through unchanged (a test over all fixtures).
  The limits hold as in any open. Each kind of loss is ONE warning
  (`DocxWarning::Damaged`, `DamagedPart`) that names the parts; a file without
  any text left is refused. The shell opens the result under a new name
  ("Report (repaired).docx") and forgets the file's handle, so Save never writes
  over the damaged one (`@nge/ui` `repairOffer.ts`). e2e:
  `open-repaired.spec.ts`.
- **A U+FFFC among a file's letters is left out (issue #619)**, in `.docx` and
  `.doc`, as at every text door: in the model it is the mark of an object.
  `engine::check_object_marks` is the rule (one mark, one object), asserted
  after every command by the `rpc_command` fuzz target. Harness for this and
  the next odd shapes: `odd_files_tests.rs`.
- **Block placement (issues #536 / #530).** The body walk
  (`parts::document`) takes a `<w:p>` (start or self-closing) or a
  `<w:tbl>` for a block ONLY at block level — directly in a block container
  (`<w:body>`, a header / footer root, a note, a comment) or a block-level
  wrapper inside one; story containers are skipped whole before. Anywhere
  else — before / after / around `<w:body>` (an unclosed `<w:p>` the EOF
  repair closes after `</w:body>`), inside another paragraph (the same
  repair nests the paragraphs after an unclosed one), inside a `<w:sectPr>` —
  the walk fails with `parts::document::misplaced_block`
  (`DocxError::MalformedXml`, offset + class only): the main part is refused
  (`DocumentUnreadable`), a header / footer / note part reads as absent, a
  text-box story stays an opaque object. Such an element used to be a block
  while its bytes ALSO rode the envelope or the enclosing paragraph's
  capture, so a zero-edit save duplicated or lost text. No faithful repair
  exists (where did the producer mean the paragraph to end?), so this is the
  #434 structural-defect policy, not a repair. Tests
  `reader_block_placement_tests` (fixtures
  `crates/format-docx/tests/fixtures/malformed/`), seeds
  `fuzz/corpus/docx_roundtrip/repro_{491,492,511,530,536}`.
  **Cell blocks obey the same rule (issue #564).** The table walker
  (`parts::table`) asks the SAME function for each of its own blocks
  (`refuse_misplaced` -> `parts::document::misplaced_block`, place
  `BlockPlace`): a `<w:p>` / nested `<w:tbl>` is a cell block only inside a
  `<w:tc>`, outside an open cell paragraph and outside `<w:tcPr>`; a `<w:p>`
  inside a cell paragraph (it used to overwrite the paragraph's start offset:
  the cell read as the INNER paragraph only, the outer text dropped — a
  zero-edit save kept the text, so `docx_roundtrip` never saw it), a
  `<w:p>` / `<w:tbl>` straight in a `<w:tbl>` / `<w:tr>` / `<w:trPr>`, and a
  `<w:p>` in a `<w:tcPr>` are refused (`MalformedXml`: "outside a table cell" /
  "inside cell properties" / "inside a paragraph", offset part-relative —
  `parse_table_bytes_at` takes the table's `base`, a nested table adds its
  start). The three places that swallowed a table walk's error pass a
  `MalformedXml` up and keep every other error opaque
  (`error::opaque_unless_refused`): the body walker's table call (so header /
  footer / note parts read as absent, a text-box story stays an object), the
  nested-table recursion, and `parse_cell_paragraph` (the body walk of a cell
  paragraph — reachable only through what the table walk skips whole, such as
  a `<w:p>` in a paragraph-level `mc:AlternateContent` branch — now returns
  `Result`; its refusal names the cell paragraph's offset, the re-rooted
  parse's own offsets are not part-relative). Keep new per-level work out of
  line (`push_cell_paragraph`, `refuse_misplaced`): the walk's frame
  recurses once per nesting level and `sixty_nested_tables_still_read` runs
  on a 2 MiB debug stack. Tests: `reader_block_placement_tests` (#564
  section), seeds `fuzz/corpus/docx_roundtrip/repro_564_*.docx`
  (`fuzz::cell_placement_docx_seeds`, written by `examples/regen-seeds`),
  e2e `open-damaged.spec.ts`.
  **So do a table's rows and cells (issue #620).** `refuse_misplaced` also
  holds a `<w:tr>` to the table (not in a row, a cell, a paragraph, a
  property element) and a `<w:tc>` to a row: the walk opened one on every
  start tag, so a nested one REPLACED the one being read — its text left the
  model silently, and the first edit of the table left it out of the file.
  Wrappers around rows / cells (`<w:sdt>`, `<w:customXml>`, an
  `mc:AlternateContent` branch) are transparent; a self-closing `<w:tr/>` /
  `<w:tc/>` carries nothing and is not refused. Harness: `tools/roundtrip`
  step 73; seeds `repro_620_*`.
- **A run's content needs an open paragraph (issue #719).** The
  paragraph-content half of the placement rule: a `<w:r>` that CARRIES
  content (text, a break / tab, a symbol, a picture or note-reference
  anchor — i.e. a non-empty `run_text` at its `</w:r>`) with no `<w:p>` open
  — between blocks, before / after `<w:body>`, directly in a header / footer
  root or a block-level `<w:sdtContent>`, inside the body's `<w:sectPr>` —
  is refused by `parts::document::misplaced_run` (`DocxError::MalformedXml`,
  "a run at byte N stands outside a paragraph / inside section properties,
  where no run may stand"; the same refusal path as a misplaced block: main
  part = `DocumentUnreadable`, header / footer / note = absent, text box =
  opaque object). Its text used to fall into the paragraph accumulator and
  land on the NEXT paragraph that closed. NOT
  refused: a run with no content (`<w:r/>`, properties only, field
  characters only — #358 reports those as `StrayFieldChar` and they add no
  text; its bytes are kept between the blocks), and a run inside `<w:pPr>`
  (its text is read into the paragraph and a regenerating save hoists the run
  into the paragraph's content, so nothing is lost or doubled — measured). The
  table walker reads no text
  from a run outside a cell paragraph, so it needs no rule. Same family:
  `<w:footnoteReference>` / `<w:endnoteReference>` / `<w:footnoteRef/>` /
  `<w:endnoteRef/>` are run content (`in_run`), like `<w:t>` (#482) —
  outside a run they are ignored, never an inline object with no U+FFFC.
  Tests `reader_block_placement_tests` (#719 section, fixture
  `tests/fixtures/malformed/issue_719.docx`), seed
  `fuzz/corpus/docx_roundtrip/repro_719` (pinned by the fuzz crate's
  `the_536_cluster_reproducers_open_as_document_unreadable`).
- **Measures (issue #349).** Page geometry, `<w:ind>`, `<w:spacing>` and
  table widths go through `schema::measure` (`attr_measure*`): integer or
  decimal twips, ECMA universal-measure units (`in` / `cm` / `mm` / `pt` /
  `pc` / `pi`), never `NaN` / infinite (unusable → the default +
  `DocxWarning::InvalidMeasure`), clamped to ±31 680 twips (Word's 22 in;
  pages ≥ 144) with `DocxWarning::MeasureClamped`. Never parse a measure
  with `f32::from_str` (it accepts `NaN`). Deep helpers report through
  `error::warn` into the read's sink (`collect_read_warnings`; a no-op in
  the writer's re-parses). Verified-reuse equality never uses float `==`:
  `writer::same_section_props` compares geometry by bits.
- **Drawing EMU (issues #407 / #459).** DrawingML / VML extents and offsets
  go through `measure::emu` (`attr_emu`, `text_emu`, `css_length_emu`):
  never `NaN` / infinite (`DocxWarning::InvalidMeasure`), clamped to
  `engine::MAX_DRAWING_EMU` (22 in = 20 116 800 EMU, `EmuClamped`) — the ONE
  number the reader, `emu_guard` (engine-wasm: `ResizeImage` / `MoveImage`
  are refused `OutOfRange` outside `1..=bound` / `±bound`), `InsertImage`
  and the HTML paste door share. `wp:wrapPolygon` vertices
  (`wp_anchor::parse_wrap_fragment`) read through `attr_emu_required`: a
  malformed `x` / `y` (or an absent one) drops the WHOLE polygon (layout
  falls back to the extent rectangle, the source element stays verbatim) —
  never a partial polygon. A NEW command field carrying a drawing extent or
  offset must be added to `emu_guard::check_command`.
- **Crop, rotation and mirror of a picture (issue #191).** `<a:srcRect>` and
  `<a:xfrm rot flipH flipV>` (VML: `croptop` … and the style's `rotation` /
  `flip`) read into `InlineKind::Image::framing` (`engine::ImageFraming`,
  additive; absent = whole and upright). `width_emu` / `height_emu` are the
  UNROTATED frame, what `<wp:extent>` says (#868, measured). Angles are 60 000ths
  of a degree, CLOCKWISE (`ST_Angle`), folded into one turn; the mirror comes
  before the turn. Crop edges are 1000ths of a percent (Strict `"12.5%"` too), a
  negative one is PADDING (an unpainted margin), held to -10 000 % ..= 100 %
  with `DocxWarning::CropClamped`; garbage is `InvalidMeasure` and reads as 0.
  `measure::attr_crop_edge` / `attr_angle` read them, `repair_bounds` holds a
  restored one, `first_image_beyond_bound` scans it. A picture inside a group,
  canvas or shape has no framing of its own.
- **Page colour, watermark, horizontal line (issue #860).**
  `parts/page_vml.rs` reads exactly two VML shapes, `v:shape` + `v:textpath`
  (absolute: a text watermark) and `v:rect o:hr="t"` (a horizontal line); any
  other `<w:pict>` goes on to the text box / picture readers. The source element
  is written back while `is_current`, else `element` writes Word's own markup.
  `DocumentTree::try_set_watermark` is the one writer of watermarks: the default,
  first-page and even-page header of every section, also one no page uses yet, a
  missing one created, the header text kept. A watermark is what Word NAMES one
  (`PowerPlusWaterMarkObject`, `WordPictureWatermark`: `watermark::as_watermark`);
  any other text path of a header is WordArt somebody placed
  (`Watermark::word_art`; its place and its wrap are read, and written where there
  are no source bytes, #581), and the watermark commands leave it alone. The page
  colour is two facts in two parts,
  `<w:background w:color>` (`page_background.rs`; a `w:themeColor` beside it is
  `DocumentSettings::page_color_theme` and wins over the cached RGB, #938) and
  the `displayBackgroundShape` toggle. A `<v:background>` fill (gradient, picture,
  texture) is `page_fill` (#935): never changed, and gone with any colour chosen
  for the page. The model has one exactly while the element has, also where
  nothing is drawn (a pattern, a missing picture): so a save knows which was
  taken away. A floating VML picture
  (`v:imagedata` in an absolutely placed shape: Word's picture watermark) is a
  picture with an anchor (`page_vml::picture_anchor`), its washout
  (`gain` / `blacklevel`, `<a:lum>`) is `ImageFraming::washout` (#934); any
  other absolutely placed VML shape has no size.
- **Shapes, groups, VML, SmartArt (issue #856).** `parts::shape` lowers an
  object's bytes into `InlineObject::drawing` once the whole package is there
  (`opc::archive::lower_shapes`: theme, `<v:shapetype>`s, the `dsp:` part and
  the pictures of a group come from other parts); `shape_vml` does the same
  for `<w:pict>`. `mc:AlternateContent` is resolved first (`schema::mce`), so a
  `Choice` and its `Fallback` are never both read. Group space is folded into
  each shape's frame at read time (`chOff` / `chExt`, nested turns and flips),
  guides, paths, stops and shapes are capped, nesting is walked with a bound.
  - What is written once and read by many (a `<v:shapetype>`, a `dsp:` part)
    counts against ONE budget per document, `PartScope::again` (the package's
    size + `MAX_READ_AGAIN`): a new part that objects share is counted there.
    A group's own units (`GROUP_COORD`) may exceed a page; the drawing that
    comes out is bounded by `repair_bounds`, last in `lower_object`.
  - The scan of the bytes knows only the FIRST VML shape of an object, so the
    size and the anchor of a VML object are `Lowered`'s (#990). A
    `<v:line>` stands where `from` / `to` say (added to the anchor) and its
    direction is the style's `flip`. VML leaves zeros out (`from=",9pt"`):
    read a pair with `shape_vml::places`.
  - Texts inside texts stop at `MAX_TEXT_BOX_NESTING` here too
    (`textbox::inside_a_story`), or no snapshot of the document restores.
  - The model is a READ-ONLY view: an object with a drawing is written from
    its source bytes, so a zero-edit save and an edit beside it change nothing
    in it. A resize, a drag, a turn or a new wrap patches the extent, the
    object's own `<a:xfrm>` (the group's, never a member's: #1099), the
    positions and the wrap element (`schema::drawing_patch`, the #191 patch).
    A group that names no `<a:chExt>` gets one before its size changes, or its
    members would not grow with it. What is VML, and the VML twin in the `mc:Fallback` of an
    `mc:AlternateContent`, says it in its `style`, its points and its
    `<w10:wrap>` (`schema::vml_patch`, #941); a text box goes the same way
    (#167). `drawing_patch::is_current` is the ONE question whether bytes still
    describe their object. A NEW field of `engine::Drawing` needs its bound in
    `Drawing::repair_bounds` (exhaustive destructure).
  - Not read: the theme's own effects (`<a:effectRef>`), the effects of a group,
    shadows and compound lines of VML and `.doc`, glow, reflection, 3-D (#942).
  - An object with exactly ONE `<w:txbxContent>` stays a text box; one with
    several becomes an atomic object (`InlineKind::Image` with no picture),
    because the story writer puts one story into every `<w:txbxContent>` of
    its object.
  - Word's horizontal line and a floating text path (a watermark) are no
    shapes: `parts::page_vml` reads them first (#860, above) and
    `lower_object` leaves those kinds alone. WordArt in the text is a
    labelled frame (#944).
  - Fixture `tests/fixtures/shapes_document.xml` (Word for the web's rendering
    of its rows was the reference). Harness: `tools/roundtrip` step 165.
- **Font sizes (issue #501).** A person sets a character at 1 pt .. 1638 pt
  (`engine::MIN_FONT_SIZE_PT` / `MAX_FONT_SIZE_PT`), a document holds one from
  half a point (`MIN_STORED_FONT_SIZE_PT`, `<w:sz w:val>` 1..=3276; 0 is shown
  like 1: measured, #1039). The reader's `<w:sz>` / `<w:szCs>`
  (`ct_rpr::half_points` - also a digit string past `u32`) CLAMP into that with
  `DocxWarning::MeasureClamped` (`attr` `w:sz/@w:val` / `w:szCs/@w:val`, the
  value in twips; source bytes kept, so the verified `<w:rPr>` passthrough
  still holds), the HTML paste door clamps (a non-finite `font-size` is
  dropped), the writer never spells a size outside the bound, and
  `engine-wasm` `font_size_guard` REFUSES (`OutOfRange`, field named) an
  `ApplyFormatting.attrs.font_size`, a `ModifyStyle` run size and the harness
  `px_size` fields outside it. A NEW command field that sets a font size must
  be added to `font_size_guard::first_refused`; `rpc_command` checks
  `first_font_size_beyond_bound` after every size-setting command.
- **Page / paragraph point fields (issue #503).** Word holds a margin, indent,
  paragraph spacing, tab position and column gutter to 22 in (1584 pt =
  31 680 twips), a page side to 0.1..=22 in, and a "Multiple" line spacing to
  0.06..=132 lines; `engine::point_bounds` is the ONE module (constants,
  predicates, `first_point_field_beyond_bound`, `fit_margins_to_text_area`).
  The reader's per-attribute clamp is `schema::measure` (`TWIPS` /
  `SIGNED_TWIPS` / `PAGE_SIZE`, #349 / #407 — `w:pgSz`, `w:pgMar`, `w:ind`,
  `w:spacing`, `w:tab`, `w:cols w:space` all go through it, nothing to add);
  what no single attribute shows — four margins that together leave less than
  0.1 in of text area — `SectPrAccum::into_geometry` repairs
  (`fit_margins_to_text_area`, `DocxWarning::MeasureClamped` naming
  `w:pgMar/@w:…` with a "margins leave" note; the source bytes stay, so the
  verified `<w:sectPr>` passthrough re-derives the same repaired model).
  A top / bottom margin below zero is an EXACT one (issue #872, `render.md`):
  `PageGeometry` keeps the sign (`.docx` and `.doc`, reader and writer), the
  bounds count its magnitude, everything outside the model gets the distance
  (`Section::page_geometry`, the section-geometry reply), and
  `SetPageMargins` with that same distance leaves it exact (harness:
  `tools/roundtrip` step 242).
  HTML paste imports none of these properties. `engine-wasm` `point_guard`
  REFUSES (`OutOfRange`, field named) `SetPageMargins` and
  `SetPageSetup.margins` (0..=1584 each),
  `SetColumns.gutter_pt` (0..=1584), `SetParagraphIndent` (±1584),
  `SetLineSpacing.multiplier` (≤ 0 clears, else 0.06..=132),
  `SetParagraphSpacing.{before_pt, after_pt}` (0..=1584 each, #815),
  `SetTabStops.stops[i].position_pt` (±1584) and `ModifyStyle`'s paragraph
  patch; `DocumentTree::try_set_page_setup_at` (every page-setup command,
  #874) also refuses a page that leaves under 0.1 in of text area on THE
  SECTION'S page as it will lie: margins too wide, or a turn that makes them so.
  A NEW command field carrying such a measure must be added to
  `point_guard::first_refused`; `rpc_command` checks
  `check_point_fields_for_fuzzing` after every command that can set one.
- **Border stroke widths and the tab-stop list (issue #503, residue).** Word
  draws a line 1/4 pt ..= 12 pt (`w:sz` 2..=96 eighths of a point, #926; a
  `none` / `nil` edge paints nothing, so it may also be 0) and keeps 64 tab
  stops per paragraph: `engine::border_bounds` (`MAX_BORDER_EIGHTH_PT` /
  `MIN_BORDER_EIGHTH_PT`, `border_size_in_bound`, `clamp_border_eighth_pt`,
  `first_border_beyond_bound`) and `point_bounds::MAX_TAB_STOPS` are the ONE
  pair. The reader's `w:sz` on every paragraph / page / table / cell edge
  (`ct_pbdr::border_size_eighth_pt` — `parse_pbdr_stroke` for `pBdr` +
  `pgBorders`, `parts::table::parse_border_stroke` for `tblBorders` /
  `tcBorders`; a digit string past `u16` clamps, it no longer reads as the
  default 4) CLAMPS with `DocxWarning::MeasureClamped` (`w:top/@w:sz`, the
  value in twips = eighths x 2.5; source bytes kept), the `<w:tabs>` reader
  keeps the first 64 stops and reports one `MeasureClamped { attr: "w:tabs" }`
  per list (`twips` = the kept count; `detail()` words it), HTML paste
  clamps `border: Npx` (a non-finite number is no width), `engine-wasm`
  `border_guard` REFUSES (`OutOfRange`, field named) a stroke width outside
  the range on `SetCellBorders` / `SetParagraphBorders`
  (`borders.<edge>.size_eighth_pt`), a distance over 31 pt with it, and
  `point_guard` a `SetTabStops` list
  over 64 (`stops (tab stop count)`), and `repair_bounds` clamps / truncates on
  restore. `first_point_field_beyond_bound` now covers both, so every
  `rpc_command` / `snapshot_decode` / `docx_reader` invariant holds them. A NEW
  command field carrying a `BridgeBorderStroke` must be added to
  `border_guard::first_refused`; `w:bar` is not modelled (nothing to clamp).
- **Restore and replay are doors too (issue #503, item 1).** A crash-recovery
  snapshot's bytes are neither guarded nor read by the reader, so
  `Engine::restore_snapshot` runs `DocumentTree::repair_bounds`
  (`engine::bounds_repair`, beside `repair_text_offsets` #686, which
  superseded #283's `repair_revision_ranges`) over EVERY undo-window entry: every run / mark / tracked-format / style / document-
  default font size into 0.5..=1638 pt (a NaN size becomes unset), every margin
  / page side / header offset / gutter / indent / spacing / line height / tab
  stop into the `point_bounds` limits (a NaN resets to the A4 value; margins
  that swallow the page go through `fit_margins_to_text_area`), plus the
  sticky `pending_format` and the layout config's `px_size`. It walks body,
  cells, text boxes, headers, footers, notes and the style table with an
  explicit worklist (no recursion), and covers exactly what
  `first_font_size_beyond_bound` / `first_point_field_beyond_bound` check
  (both scans now also reach styles, header / footer / note stories and
  tracked-format `prev_attrs`) — so `snapshot_decode` asserts both rules after
  a restore and after `Command::Recover`; there is no restore exemption.
  `Event::Recovered.bounds_repaired` counts the CURRENT document's repairs
  (not once per undo step); the replay runs the logged tail through the same
  guards as a live command and `Recovered.refused_commands` counts the
  commands they answered `OutOfRange` / `InvalidArgument` (skipped; a subset
  of `applied_commands`, which has always counted every replayed command —
  the worker logs a command whatever it answered, so a live-refused one is
  refused again on replay). The shell surfaces them as
  `RecoveryInfo.boundsRepaired` / `refusedCommands`, the `bounds-repaired` /
  `commands-refused` `recoveryNotices()` and a Dev HUD "Losses" entry. A NEW
  model field that holds a font size or a point measure must be repaired in
  `bounds_repair.rs` AND scanned in the matching `first_*_beyond_bound`.
  **Issue #679** — the walk is an EXHAUSTIVE destructure of every struct it
  visits (`Paragraph`, `ParaProperties`, `SpanStyle`, `InlineObject` + kinds,
  `FloatAnchor`, `TextBoxStory`, `Table` / `TableRow` / `TableCell` + their
  properties, `SectionProps`, `PageGeometry`, `LineNumbering`): a new field
  does not compile until it is repaired or classified with the reason it
  needs no bound. It also holds every drawing measure (extents, insets,
  outline width, fixed offsets, `simplePos`, wrap distances, polygon vertices
  — the reader's `EMU_EXTENT` / `EMU_COORD`, scanned by
  `first_image_beyond_bound`, which now walks headers / footers / notes too),
  every table measure (grid columns, preferred `dxa` widths, cell margins,
  row heights: `TWIPS`; the indent: `SIGNED_TWIPS` — scanned by
  `first_point_field_beyond_bound`; the `.doc` importer clamps a grid column
  to 22 in too), the line-number distance and the list indents (numbering
  levels + `Paragraph::resolved_list_indent`). The
  column count is held to Word's 1..=45 (`MAX_COLUMNS`, #729) at every door —
  reader, `SetColumns`, `.doc` import, snapshot restore, this scan — like the
  explicit `<w:col>` list (#460, with its widths / spaces). Not bounded, by
  design: `grid_span` (every consumer reads `.max(1)`), `pgNumType w:start` (#732: any `u32`; `PageNumType::number`, the ONE page-number rule, saturates and letters past `MAX_LETTER_COUNTER` are decimal), a drop cap (derived from
  the grab bag, clamped there). `snapshot_decode` asserts the picture scan
  after a restore and `Engine::check_history_for_fuzzing` (every undo-window
  entry holds every scan) right after it.
  **Issues #686 / #687 — byte offsets are a door too.** `restore_snapshot`
  also runs `DocumentTree::repair_text_offsets` (`engine::offset_repair`, ONE
  worklist pass over body, cells and text boxes at any depth, headers,
  footers, notes): style spans clamped + snapped to char boundaries, sorted,
  made disjoint, empties dropped; an inline object whose `at` is not the
  start of a U+FFFC (or a second object on one sentinel) DROPPED — never a
  sentinel inserted, which would shift every other offset table; revisions /
  hyperlinks clamped + snapped, empties dropped; fields clamped + snapped
  (`start <= end`, empty kept); a comment range whose end addresses no body
  paragraph dropped, offsets snapped. It supersedes `repair_revision_ranges`
  (which skipped text boxes and deep tables). The count joins
  `bounds_repaired`, taken on the entry `UndoStack::history_current` says the
  rebuilt stack installs (the inline package rehydrates against the same
  entry). `engine::check_text_offsets` is the executable rule, asserted by
  `Engine::check_invariants_for_fuzzing`; `snapshot_decode` also copies the
  restored document (Select All + `GetSelectionAsClipboard`). Seed:
  `fuzz/corpus/snapshot_decode/repro_686_offsets`. e2e:
  `restore-hostile-offsets.spec.ts`.
- **Namespace prefixes (issues #325 / #394).** The parsers match literal
  qnames (`w:p`), so every WordprocessingML part the reader walks — the
  main part, `styles.xml`, `numbering.xml`, `settings.xml`, the note
  parts, `comments.xml` and every header / footer the main part's rels
  name — has its root classified first (`NamespaceScope::classify_root`).
  A part binding WordprocessingML to another prefix (or as the default
  namespace) is rewritten by `schema::ns_normalize::canonicalize_prefixes`
  and reported as `DocxWarning::NonCanonicalNamespaces { part, .. }`; a
  sibling's normalised bytes REPLACE its `other_entries` row, so the
  parsers, the verbatim passthrough, in-place patches (`comments.xml`)
  and the tree's source package all see one spelling. Such a part is
  regenerate-only (its zero-edit save is not byte-identical to the
  source — `tools/corpus-native`'s `normalized_parts`); canonical parts
  and parts the reader never walks stay verbatim.
- **Paragraph borders (issues #352 / #395).** `<w:pBdr>` is read by
  `schema::ct_pbdr` for paragraphs AND styles / docDefaults
  (`parts::styles`). Borders cascade PER EDGE (`ParaProperties::
  merged_with`); an explicit `w:val="nil"` / `"none"` is a set
  `BorderStyle::None` edge (painted by nothing) so it removes an
  inherited one. A logical `<w:start>` / `<w:end>` edge is stored in the
  slot its OWN properties' `direction` names (+ `border_spelling`), and
  every cascade — the reader's `StyleResolver::resolve_paragraph`, the
  engine's `recompute_paragraph_props` / `resolve_style_cascade` — goes
  through `ParaProperties::cascade`, which re-orients each level to the
  paragraph's FINAL direction (`oriented_borders`) before folding, so a
  style's `<w:start>` lands where the paragraph's (cascaded) `<w:bidi>`
  says. Never fold paragraph properties with a bare `merged_with` loop.
  Issue #432 — `SetParagraphBorders` stores the borders it sets as the
  paragraph's DIRECT `<w:pBdr>` (`direct_overrides.borders`,
  `engine::StyleCascade::set_direct_borders`): an edge left as shown keeps
  what the paragraph had (its stroke with `w:space` / `w:shadow` /
  `w:frame`, or inheritance; a command that says `shadow` sets it and ends
  `w:frame`, #1170), an edge set to the style's inherits, a
  cleared style edge is Word's explicit `w:val="none"`; `props.borders` is
  the cascade's answer. So `ApplyStyle` / `ModifyStyle` keep them and the
  writer has them; the picker's read-back reports painted edges only.
- **What a paragraph says itself is decided in the model (issues #217 /
  #431):** `direct_overrides`; `writer::own_props` writes it. A command that
  sets what shows under the paragraph anyway leaves it to the style, as Word
  stores a difference. The one rule, with the table of all properties, is
  `engine/src/direct_format.rs` (`.claude/rules/text-model.md`). "None" over a
  style's value is said out loud (`BorderStyle::None`; `NO_COLOR`, read
  through `ParaProperties::shade`; `page_break_before: Some(false)`).
  Harness: step 338.
- **A border tool never writes what the user did not set (issue #657).** The
  command names its edges (`edges`); the others stay every paragraph's own.
  `BridgeBorderStyle` has every line style of `ST_Border`, a variant's name IS
  the token but for its first letter (`engine-wasm/src/border_wire.rs`, the one
  conversion, no table), and a picture border is `Art`: read back, never asked
  for, an edge sent with it stays. Over several paragraphs `borders_apart` says
  where the lines differ (`paragraph_borders_mixed`) and where only the distance
  does (no `space_pt`). The distance (0 to 31 pt) and the line between two
  paragraphs (`between`) are in the same command (#824). The dialog's rules are
  `packages/ui/src/borderDraft.ts`.
- **Paragraph spacing cascades per gap, zeros included (issue #623).**
  `w:before` / `w:after` each come from the last level that NAMES them
  (§17.3.1.33), and an explicit `"0"` names one: the reader records it
  (`ParaProperties::set_space_before` / `set_space_after` →
  `spacing_zero`, serialized only when set), `merged_with` folds each gap
  on its own, the writer spells a named zero, `writer::own_props` leaves
  each inherited gap out on its own. "Table Grid", "No Spacing" and every
  Word heading rely on it. Set a gap through the setters, never by
  assigning `spacing.after_twips = 0`. The automatic gaps
  (`w:beforeAutospacing` / `w:afterAutospacing`, `ParaProperties::
  auto_spacing`, tri-state each) cascade the same way and win over the
  number beside them (`gaps_twips`), except under
  `<w:doNotUseHTMLParagraphAutoSpacing/>`; `<w:contextualSpacing>` is
  `contextual_spacing`, written like `widowControl` (#840, below) — issue #818.
- **The `<w:pPr>` children the model reads and keeps as bytes have ONE list
  (issue #840): `ct_ppr::ppr_child_is_read_only`** (`outlineLvl`,
  `suppressAutoHyphens`, `suppressLineNumbers`, `contextualSpacing`,
  `widowControl`). Their bytes ride the paragraph's grab bag, their value
  joins its direct properties, and the writer spells the direct value only
  where no bag does (`writer::keep_own_values`: a pasted paragraph, one read
  from a `.doc`, #1103), never an inherited one. A read-only arm of `apply_ppr` missing from the list is
  read from a STYLE and skipped in the paragraph: an own
  `<w:widowControl w:val="0"/>` kept Word's default "on". Harness:
  `tools/roundtrip` step 241.
- **Indents cascade per attribute, zeros included (issue #819).**
  `engine::Indent` records its explicit zeros (`Indent::zero`; set through
  `set_start` / `set_end` / `set_first_line` / `set_hanging`), `Indent::over`
  is the ONE fold (`firstLine` / `hanging` are one part, §17.3.1.12),
  `writer::ind_xml` the one writer (paragraphs, styles, numbering levels),
  `Indent::without_inherited` leaves each inherited part out. A command's
  zero (the ruler, Backspace out of a list, a list moved to the margin) is
  spelled only where it holds an inherited indent off (`Indent::zeros_over`).
- **An indent is written `w:left` / `w:right`, an alignment `left` / `right`
  (issue #1203; `writer::{ind_xml, jc_val}`, paragraphs, styles, list levels,
  tables).** They mean the leading and the trailing side, right-to-left
  included, and Word for the web reads nothing else in a Transitional file:
  with `w:start` / `jc="end"` lists stood without indent and right-aligned
  text at the left (measured 2026-12-24). A Strict package gets `start` /
  `end`. The reader takes both; where a file has both, `w:left` counts.
- **A changed `<w:spacing>` / `<w:ind>` is spliced attribute by attribute
  (issues #819 / #815, `ppr_splice::leave_to_cascade`).** What the source
  did not spell and the edit did not change stays with the cascade: a line
  spacing change no longer bakes the template's `w:after="160"` into the
  paragraph. Harness: `tools/roundtrip` steps 90 - 92
  (`paragraph_spacing.docx`).
- **List bindings (issues #630 / #451).** The list a paragraph is in is
  ONE rule, `ParaProperties::list_binding` over the cascade: its own
  `<w:numPr>` (`direct_overrides.list_item`, which the reader fills;
  `numId` 0 = Word's removal), else its style chain's. `Paragraph::list_item`
  mirrors it — the reader, `StyleCascade::recompute` (ApplyStyle, the
  `w:next` split, ModifyStyle, every minted paragraph) and the list
  commands (`StyleCascade::bind_list`: ToggleList / ChangeListLevel /
  list off are DIRECT formatting; leaving a style's list writes `numId` 0)
  — and the callers re-stamp the markers (`with_list_markers_refreshed`;
  a structural edit that mints a paragraph the cascade made a list item —
  a default style carrying a `<w:numPr>` — through
  `with_minted_list_markers`: table / row / column insert, split cell,
  typing into an empty body).
  The writer spells only the paragraph's own binding
  (`Paragraph::direct_list_binding`: an inherited list stays on
  `styles.xml`; a hand-built `list_item` with no direct record still
  writes), `SourcePPr::list_item` records the direct one, and a changed
  `<w:numPr>` splices child by child (`ppr_splice`): `<w:ilvl>` /
  `<w:numId>` re-written, `<w:numberingChange>` / the tracked `<w:ins>`
  kept. A style's binding is its `<w:numPr>` on every style writer
  (`styles_patch` splice, an appended style, `build_styles_xml`,
  docDefaults). Harness: `tools/roundtrip` step 70
  (`list_style_numbering.docx`).
  **Its two halves cascade apart (issue #651).** What a level SPELLS is an
  `engine::NumPr { num_id, ilvl }`, both optional (`ParaProperties::
  list_item`, `SourcePPr::list_item`), folded half by half
  (`NumPr::merged`); the paragraph is in the resolved `ListItem`. A
  `<w:numPr>` holding only `<w:ilvl>` — a paragraph's or a style's — moves
  within the list the chain names (it bound nothing on a paragraph, and read
  as `numId` 0, "no list", on a style), and every writer spells only the
  halves the level has; a level change of such a paragraph keeps it a level
  alone (`bind_list`). Harness: step 75 (`test_fixtures::list_level_docx`).
- **How lists count (issue #803).** Word keeps ONE count per level of an
  `<w:abstractNum>`, shared by every `<w:num>` over it: `engine::numbering::
  ListCounter::count` + `render_marker` (`engine/src/list_count.rs`) is the
  one rule, for the reader (`resolve_story_markers`, one counter per story,
  each text box a story) and for every edit (`compute_markers`). In document
  order: the levels above an item that have no number take their start; the
  item's own level takes its num's `<w:startOverride>` when this is the num's
  FIRST item on a level it overrides (once per num: a num that comes back goes
  on with the shared count), else goes on, else — restarted by a shallower
  item — starts at the num's override or the level's `<w:start>` (absent = 0,
  §17.9.25); the deeper levels start anew unless their `<w:lvlRestart>` says
  0 or a shallower level. `<w:isLgl>` quotes every level in decimal
  (`decimalZero` stays), a `%k` below the item's own level voids the text, a
  bullet's text is literal. `w:start` / `w:lvlRestart` inside a
  `<w:lvlOverride><w:lvl>` are ignored, as Word does (MS-OI29500 §17.9.10,
  §17.9.25). Measured on Word's page rendering of 2026-12-24: nums A, B, C
  (start 1), D (start 7) over one definition, items A A B B C C A C D B, read
  1 2 3 4 1 2 3 4 7 8. Never key a counter by numId. The e2e
  `packageMarkers` (`ts/e2e/helpers/lists.ts`) is an INDEPENDENT reader of a
  saved package by the same rule: compare what the editor shows with it, and
  never make it call the engine.
- **Whose list is it (issues #970 / #972 / #1004).** A numId means something
  only in the document that minted it: the clipboard writes
  `data-nge-list-id` beside it (`engine/src/html_list.rs`: hashes of the
  definition and of items that stayed behind), and a paste takes the numId
  only where that evidence fits, else the list the item's STYLE binds here,
  else a new list. The numbers of the HEADINGS are no list a text paragraph
  continues (`list_to_join`, `continue_numbering_at`). A kind toggle keeps
  each item's level.
- **A number leaves the document with its text (issues #973 / #977 / #993).**
  `DocumentTree::heading_number` (never a bullet) for the table of contents
  (number, tab, text) and the PDF outline; `engine::html::OpenLists` +
  `number_attributes` (`start`, `type`) for the clipboard and the HTML
  export, which also writes each marker as a CSS string and a numbered
  heading as `<hN>` with its number; `to_plain_text_file` for `.txt`.
- **Lists the editor makes (issues #803 / #744 / #768 / #746).** A new
  numbered list (`start_new_list`) gets an `<w:abstractNum>` of its OWN (stock
  levels), as Word for the web writes one, never a start override over a
  shared one: with an override the first list's later items would go on from
  the second list. Bullets share one stock definition. `SetListNumbering
  { Restart }` (`restart_list`) mints a num over the item's definition with a
  `<w:startOverride>` on the item's level and the deeper ones (the outer list
  keeps counting) and rebinds the item and every later item of its list;
  `Continue` rebinds to an existing numId: the closest list before it that
  counts in the same signs, else the closest one that counts at all (#1461:
  `1.` goes on behind `١. ٢. ٣.` with `٤.`). `ShiftListIndent` moves a list whose
  definition another num shares through the num's own `<w:lvlOverride><w:lvl>`
  (a definition of its own would take it out of the shared count). A num the
  session minted that no paragraph or style names is NOT saved
  (`NumberingDefinitions::for_save`, against the source part), nor a definition
  only such a num used; a source row is never dropped. `DocumentTree::
  numbering` is behind an `Arc` (`numbering_mut`).
- **One spelling of a counter (issue #825).** `engine::counter_format::spell`
  writes a number in an `ST_NumberFormat` for list markers (`NumFmt::spell`),
  page numbers and note marks (`PageNumFormat::render`): letters repeat past z
  (`aa`, `bb`), Roman 0 is empty and 4000 is `MMMM`, as Word draws them;
  every `ST_NumberFormat` has its table or its words (#889,
  `lists-and-dates.md`). `PageNumFormat` holds every token, so a
  regenerated `<w:pgNumType>` / note `<w:numFmt>` keeps its own; a pattern
  (`custom`) is `NoteProps::num_pattern` beside it (#1339). Never a
  second letter / Roman function.
- **The default paragraph style (issue #556).** `<w:style w:type=
  "paragraph" w:default="1">` (`Normal`, `a`, `Standard`, … — the LAST
  claimant in the part, §17.7.4.17; a self-closing `<w:style/>` is a
  style too) formats every paragraph that names no style or one the part
  does not define as a paragraph style — never one under a style that is
  not `basedOn` it. It is the chain's LEAF in the one walk, not a second
  fold: `StyleTable::applied_paragraph_style` in the reader's
  `StyleResolver`, `ParagraphStyle::is_default` +
  `engine::StyleCascade::applied_style` for every engine cascade (para
  and run halves, `recompute_paragraph_props`, `ModifyStyle`, the span
  materialization's `StyleContext`). `style_id` stays `None` /
  the dangling id (never rewritten to `Normal`). The writer stays
  byte-neutral: a regenerated `<w:pPr>` with no source to splice leaves
  out every field the paragraph only INHERITS — equal to its style
  cascade (docDefaults → its applied style's chain) and not set in
  `direct_overrides` (`writer::own_props`, issue #560: the #431
  rule for every link of the cascade, the docDefaults included; inside
  `write_docx` only) — and `build_styles_xml` keeps `w:default="1"`.
  Harness: `tools/roundtrip` step 64 (`default_style_rtl.docx`);
  `tools/corpus-native`'s `unstyled_paragraphs` /
  `default_paragraph_style` columns.
- **Engine-minted paragraphs take the cascade (issue #560).** A
  paragraph the engine creates — a table's cells and escape paragraph,
  new rows / columns, split / merged cell placeholders, header / footer /
  text-box seeds, a note body (`FootnoteText`), the first paragraph of an
  empty container — comes from `DocumentTree::new_paragraph` /
  `new_paragraph_in_style` / `new_table_cell`
  (`StyleCascade::new_paragraph`: `props` = the cascade, nothing
  direct; issue #630: its style's list binding too, with its marker),
  exactly what the reader builds for a `<w:p>` with no
  `<w:pPr>`, so it lays out now as it does after save + reopen. Never
  mint an engine paragraph from `Paragraph::default()` (the bare
  `default_table_cell()` is for trees without a style table); Enter keeps
  `split_at`'s copy, and behind a heading begins the style's `<w:next>` with
  nothing of the heading's own (#294, below). The writer leaves the inherited
  values out (above), so a minted paragraph is written as before.
  Harness: step 64e / 67e; engine-wasm `minted_paragraph_tests`
  (fingerprint equal across `SaveDocx` + reopen); e2e
  `minted-paragraph-cascade.spec.ts`.
- **The default character style (issue #558).** `<w:style w:type=
  "character" w:default="1">` (Word's `DefaultParagraphFont`, the last
  claimant) formats every run that names no character style, between the
  paragraph style chain's `<w:rPr>` and the run's own formatting; a run
  naming another character style takes that style's chain instead (with
  the default only when that chain is `basedOn` it); a dangling `rStyle`
  keeps no character style. The reader folds its chain once
  (`StyleResolver::default_character_style`, `None` when it formats
  nothing — Word's own is empty) into `DocumentTree::default_char_style`;
  it NEVER enters a span (no character style does, #801 below), so the run
  writer never spells it. Every consumer folds it through ONE
  rule, `StyleCascade::text_style` (`DocumentTree::resolve_text_style`):
  span materialization, the paragraph mark / empty line, the caret and
  toolbar read-back, hyphenation, the paragraph cache
  key. Harness: `tools/roundtrip` step 67 (`default_char_style.docx`);
  `tools/corpus-native`'s `unstyled_runs` / `default_char_style_formats`
  columns; e2e `default-character-style.spec.ts`.
- **A run NAMES its character style, it never holds it (issue #801).**
  `SpanStyle::char_style` is the `<w:rStyle>` id; the span beside it is the
  run's DIRECT formatting only. The definitions are the document's
  (`DocumentTree::char_styles`: own `<w:rPr>`, `basedOn`, `<w:link>`,
  gallery flags), folded at every read by `StyleCascade::text_style`, so an
  edited definition restyles its runs, clearing gives the paragraph's look
  back, and a regenerated run writes the id and no copy. Never fold a style
  into a span again. Toggle properties (bold, italic, strike, caps, small
  caps, hidden, the complex-script twins; ECMA-376 §17.7.3) TOGGLE the paragraph
  level: `Strong` in a bold heading is upright; an explicit OFF in a style
  leaves the paragraph's value, one the docDefaults turn on stays on, the
  run's own formatting is absolute.
  `Command::ApplyCharacterStyle` is a formatting patch whose only field is
  the style (`SpanStyle::char_style_patch`), so it reaches text as
  `ApplyFormatting` does (targets, stories, review mode, the typing style)
  and keeps the direct formatting; no id, or the default style's, clears. A
  Word built-in the document lacks is materialized when TEXT takes it
  (`with_char_style_for`: by id, else by Word's name), not when a caret arms
  it. `ApplyStyle` over part of ONE paragraph acts through the style's linked
  character half (`with_character_half`); a style without one (`Normal`) is
  the paragraph's, and the selected text leaves the half of the style it was
  in (`take_out_of_linked_halves`; a character style of its own stays).
  `ModifyStyle` on one half edits both. A format without styles reads `DocumentTree::run_look`. Harness:
  `tools/roundtrip` steps 247 - 249; engine `char_styles_tests`, engine-wasm
  `char_style_tests`; e2e `character-styles.spec.ts`.

- **Table styles are read, resolved and never materialised (issue #356);
  the only ones written are Word's built-ins (#864, below).**
  `parts::styles` reads every `<w:style w:type="table">` into
  `engine::TableStyle` (`StyleDef::table`): its BASE `<w:pPr>` / `<w:rPr>`
  / `<w:tcPr>` (shading fill, `<w:tcBorders>`) as the whole-table part
  with `<w:tblStylePr w:type="wholeTable">` on top, its base `<w:tblPr>`
  `<w:tblBorders>` and band sizes, and every other `<w:tblStylePr>`'s
  `<w:pPr>` / `<w:rPr>` / `<w:tcPr>` (an unknown `w:type` is dropped, a
  part never leaks into the base); the archive mirrors them into
  `DocumentTree::table_styles` (the last `w:default="1"` table style is
  `is_default`). `<w:tblLook>` (hex mask and attributes, an attribute
  winning; none at all = Header Row + First Column, no
  bands, `TableLook::WHEN_ABSENT`) and the table's own band sizes are typed views
  (`TableProperties::look` / `row_band_size` / `col_band_size`, read by
  `ct_tbl::read_tbl_pr_view`) of bytes that stay in the table's grab bag
  until a style option is switched (`TableProperties::set_look`);
  `<w:cnfStyle>` is transported, never read (conditions come from the
  live position). The resolver (`engine::resolve_table_format`, see
  `render.md`) folds them at layout; nothing inherited is ever
  materialised, so a zero-edit save is byte-identical and an edited
  styled cell regenerates to source + insert (`writer_table_style_tests`).
  **Built-in table styles (issue #864)** are ONE parametric table,
  `engine/src/builtin_table_styles.rs` (pattern x accent, measured from
  files Word for the web saved; theme links AND resolved hex on every
  colour): `builtin_table_style` is what the editor formats with and
  `builtin_table_style_xml` what `styles.xml` gets, and a test reads every
  one back equal. The first use of one (`try_apply_table_style`) adds it,
  with `TableNormal`, to `DocumentTree::table_styles`; the writer appends the
  definitions the source part lacks (`writer_styles_patch`) and never
  respells one the document already has. Never look a built-in up by its id
  alone: Word stores its names in English but not its ids (an Arabic Word's
  `Table Grid` is `a3`), so ask `DocumentTree::table_style_for` and
  `builtin_table_style_of`. A table may name a built-in that its file does not
  define, and shows without it: the definition we bring stands under a free id
  then (`TableGrid1`, #1331), or that table would get its lines. A table the editor inserts is
  Word's: style `TableGrid`, `<w:tblLook>` 04A0, a `<w:tcW>` per cell, no
  direct borders.
  Word for the web's "Table Grid" (base borders + base pPr, no part) is
  the most common case. Issue #725 — a cell the editor mints into an
  EXISTING table (a new row / column, the cells a split restores) is
  formatted like its neighbour (`cell_formatted_like`: borders, shading,
  vertical alignment, margins — never span / merge / width), so a styled
  table's new cells carry no direct `<w:tcBorders>`. Fixtures `banded_table_style.docx`,
  `table_grid.docx` (built in code, `test_fixtures_table_style.rs`); e2e
  `table-style-conditional.spec.ts`.

## Round-trip diff bounds
The `tools/roundtrip/` harness asserts:
1. **Sibling entries byte-identical** — zero drift on non-`document.xml` entries.
2. **Primary (issue #251): `source_bytes_rewritten == 0`.** An edited save
   must not respell or drop a single ORIGINAL byte; the whole delta must be
   insertion. Superseded the old size-only check, which couldn't tell a
   faithful insertion (which may legitimately mint a new `<w:r>`) from a
   lossy regeneration landing in bounds by coincidence.
3. **Secondary, informational: `document.xml` delta ≤ 2 × UTF-8 byte size
   of the inserted text + a per-new-run allowance** (48 B/run — see
   `tools/corpus-native/src/pipeline.rs::NEW_RUN_ALLOWANCE_BYTES`). The
   bare `≤ 2×N` number (no allowance) is kept as an informational column
   only (`EditCheck::bound_bytes` / `within_bound`).

## In-part grab bags (issue #84)
- A dirty paragraph / table regenerates from the typed model. Every
  `<w:rPr>` / `<w:pPr>` / `<w:tblPr>` / `<w:trPr>` / `<w:tcPr>` child the
  reader does not model is captured **verbatim** into the owner's
  `grab_bag: Option<Box<engine::GrabBag>>` (`SpanStyle`, `ParaProperties`,
  `TableProperties`, `RowProperties`, `CellProperties`) and the writer
  re-emits it, interleaved with the modeled children **in schema order**
  (rank tables in `schema/ct_rpr.rs`, `ct_ppr.rs`, `ct_tbl.rs`).
- The paragraph-mark `<w:pPr>/<w:rPr>` rides the pPr bag whole. Issue
  #369 — Word applies it to the mark (the pilcrow) ONLY: it is never
  folded into the paragraph's runs (a bold mark over plain runs reads
  plain runs). Issue #293 — it is `Paragraph::mark_style`
  (`schema::ct_rpr::mark_rpr_style`; `None` = not modeled, the bag is the
  truth), since issue #372 as whole as a run's look: what has no field
  (language, kerning, `noProof`) is in ITS grab bag, and the fragment in the
  pPr bag only says how the file spells it, never what the mark looks like.
  Typing into an empty paragraph inherits it, `split_at` gives an
  EMPTY half the insertion formatting at the split point (Enter at the end
  of a bold / italic run types bold / italic in the new paragraph — Word
  for the web, checked live), `concat` keeps the surviving paragraph's.
  Issue #777 — Enter resets ONLY `vertAlign`: the new paragraph's mark
  after Enter at a paragraph's end (`Paragraph::enter_mark`) and the
  formatting armed for typing (engine-wasm `pending_after_enter`) drop
  superscript / subscript and keep everything else. Enter at the END of a
  paragraph whose style names another `<w:next>` (a heading) is no such
  continuation: `Paragraph::begin_in_style` (`engine/src/next_style.rs`, issue
  #294, measured in Word and Google Docs) keeps the heading's own direction and
  own list binding and nothing else, and nothing armed goes along; every split
  (Enter, page and section break, Insert Table) comes through
  `split_paragraph`. `ApplyStyle`
  resets the text to the style (issue #747, `Paragraph::reset_direct_formatting_for_style`:
  a direct property more than half the characters carry, the mark counted
  as one, goes from every run and the mark; highlight, language, the grab
  bag and the run's character style stay), and a Word built-in style the table
  lacks (`Heading1`–`9`, `Title`, `Subtitle`, `Normal`) is materialized from
  Word's definition first (issue #785, `engine::builtin_styles`,
  `styles_dirty`), bound to the document's theme where it has one (#795: a new
  definition is a `Tone` or `in_heading_fonts`, never an RGB). The writer re-emits the bag fragment while
  `mark_rpr_style(fragment) == mark_style` (also a condition of the
  verified pPr passthrough), else regenerates it from `mark_style` in the
  source spelling of what did not change; the #262 mark revision is
  re-injected after. Harness: `tools/roundtrip` step 40 (`paragraph_format.rs` — with
  the #292 merge and the #297 style names).
- **When you model a new child:** add it to the `*_child_is_modeled`
  predicate *and* emit it through the `PrChildren` sink in `writer.rs`
  at its rank — never both bag it and emit it (duplicate child).
- Bags never cascade (`merged_with` keeps the patch's bag, else the
  receiver's); style definitions carry none, but for those of a `.doc`, which
  has no `styles.xml` to leave them in (#1365). So what is only read of a run
  (its kerning, its languages, #1375) has one copy in a style, the typed one, and
  `writer::definition_run` spells it; never put bytes into a definition, or the
  two halves of a linked style part. Adjacent spans coalesce only when the whole
  `SpanStyle` — bag included — is equal.
- **A part written again keeps what is around its blocks (issues #112 /
  #136):** prolog, start tag, end tag, tail (`DocumentEnvelope`; of a header or
  footer `PartLayout::envelope`). `writer_roots.rs` `complete` is the ONE place
  that adds to a root: a binding for a prefix nobody binds, as another root of
  the document binds it, else as it is known; no save is refused for a name.
  Without the source part the root has the attributes the tree recorded.
  Harness: step 336. A fragment relying on a prefix bound only on an
  intermediate ancestor is dropped at capture (`grab_bag::bound_by_root`)
  rather than written unbound.
- **Two save paths (issues #100 / #134).** The live editor (engine-wasm
  `SaveDocx` / `SaveDocument`) has no `DocxArchive`; it calls
  `format_docx::save_docx(&DocumentTree)`. A tree read from `.docx`
  carries its source package (`DocumentTree::source_package`, every
  non-`document.xml` entry, shared by every undo state via `Arc`, persisted
  once per crash-recovery snapshot with media parts by reference to
  `DocumentTree::media`), so `save_docx` rebuilds the archive and goes
  through `write_docx` — siblings byte-identical, new pictures get media
  parts + rels + content-type defaults (#135, `media_plan.rs`). Only an
  engine-authored tree (no package) falls back to `build_minimal_docx`. So the reader ALSO records the
  roots on the tree: `DocumentTree::document_root_attrs` (the document's) and
  `DocumentTree::part_root_attrs` (a note part's by its entry, a header's or a
  footer's by its relationship id, where they say something else). Any part a
  writer regenerates from the tree alone must re-declare the matching
  entry. `check_document_xml_well_formed` / `check_part_xml_well_formed`
  are namespace-aware: an unbound prefix fails the guard.
- **Cell paragraphs (issue #101)** parse through the body run parser
  (`parts::table::parse_cell_paragraph` re-roots the `<w:p>` under the
  part's namespace scope and calls `parse_document_xml`), so cells carry
  the same spans / grab bags / pictures / fields as body paragraphs. Never
  grow a second, cell-only run parser. Issue #284 — the same parse reports
  the paragraph's comment anchor pieces (`parse_document_xml_with_events`),
  and the table walk roots them at the cell (`CommentSink`: a nested
  table's pieces under its `Cell` + `Block` steps), so
  `comment_ranges` carries full cell paths; the body parser pairs every
  piece in document order (`pair_comment_events`). A mark between two blocks,
  cells or rows belongs to the nearest paragraph of what it encloses
  (`DocumentTree::stand_comments_in_paragraphs`, issue #692): a comment never
  stands on a table. A comment with a reference and no range marks
  (LibreOffice's) stands at its reference. The walk recurses once
  per nesting level: keep new per-level work out of line (`#[inline(never)]`
  helpers) — a debug test thread's 2 MiB stack bounds
  `MAX_TABLE_NESTING_DEPTH`.
- Harness: `tools/roundtrip` default mode step 9 edits
  `grab_bag_exotic.docx` and asserts the regenerated `document.xml` is
  byte-identical to the source plus the inserted text.

## Zero-edit resave is byte-identical (issues #112 / #119 / #120)

The real-document corpus (`tools/corpus-native`, `--dump-drift DIR` writes
the original / resaved `document.xml` of every drifting document) is the
gate: a no-edit `read_docx → write_docx` must reproduce `word/document.xml`
byte for byte. The mechanisms, all verbatim bytes the reader captures and
the writer replays:

- **Document envelope** (`DocumentTree::document_envelope`): prolog (BOM,
  declaration, the CRLF after it), the root start tag in its source
  attribute order, the `<w:body>` tag and the tail. The writer never
  re-orders or re-synthesizes them for a document read from `.docx`; it
  only appends a binding the emitted body uses *unbound*
  (`grab_bag::unbound_prefixes` — `a` / `pic` declared inline on
  `<a:graphic>` / `<pic:pic>` do not count). Lives on the tree because the
  live editor saves from the tree alone.
- **Block-level passthrough** (`Paragraph::body_xml` / `Table::body_xml`,
  `schema::block_envelope`): a `<w:sdt>` / `<w:customXml>` envelope becomes
  `BodyFragment::Open` on its first inner block and `Close` on its last —
  the inner blocks stay ordinary body blocks; bookmarks, `proofErr`, range
  markers, comments/PIs and pretty-print whitespace between blocks ride
  `Verbatim` on the following block. So does ANY element the reader does not
  know (issue #290), around blocks, rows and cells or between them: the two
  walks name what they READ, never what they keep. The writer's `EnvelopeStack` keeps
  every envelope balanced whatever an edit did to its ends (a closer whose
  opener was deleted is skipped; an unclosed envelope closes at the
  container end). Travel rules: split keeps `before` left and `after`
  right, merge keeps both blocks' markup, a clipboard fragment keeps the
  content controls it holds whole (`control_copy`) and nothing else.
  Never re-add an index-keyed side table for these.
- **Self-closing `<w:p …/>`** is one `Empty` event: both walkers
  (`parts::document`, `parts::table`) must handle it, or the paragraph
  vanishes.
- **Verified passthroughs.** A `<w:sectPr>`'s bytes
  (`SectionProps::source_xml`) and a run-level object's bytes
  (`InlineObject::source_xml` — `<w:drawing>`, `<mc:AlternateContent>`,
  `<w:pict>`, `<w:object>`; `schema::drawing::scan_drawing` lowers them)
  are re-emitted only while a re-parse of the bytes still yields the live
  typed fields; a changed section is its source element with only the changed
  children in it (#102, `ppr_splice::splice_sect_pr`, read back before it is
  used). Issue #191 — an edited
  picture's `<w:drawing>` is PATCHED (`schema::drawing_patch`): only
  `<wp:extent>`, the picture's `<a:ext>`, the rotation's share of
  `<wp:effectExtent>` (`schema/effect_extent.rs`, the one reading of it for
  writer and layout: past the box that lies on its side as the object does, so
  0 for a quarter turn, as Word writes; a file of ours from before #1276 counts
  from the extent until the next turn), a relative `<wp14:sizeRelH>` / `V` the
  new size replaces, and what was edited (position, wrap, crop, turn: `pictures.md`)
  change, so alternative text, outline and effects keep their bytes; the patch
  is verified by the same re-scan, and a picture it cannot express regenerates
  from the typed fields, `framing` included. Harness: `tools/roundtrip` step 95
  (`framed_pictures.docx`). An object with no picture (shape, chart, OLE) has
  no regeneration and is ALWAYS written from its bytes — never dropped. Text
  boxes are stories
  (`InlineKind::TextBox`, issue #83) and splice through `parts::textbox`.
- **What a section was is not what it is (issues #865 / #967).**
  `<w:sectPrChange>` holds a whole `<w:sectPr>`, the page setup the section
  HAD: it is read into `SectionProps::change` (`engine/src/section_change.rs`:
  one record per section, listed, accepted and rejected like a paragraph's)
  and is the last child `sect_pr_children` writes. Harness: `tools/roundtrip`
  steps 285 / 286. A section the file spelled out stays spelled out.
- **Page borders, line numbers and drop caps by command (issue #865).** A page
  border is for PAGES (`PageBorderScope`: the document, its first page, all
  but it); only the sections it changes are written, and what a command does
  not name (width, colour, `w:space`, `w:offsetFrom`) stays the file's. A drop
  cap is Word's two paragraphs, the letter in a `<w:framePr w:dropCap>` of its
  own in front of its text: `engine::drop_cap`. `DropCapSite` alone answers
  whether a paragraph has one, can have one, and where a position goes; the
  letter is the first one a reader sees (hidden text in front of it goes along,
  #857), its size and its `w:position` are modelled run formatting (#855).
  `without_drop_cap` is the exact way back (one source run again,
  `SourceMarkup::join_run_at`), also for a Backspace that would join the two.
  Harness: `tools/roundtrip` steps 230 to 233.
- **Markup compatibility (issue #351).** `mc:AlternateContent` reads ONE
  branch at every level — the first `mc:Choice` whose `Requires` prefixes
  the reader understands (`schema::mce`: by URI when declared on the AC /
  choice, else by conventional name — `wps`, `wpg`, `wpc`, `w14`, `w15`,
  `w16*`, `wp14`, `a14`, VML, …), else the `mc:Fallback` — and keeps the
  others as bytes: run level, `scan_drawing` / the text-box lowering scan
  the selected branch of the whole-element capture (the writer's verified
  re-scan decides identically from the same bytes); paragraph level, the
  wrapper is an opener / closer marker pair (`MarkupCapture::
  wrapper_start` — the run-level `<w:sdt>` mechanism, #245); block level
  and between cells / rows, an envelope (`BlockEnvelopes`, like a
  block-level `<w:sdt>`). Inside a cell paragraph the table walker skips
  drawings / AC / text-box stories whole (`parse_cell_paragraph` owns
  them), so a box's own `<w:p>` is never a cell block. An element whose
  prefix the root's `mc:Ignorable` lists and whose namespace the reader
  does not understand (`NamespaceScope::ignores_element`) is never walked
  for content — kept verbatim between blocks / between runs; re-rooted
  parses (cells, text-box stories) re-declare `mc:Ignorable`.
- **Several `<w:body>` elements are read and saved as one (issue #200):** one
  behind the other, the envelope is the first one's, the tail the last one's
  (`document::join_bodies`); reported as a corrected part.
- **The last paragraph may end a section with nothing behind it (issue #1278):**
  `Paragraph::section_end` and `body_section` both stay, so the file's empty
  last section is kept and makes no page. `emit_trailing_sect_pr` writes
  `body_section`, never the last of `effective_sections()`. Comments and
  processing instructions around `</w:body>` belong to the tail (#1315).
- **A story or a cell that ends with a table (issue #1452)** gets the empty
  paragraph Word puts behind it, in the default style
  (`engine/src/behind_tables.rs`, a last step of `read_docx`: body, bands,
  notes, text boxes, cells at any depth). Its source bytes are NONE
  (`Paragraph::is_added`), and the rules of a clean paragraph do the rest: a
  save writes nothing for it until something is typed into it or changed on it,
  through undo, a snapshot and review mode alike. `emit_blocks` leaves it out as
  the last block directly behind a table and nowhere else: moved, without the
  table, or copied (`range_slice`) it is a paragraph like any other. Only the
  reader adds one; a command that leaves a table last mints its own.

## Attribute-level grab bag + in-paragraph source markup (issues #199 / #106)

A *regenerated* (dirty) paragraph stays close to its source bytes through
`Paragraph::source_markup` (`engine::SourceMarkup`, captured by
`schema::source_markup::MarkupCapture` in `parts::document`, replayed by
`writer::serialize_paragraph` / `emit_styled_runs_with_objects`):

- `<w:p>` / `<w:r>` / `<w:t>` attributes (rsids, `w14:paraId` /
  `w14:textId`, `xml:space`) re-emit verbatim; a split gives the paragraph
  identity (`w14:paraId` / `w14:textId`) to the LEFT half only; clipboard
  fragments carry no markup but content controls (#1088).
- Source run boundaries are writer cut points, so equally formatted
  source runs come back as their own `<w:r>`; consecutive tab / break /
  text segments of one source run share one `<w:r>`. A run's range grows
  with an insertion strictly inside it OR at its end (typing continues the
  run), so a split / extended run keeps its attributes on every piece —
  the inserted text included (the engine mints no rsids).
- **Verified** source bytes: the recorded `<w:pPr>` is re-emitted only
  while `props` / `style_id` / `list_item` equal what it produced and no
  section marker rides the paragraph; a run's `<w:rPr>` only while the
  span style equals the recorded one. Only inside `write_docx` (the source
  package, `styles.xml` included, travels); `build_minimal_docx`
  regenerates. Otherwise the element regenerates and each regenerated
  EMPTY child adopts its source twin when the twin only adds attributes
  other than `w:val` (`schema::source_markup::adopt_source_children`) —
  `<w:u w:color>` survives a bold toggle, a changed font never inherits a
  stale `w:asciiTheme`. Issue #668 — AND the twin READS as the
  regenerated child (the container's own reader on one child:
  `ct_ppr::fold_ppr_child`, `parts::table::fold_property_child`): the
  emitters leave a default out (`w:before` / `w:after` only when non-zero,
  an indent only when set), so a value the user CLEARED is an extra
  attribute of the twin — refused; `w:after="0"`, `w:afterLines` still keep
  their spelling. This path runs when the #419
  splice cannot split the source (a comment / PI inside `<w:pPr>`) and in
  every `build_minimal_docx` write.
- **Per-child `<w:pPr>` reuse (issue #419).** A recorded pPr that is not
  current as a whole is SPLICED, not regenerated (`writer::ppr_splice`):
  the children `ppr_children` writes for the recorded state
  (`SourcePPr::props` / `style_id` / `list_item` / mark revisions, the
  same read-only clearing as the live side) and for the live one are
  compared by element name — an equal pair keeps the source bytes (or
  the source's ABSENCE: a value only the cascade supplies is never baked
  into direct formatting); a changed child is re-emitted from the live
  model, an empty one keeping the source twin's unowned attributes
  (`w:theme*` dropped; `<w:spacing>` keeps `*Lines`
  only beside an unchanged before / after; `<w:ind>` keeps an unchanged
  `*Chars` and an explicit `"0"` that is still 0); `<w:pBdr>` splices edge by edge,
  `<w:tabs>` stop by stop (keyed by `w:pos`); a removed child goes, a new
  one is inserted at its rank; whitespace stays with the child it
  precedes. Both sides are what the paragraph says ITSELF (`said_itself`,
  issues #431 / #294): a value it no longer says takes its child out, the
  style's own value is not left there instead. A section-mark paragraph's pPr is recorded too (never
  replayed whole: `source_ppr_is_current` refuses bytes holding a
  `<w:sectPr>`), the `<w:sectPr>` child always the live one — a split's
  left half drops it. Modeled for this: `BorderStroke::space_pt` /
  `shadow` / `frame` (`w:space` / `w:shadow` / `w:frame`, every border),
  `ParaProperties::shading_pattern` (the rest of a `<w:shd>`, its colours of
  the theme included: `schema/ct_shd.rs` reads and writes every place that has
  one, issue #1060; a colour picked replaces it). Harness: `tools/roundtrip` step
  57 (`ppr_attributes.docx`); `tools/corpus-native`'s `ppr_check` (an
  indent change on the first pPr paragraph respells only `<w:ind>`).
- **The recorded side of that comparison follows the styles (issue #841).**
  `SourcePPr::direct` is what the source `<w:pPr>` says itself, and
  `StyleCascade::recompute` cascades it again together with the paragraph
  (ApplyStyle, ModifyStyle, the `w:next` split), so `SourcePPr::props` is
  always "the source under today's styles": a style's new values are no
  change of the paragraph and are never written into it. Change a
  paragraph's cascaded `props` through `recompute` only. A snapshot from
  before it holds `direct: None` and keeps the comparison it had. Harness:
  `tools/roundtrip` step 240.
- Positioned verbatim markers (`<w:proofErr/>`, non-TOC bookmarks,
  permission / move ranges, an empty `<w:fldSimple/>`, text-less runs with
  only unmodeled content, pretty-print whitespace, comments, any element of
  another vocabulary: `is_inline_marker`) re-emit at their (remapped) text
  offset between runs. In a save without the source package whatever names a
  row of its rels stays out (`writer_links::lost_row_in`).
- **What a run holds behind its text stays in the run (issues #450 / #458):**
  `MarkerRole::Inside` (a further `<w:t>`, a `<w:pgNum/>`) and `Break` (a break,
  a hyphen, a tab in the source's spelling). Whoever walks markers BETWEEN runs
  asks `MarkerRole::stands_between_runs`. A phonetic guide (`<w:ruby>`) is a
  wrapper around its word, the small text is read from its bytes
  (`phonetic-guides.md`, #1189); it goes with the
  word, or with a link over a part of it. Harness: steps 331 to 334.
- **Comment anchors (issue #243)** are *verified* markers
  (`SourceMarker::comment`, `schema::comment_anchors`): a
  `<w:commentRangeStart/End/>` replays verbatim only where the tree-level
  `comment_ranges` puts that end of that comment (a comment with no tree
  range — unpaired ends, story anchors — only while it exists), the
  `<w:commentReference>` run only while the comment exists; a deleted
  comment is never resurrected. Every tree endpoint no verbatim byte
  carries (engine-minted comment, stale markup) is synthesized at its
  offset, plus a `CommentReference`-styled reference run after the end
  when the source has none. The plan is published per body write (the
  paragraph serializer has no tree in hand). Anchors are `MarkerRole::
  Verbatim` (dropped when stale — the tree re-synthesizes them) and pass
  through `positioned_markers` with every other marker; anchors inside
  always-kept markup (a #244 content span, a #245 sdt end) count as
  already carried, so nothing is duplicated.
- **Comments on replayed paragraphs (issue #282).** The plan covers clean
  paragraphs too. A tree endpoint no verbatim byte carries (a comment
  added to an untouched paragraph / cell, a reply) is SPLICED into the
  source bytes: the paragraph is regenerated twice
  (`comment_anchors::AnchorMode::Verbatim` = no anchor work, `Patch` =
  plus the missing endpoints) and `schema::anchor_patch::transplant`
  re-applies exactly what `Patch` inserted to the source, aligned over
  XML tokens (a tag never matches part of another tag); the splice is
  verified by re-reading it and falls back to the regenerated paragraph
  (anchors never lost, only respelled). A clean table splices such
  cell paragraphs, and those with a changed text box in them (#162), into its
  own bytes (`patch_clean_table`): each
  is located by searching for its bytes — a prediction, verified by
  re-reading the table (issue #351: an unselected `mc:Choice` the reader
  skips can spell the same paragraph first); a mismatch regenerates the
  table after `comment_anchors::rollback` forgets the reference runs the
  discarded attempt synthesized. Comment markers inside an
  `mc:AlternateContent` are read from the selected branch only (body and
  cell paragraphs alike); a deleted comment's markers leave every branch.
  `delete_comment` tombstones the thread (`DocumentTree::
  deleted_comments`; new ids are minted above every tombstone) and the
  writer strips exactly those ids from the whole written body
  (`comment_anchors::strip_deleted` — replayed paragraphs, block-level
  fragments, always-kept spans; an empty reference run goes whole), and
  from the headers, footers and notes (`without_deleted`, #264), so a
  dangling anchor the SOURCE had still round-trips.
  `tools/corpus-native` reports the `comment_check` (pure insertion /
  re-read anchored / pure deletion).
- **Comments outside the body have only their marks (issue #264).**
  `comment_ranges` is the body's; in a header, footer, note or text box the
  `SourceMarker::comment`s are the whole truth, moved by the edits of their
  paragraph and written where they stand (no plan there).
  `engine/src/comment_stories.rs` reads them (`story_comments`,
  `comment_place`: ask this one where ANY comment is) and gives a reply marks of
  its own. A comment goes with the text it was on, that of a deleted note or text
  box, and its answers go along (#1286, #1431): the reader writes down which
  comments stand somewhere (`CommentDef::placed`), the SAVE leaves out one that
  did and is marked nowhere now (`with_their_text`).
- **The comments parts are edited, never rebuilt (issues #1181 / #386 / #385 /
  #1141 / #1180; `writer_comments.rs::plan`, `parts/comments.rs`).** The plan
  reads the source parts as the reader does and changes only what differs from
  the document: the paragraphs of a comment whose text changed
  (`engine::comment_text`; its start tag, its other paragraphs and their bold or
  linked words stay), the row of one that was resolved, reopened or answered, a
  comment added or deleted. A row this editor cannot read is kept.
  `w15:paraId` in `commentsExtended.xml` (and `commentsIds.xml`) names the LAST
  paragraph of its comment, `paraIdParent` the last one of the parent's
  ([MS-DOCX] `CT_CommentEx`), so an edited comment keeps the id on its last
  paragraph. Our own `<w:comments>` declares every prefix it uses and
  `mc:Ignorable="w14"`. An absent date, author or initial is an absent
  attribute, never `""` (#1211). A new author gets a row in `people.xml` (the
  name, nothing else). Harness: `tools/roundtrip` step 330.
- `<w:hyperlink>` attributes ride the link itself (`Hyperlink::attrs`,
  issue #242) and re-emit in source order. The source `r:id` is kept only
  while the rels part still maps it to the link's target (*verified* —
  several rows may share one URL, and each link keeps its own); otherwise
  the writer re-resolves by target / mints a row. An internal `#name`
  target re-derives `w:anchor`. Typing at either end of a link stays
  outside it (deliberately not Word's rule at the END, issue #846).
- **A link's relationship is a row of the part the link is IN (issues #285 /
  #164 / #846).** `writer_links.rs` is the one walk for the body, headers /
  footers, both note parts and text boxes: `regenerated_links` lists the
  links a save writes from the model, `link_ids` gives each its row in
  `word/_rels/<part>.xml.rels`. The reader resolves with the same part's
  rels, text boxes included. Never look a story's link up in
  `document.xml.rels`. A header copied by "Link to Previous" off
  (`DocumentTree::with_copied_part`) still names rows of the original's rels
  (its links, pictures, charts): `hf_copied_from` remembers the original, and
  the new part starts with a copy of that part's rels, in the same folder
  (`PartRels::copy`). A save without the source package has no rows at all, so
  whatever holds a link (paragraph, table, note, text box) is written from the
  model there (`names_a_lost_row`), never replayed.
- **The link look is a character style (issue #846).** The document's own
  `Hyperlink` / `FollowedHyperlink` in `DocumentTree::char_styles` (by id,
  else by Word's name: `DocumentTree::link_style`), or Word's definition,
  which a save adds to `styles.xml` with the first link that needs it (every
  other byte kept). Put it on or take it off only through
  `link_style::LinkLook` / `Paragraph::unlinked_style`: a link's run names
  the style and says nothing itself about what the style gives, so the look
  shows; coming off, only what repeats the style goes with it.
- **Content spans (issue #244).** A complex field with no result that
  the model does not represent (an empty `FORMTEXT`, a zero-result field
  of an unknown kind) is ONE marker with `MarkerRole::Content`: the whole `begin …
  end` run range (balanced, root-bound), replacing the markers captured
  inside it (name bookmark, text-less runs). Kept out of the field model.
  A field nested in another field's *instruction* is never a span of its
  own (only the enclosing field's span may keep it). A `<w:fldSimple>` that
  shows nothing is one too (`MarkupCapture::keep_whole`). Field code that no field
  of the model writes (without a name, without an end) is kept run by run in
  the same way (#466, `run_field_code` / `drop_field_code`). Content markers are
  Tier 3: when the offsets go stale they are still written, at the offset
  clamped to the text, and `write_docx_with_notes` reports
  `WriteNote::StaleMarkupClamped` (verbatim markers stay dropped).
- **Legacy form fields are objects (issues #275 / #448).** A
  `FORMCHECKBOX` / `FORMDROPDOWN` with `<w:ffData>` is one
  `InlineKind::FormField` on a U+FFFC; its runs `begin … end` are
  `InlineObject::source_xml`, written back as they are (no `<w:r>` around
  them), and comment anchors in them count as carried
  (`comment_anchors.rs`). `engine::form_field` reads and patches the bytes:
  a tick writes `<w:checked>`, a choice `<w:result>`, nothing else.
  Formatting given to one goes into the `<w:rPr>` of EVERY run of it, child
  by child (`writer_form_field.rs`, #1014); the reader takes its look, and
  the tracked change of it, from the last run. They
  take values only under `forms` protection
  (`Engine::form_fields_live`), where they answer as a control without a
  frame; `DocumentTree::form_stops` is the Tab order of a protected form.
  Fixture `form_fields.docx`.
- **Content controls (issue #862).** The bytes of an `<w:sdt>`'s opener are
  the only truth: `engine::content_control` reads a `ContentControl` from
  them on demand (run level: the `MarkerRole::Open` marker; block / row /
  cell level: the `BodyFragment::Open`) and every change patches only the
  elements it is about (`with_checked`, `with_full_date`,
  `with_last_value`, `with_placeholder_flag`), the rest of the `sdtPr`
  verbatim. Never keep a second copy of a control's properties in the
  model. The placeholder's text comes from the glossary part
  (`parts/glossary.rs`), else from what the control showed when it was
  opened. `tools/roundtrip` step 220, fixture `content_controls.docx`.
- **Locks (issues #862 / #1045).** `DocumentTree::control_refusal` is the ONE
  rule for text that goes or comes in, `lock_refusal(Touch)`
  (`control_locks.rs`) for everything a command changes without typing. A
  control inside a line holds its characters (its paragraph may be aligned
  from outside it), one around blocks, rows or cells its paragraphs; around a
  table it holds everything about the table, around some rows or cells what
  touches those. Locked content may go WHOLE with its row, column or table
  (`contentLocked` says "not changed", `sdtLocked` "stays"). A merged cell is
  one cell, whichever of its rows a command names, and goes on with its control
  in the next row when its first one goes (#1385). The line between
  two cells is both cells': a locked one keeps its side
  (`Table::fixed_cells`). WHAT a command
  changes is its `.reach(..)` in `bridge::meta` (no wildcard): the engine's
  `control_gate` and the shell's `commandRefusal` read the same row, so a new
  command is refused in locked content the day it is classified
  (`control_lock_tests::every_command_that_changes_something_is_tried` wants a
  test of it). Not judged: accepting and rejecting changes, updating fields,
  comments, bookmarks.
- **A bound control follows its data, and the data follows it (issue #1190).**
  `<w:dataBinding>` names a value in another part, and Word shows THAT, whatever
  the control says. So every edit passes `Engine::follow_bound_data` on its way
  to the undo stack: the value goes into the part (`DocumentSettings::bound`,
  written by `parts::bound_data`), other controls of the value show it in the
  same step, and where the part cannot follow, the control loses its binding.
  Never put text into a bound control past `push_edit`.
- **The four kinds of Word file are one format (issue #1193,
  `opc/word_file.rs`).** `DocFormat` says which one a save makes, its answer
  which one it made; a kind without macros leaves the macro project out and says
  so. **A signature goes with the first save that changes any part (issue #1197,
  `opc/signature.rs`):** `save_as_signed` answers the signed file only when every
  part is as it was read (`SourcePackage::signed_as`).
- **One drawing, one number (issue #1129, `writer_drawing_ids.rs`):** what the
  writer makes carries a mark for its `wp:docPr id` (`mint`), a copy the number
  of its model; `number` gives both one nobody has when all parts are written.
  An id the file itself spells several times keeps its bytes
  (`SourcePackage::drawings_alike`).
- **A file that keeps no names (`w:removePersonalInformation`,
  `w:removeDateAndTime`) gets none:** whoever writes who made a mark here asks
  `schema::personal_info::signature`. The mark of a comment names the file's own
  style for `CommentReference`, no style where it has none.
- **A control around blocks or rows outlives its first and last one (issue
  #862, `engine/src/envelope.rs`).** Its opener rides the first block, its
  closer the last: whoever removes a block or a row goes through
  `envelope::remove_handing_over` / `remove_block` (the neighbour takes the
  half over), a 1:1 replacement through `in_place_of`, never a bare
  `blocks.remove`; a lost closer lets the control swallow the rest of its
  container. Its edge is a wall for text: `envelope::seam` decides whether
  the two ends of a deletion join, one goes because it is empty, or both
  stay (`delete_range`, accepted paragraph marks; `step_stops_at_control` for
  the keys, `delete_range_for_text` for what is typed over it). Custom XML,
  which nobody sees, grows instead.
- **Run-level wrappers (issue #245).** An in-paragraph `<w:sdt>` keeps
  its runs as paragraph content; its wrapper rides as a marker pair —
  `MarkerRole::Open { id, close_xml }` (`<w:sdt>…<w:sdtContent>`, the
  `sdtPr` subtree skipped whole by the parser) and `MarkerRole::Close
  { id }` (`</w:sdtContent>…</w:sdt>`), `id` = the source byte offset. Text
  typed at the closer's offset lands inside a content control and outside any
  other wrapper, which goes with the last of its text (custom XML stays,
  empty). The writer (`positioned_markers`) pairs them with a stack (an
  orphaned closer is
  dropped, an opener that lost its closer — a split — closes with
  `close_xml` at the paragraph end) and checks every pair against the
  wrappers it regenerates (`writer_wrapper_sides.rs`, #272 / #458): a tracked
  change that crosses it is cut in two at its edge; one that would cross a link
  or a local field is widened to a fixpoint and the markers are emitted in a
  constructed order, noted as
  `WriteNote::InlineWrapperWidened`. Row / cell-level `sdt` inside a
  regenerated table ride the table markup (#248, below).
- **Enter in a control (issue #273, `engine/src/control_split.rs`).** Both
  halves have a whole control. One that is all of the line stands around the
  two paragraphs from then on (LIFTED: its marker pair becomes a block-level
  envelope; `Paragraph::back_into_line` gives the source bytes back when they
  are one paragraph again: Backspace, Reject All); one beside other text is
  cut in two, the second with a `w:id` of its own and no data binding, and
  `concat` makes one of the two again. The new id is a hash of what the opener
  says without its id and binding (`as_another`), never drawn: a replay finds
  the same, and two halves know each other after a save and reopen
  (`is_half_of`). Whoever cuts a paragraph for another reason says with a
  `ControlCut` what becomes of the ends. A control of one line (plain text,
  combo box, date) takes no paragraph at any level.
- **Tracked moves (issue #247).** `<w:moveFrom>` / `<w:moveTo>` are
  run-wrapping revisions (`RevisionKind::MoveFrom` / `MoveTo`, text
  semantics of a deletion / insertion; `Revision::move_name` = the
  enclosing range's `w:name`, which joins the two halves to one change;
  a table and each paragraph of its cells are read on their own, so the
  walks hand each other the open ranges, `MoveRanges`, #1312; a paragraph
  mark is in the range open at its `</w:p>`, else in that of the text in
  front of it, where LibreOffice closes it)
  regenerated like `<w:ins>` / `<w:del>`
  (moveFrom content keeps `<w:t>`); two wrappers over the same range
  nest in source order. The `move*RangeStart/End` markers stay
  positioned verbatim markers. Untracked `insert_text` carries every
  revision with its text (shift at / after the start, grow strictly
  inside).
- **One revision range rule (issue #283).** Every byte-moving paragraph
  edit maps `Paragraph::revisions` through `Paragraph::shift_revisions`
  (= `TextEdit::map_range`, the record the source markup and comment
  anchors see): `insert_text`, the inline-object splice (an object at a
  revision's END stays outside it), `revisions::remove_text`,
  `delete_text` / `split_at` / `concat` (`remap_range_overlays`) and the
  field-result splice; layout-only clones (body / band /
  note) use `engine::revisions_through_edit`. Never hand-roll a revision
  shift loop. `engine::check_revision_ranges` (in-paragraph, non-empty,
  char boundaries; body, cells at every depth, headers / footers, notes)
  runs in `Engine::check_invariants_for_fuzzing` (through
  `engine::check_text_offsets`, which holds revisions to it in every story,
  text boxes and any table depth included — issue #687); a restored snapshot
  is held to it by `DocumentTree::repair_text_offsets` (#686).
- **Paragraph-mark revisions (issues #262 / #303).** `<w:pPr><w:rPr><w:ins/>`
  (`<w:del/>`, `<w:moveFrom/>`, `<w:moveTo/>`) — ALL of them, in source
  order (a mark one reviewer inserted and another deleted carries two),
  and, issue #372, its `<w:rPrChange>` (last) — is lifted out of the
  mark-rPr grab-bag fragment into
  `Paragraph::mark_revisions` (`parts::document::split_mark_revisions`;
  `Paragraph::mark_revision()` is the first-change accessor) and recorded
  on `SourcePPr::mark_revisions`; the verified pPr passthrough requires
  them unchanged, a regenerated pPr re-injects them as the rPr's first
  children in schema order (`writer::with_mark_revisions`). Snapshots keep
  the pre-#303 key: one change encodes as the bare revision, several as a
  sequence. The mark travels with the paragraph END (split → right half,
  concat → tail's). `DocumentTree::resolve_all_revisions`
  (`Command::AcceptAllRevisions` / `RejectAllRevisions`, one undo step)
  resolves text revisions per paragraph, then merges paragraphs for
  resolved marks per container from the end — a mark's changes in order,
  any one that removes the mark merges; a single Accept/Reject decides
  the addressed one (by range: the first) — through `splice_text` + `remap_text_edit_record` /
  `remap_paragraph_merge` / `remap_block_splice`, never around them.
  Issue #367 — a removed mark carrying a SECTION BREAK merges too
  (`merge_paragraph_with_next`), by Word's rule (the #70 `delete_range`
  one): the text joins the FOLLOWING section and takes its properties
  (`concat` keeps the tail's `section_end`), and the dropped section's
  header / footer refs backfill the surviving terminal's EMPTY slots
  (owned slots win) — so an own inserted break is removed, not marked.
  Harness: `tools/roundtrip` step 54 (`section_break_revision.docx`).
  Issue #305 — the single `AcceptRevision` / `RejectRevision` is the
  SAME resolver (`DocumentTree::resolve_revisions` with a
  `RevisionPick::Only`, addressed by `engine::RevisionRef`); text leaves
  a paragraph only through `revisions::remove_text` (one overlay-shift
  rule: an inline object whose sentinel was removed goes with it), and
  `markup-assert` checks every inline object still anchors on a U+FFFC.
  Issue #304 — a `revisions_snapshot` row carries a stable
  `revision_id` (`DocumentTree::revision_entries`: a content hash —
  kind, author, date, `w:id`, move name, covered text — probed to be
  unique in document order; nothing stored on the model), which
  `AcceptRevision` / `RejectRevision` take instead of the range, so two
  wrappers over one range — and each change of a mark carrying several
  (`RevisionSlot::Mark(i)`, one row each) — are all reachable; resolving
  either half of a tracked move resolves every move revision sharing its
  `move_name`.
- **Annotation ids (issue #295).** Regenerated content never prints a
  tracked-change annotation `w:id` (`ins` / `del` / `moveFrom` /
  `moveTo` / `rPrChange` / `pPrChange` / …) directly: `writer::
  revision_ids` writes a KEEP-`n` token for an id the model carries
  (`serialize_paragraph` tokenizes its whole output, verbatim run /
  paragraph properties included) and a FRESH token for an engine-made
  revision; `write_docx_inner` resolves them over every regenerated part
  together (body first, then headers / footers, notes) — a KEEP keeps
  its id the first time unless passthrough bytes of its own part spell
  it, the rest get ids above every id in the package (fidelity first: an
  id two source parts already shared is left alone). A run split in two (sub-
  range formatting, a paragraph split, a writer cut) writes its
  `<w:rPrChange>` once with the source id; range markers are never
  rewritten; a save that regenerates nothing is untouched. Issue #656 —
  the token can never be forged by document content: it is spelled with
  two C0 controls (U+0001 / U+0002) no XML part can carry, which
  `push_escaped` / `push_escaped_attr` and the reader's repair replace,
  and it is read (`finalize`, `detokenize`, `tokenize_annotations` share
  ONE markup scan, `start_tags`: character data, comments, PIs and CDATA
  skipped, attributes read as attributes) only as the WHOLE `w:id` value
  of an annotation start tag. The old U+E000 / U+E001 delimiters were
  ordinary text (icon fonts), and a save rewrote or deleted it. The reader
  also models a run's `<w:rPrChange>` as a `FormatChange` revision over
  the run (`parts::format_change`: `prev_attrs` = the recorded rPr) —
  the element still rides the grab bag; accepting drops it
  (`SpanStyle::for_typing`), rejecting restores `prev_attrs`.
- **The start tag of a tracked change is the source's (issue #306):** one that
  says more than the model holds (`w16du:dateUtc`) is in `SourceMarkup::changes`;
  `writer::change_tags`, the one place that opens a change, finds it for every
  piece an edit cut the change into. Harness: step 335.
- **Tracked formatting made in the editor (issue #381).** With review
  mode on, `ApplyFormatting` goes through
  `DocumentTree::tracked_apply_style_targets` (engine `tracked_format.rs`):
  one `FormatChange` per stretch of uniformly formatted text, each with
  ITS own previous `SpanStyle`; bytes a pending `FormatChange` covers
  record nothing (one record per run — the original); bytes a change
  (tracked or not) returns to their recorded LOOK lose the record and a
  source `<w:rPrChange>` bag element (unset on/off read as off over the
  paragraph style's run formatting). The writer
  (`writer_format_change.rs`) hands a covered segment whose style carries
  no `<w:rPrChange>` one more grab-bag fragment — `<w:rPrChange w:id=
  {token} w:author w:date>` + the recorded `<w:rPr>` through
  `rpr_children` (`<w:rPr/>` when empty) — so every run path writes it at
  its rank as a pure insertion. Never emit it outside that helper.
  Harness: `tools/roundtrip` step 68.
- **A paragraph MARK's tracked formatting (issue #372).** A covered mark
  (`RangeTarget::mark`, #489) records ONE `FormatChange` in
  `Paragraph::mark_revisions` (appended; `prev_attrs` = the old
  `mark_style`, `None` when it had none), dropped when a later change
  makes the mark LOOK as recorded (`tracked_format::Look`, the ONE text
  fold). The reader lifts
  a mark `<w:rPrChange>` out of the mark rPr fragment like its `<w:ins/>`
  (`split_mark_revisions` → `format_change::mark_format_change`); the
  writer re-injects it as the mark `<w:rPr>`'s LAST child
  (`with_mark_revisions` → `rpr_change_xml`). A record holds the whole look,
  the engine's own too. The resolver's mark walk accepts (record dropped) or
  rejects (`mark_style` = the record's look) it; a mark Enter makes of a mark
  whose look is pending has a record of its own of the same change
  (`pending_mark_look`), so a rejection finds it on both. A mark format change
  tints no pilcrow. Harness: `tools/roundtrip` step 68e.
- **Paragraph-property changes (issue #382).** `<w:pPrChange>` is
  `ParaProperties::change` (`engine::ParaPropsChange`, `para_change.rs`;
  an attachment like the bag — the direct level's, carried into `props`
  by the cascade) AND still rides the pPr grab bag (the writer's source).
  The reader reads the recorded `<w:pPr>` through the body parser
  (`parts::format_change::para_props_change`, `reroot_in_body`; a
  thread-local guard keeps a nested one unread). `revision_entries` lists
  it as `RevisionSlot::Props` (row `para_props`, "Paragraph formatted");
  `resolve_revisions` accepts (drop record + element) or rejects (restore
  style / direct properties / list binding, keep the mark `<w:rPr>`,
  re-cascade). Harness: `tools/roundtrip` step 69.
- **How a table is set (issue #660).** `<w:tblPrChange>`, `<w:trPrChange>`,
  `<w:tcPrChange>` are `PropsChange` inside the properties they are about
  (`engine/src/table_change.rs`), read by the live readers and still riding the
  grab bag; `<w:tblGridChange>` belongs to the `<w:tblPrChange>` beside it
  (alone it stays verbatim, as `<w:tblPrExChange>` does). A rejection leaves the
  marks of rows and cells and vertical merges alone. Harness: `tools/roundtrip`
  steps 325 / 326.
- **Paragraph commands made in review mode (issue #662).** Every
  paragraph-level command (alignment, indents, line spacing, direction,
  style, borders, shading, tab stops, list on / off / level) goes through
  ONE recorder, `DocumentTree::paragraph_command` (engine-wasm
  `fold_changed_pieces`, so every body command and every `TABLE_CELLS`
  piece): each paragraph whose `PropsState` (style + direct properties +
  own list binding; the mark `<w:rPr>` and the change itself left out) the
  command changed records `ParaPropsChange` (author, review date, no
  `w:id`) unless it already has one — one record, the original — and a
  record the change returned the paragraph to is dropped (tracked or not).
  The other doors call the same recorder: Enter in an empty list item (now
  allowed with review mode on, body only), the #731 typed-RTL stamp
  (`with_typed_direction`), and the next-style switch of a tracked Enter
  (issue #677 — the right half keeps the original mark, so its Heading 1 →
  Normal is recorded and Reject All restores the heading). `ApplyStyle`'s
  #747 run reset is the RUN half (`Paragraph::settle_run_changes`): the
  `ApplyFormatting` recorders (`record_format_change` /
  `record_mark_format_change` against the formatting the runs had, then the
  `Look`-based drops under the new style), so only the runs the reset
  really changed carry a `<w:rPrChange>` and Reject restores the size it
  removed. Stories record nothing (the resolver walks the body only). The writer
  (`writer_format_change.rs` `with_props_change`) hands an engine-made
  record to the pPr as one more bag fragment — `<w:pPrChange w:id={FRESH}
  w:author w:date><w:pPr>…recorded…</w:pPr></w:pPrChange>` (`<w:pPr/>` when
  empty), through `ppr_children` — so a spliced source `<w:pPr>` gains it
  as a pure insertion; reject re-derives `props` before the list binding so
  a style's list is never baked in as a direct `<w:numPr>`. Harness:
  `tools/roundtrip` step 69e; e2e `tracked-paragraph-commands.spec.ts`.
- **Recording structural tracked changes (issues #301 / #298).** Enter
  with review mode on (`DocumentTree::tracked_split_paragraph`, engine
  `crates/engine/src/tracked.rs`) records the NEW mark — the one ending
  the left half, Word's `<w:ins/>` on the first paragraph — as inserted;
  `split_at` carries the text revisions — and, issue #292, the
  hyperlinks — onto both halves, so `split_paragraph`, tracked Enter, a
  cross-paragraph delete's halves and clipboard slices all do (a
  straddling change is cut once, `tracked::split_revisions`; the right
  piece drops its source id, and `concat` re-joins the two pieces). A
  tracked deletion (`try_tracked_delete_range`; `tracked_delete_range`
  wraps it) works over any range between two paragraphs: per paragraph
  the reviewer's own pending insertions are removed outright (the #265
  path, `revisions::remove_text`), already-deleted bytes are left alone,
  the rest is marked `Delete`; every swallowed mark (one whose merge
  partner on accept — the next paragraph, past any table the range
  deletes whole — is in the range) is marked `Delete` — or, when it is
  the reviewer's own inserted mark, removed (the paragraphs merge through
  `merge_paragraph_with_next`). Issue #365 — tables, Word's way: a range
  crossing a row boundary or entering a table from outside deletes every
  row it touches WHOLE (`RowProperties::revisions` += `Delete` — the
  `<w:trPr><w:del/>` — plus the cells' contents as text; a nested
  table's rows marked too; the reviewer's own inserted row removed
  outright), a range across cells of ONE row deletes each cell's
  sub-range. Issue #755 — a range from the very START of a paragraph into
  a table also deletes the mark in front of the table (the untracked #615
  rule, same exceptions: a section-break mark, or a table going whole with
  no paragraph after it), and an ACCEPTED deleted mark of a paragraph left
  empty in front of a table removes the paragraph
  (`remove_emptied_before_table`) — accept == the untracked delete. Only an
  end that addresses no paragraph is refused
  (`TrackedEditError::NoParagraph`, answered as `Event::Error` — never a
  silent no-op). Tracked Backspace leaves the caret at the START of what
  it marked (Word: it steps over struck text). Issue #366 — a paste with
  review mode on (`tracked_insert_multiline` / `tracked_insert_rich_blocks`)
  records its text as `Insert`s and every mark it creates as inserted
  (a pasted table's rows as inserted rows); replacing a selection marks
  it deleted first. An IME commit goes through the tracked typing path.
- **Tracked changes in every story (issue #368).** The document's stories
  — the body, every header / footer part, every referenced note, the text
  boxes anchored in any of them — are addressed by `engine::StoryRef`
  (`crates/engine/src/stories.rs`: root + chain of text-box hops). A
  story other than the body is edited and resolved as a tree of its own
  (`DocumentTree::story_tree` → `with_story_blocks`), by the body's own
  functions: the editor's story adapter runs the SAME recorders
  (`tracked_insert_text` / `tracked_split_paragraph` /
  `try_tracked_delete_range_rows` / `tracked_insert_multiline` /
  `tracked_apply_style_targets`), `resolve_revisions` runs the same pass
  per touched story (`RevisionPick::within`; a text box before the
  paragraph hosting it, the body last), and `revision_entries` lists them
  after the body's, `RevisionRef::story` in every address. A story nothing
  was decided in is not written, so its part keeps its bytes. Never add a
  per-story recorder or resolver, or walk `headers` / `footers` / notes by
  hand: iterate `DocumentTree::stories()`. A story write strips the section
  marker ONLY (`strip_section_markers`) — tracked marks, content-control
  envelopes and source markup are the story's own. While a story is edited
  Accept / Reject keep it open unless the decision removed it or moved the
  text box (`Engine::settle_story_after_resolution`, `review_story.rs`).
  `trackedChanges` protection admits there what it admits in the body, but
  for comments (`ProtectionClass::admitted_in_story_by`). Harness: `tools/roundtrip`
  step 85. Paragraph formatting there records its `<w:pPrChange>` like the
  body's (issue #867).
- **A story edit carries what the stories share, both ways.** The ONE list is
  `DocumentTree::take_shared` (styles, table styles, link styles, lists, theme,
  settings; exhaustive over the document's fields): `story_tree` takes it out
  with the story, `with_story_edit` brings it back with what the edit added
  (the style of the table it inserted). Never put a story's blocks back
  without it and never copy one of its fields by hand: table styles that came
  back but had not gone out wiped every table style of the document. Who asks
  how much room there is (`text_area_at`: a table's or a picture's width) uses
  `story_tree_on_page` (#809: the section that shows the story, a text box its
  own width); in engine-wasm that is `Engine::with_selection_page`.
- **A cell rectangle (issue #618).** With review mode on any key over a
  `TABLE_CELLS` selection records the contents of exactly its cells
  (`DocumentTree::tracked_delete_cell_rect`, cells from
  `cell_rect_targets`, called by `Engine::tracked_delete_rows` ahead of the
  range path); no row is marked, so accepting it is the untracked clear. A
  replacement goes in at the result's `start` (the rectangle's first
  cell), never at the selection's. Harness: step 86.
- **A picture (issue #804).** `InsertImage` with review mode on records
  its `U+FFFC` through `tracked::record_insertion`, the ONE rule for bytes
  inserted by a reviewer (typed text too); reject takes sentinel and
  picture, the writer wraps the drawing's run in `<w:ins>`. Deleting one
  marks the sentinel. Harness: step 87.
- **Table-row revisions (issue #365).** `<w:trPr><w:ins/>` / `<w:del/>`
  (both, in source order) read into `RowProperties::revisions` (modeled
  `CT_TrPr` children — no longer bagged), so the verified `<w:trPr>`
  passthrough covers them; a regenerated `<w:trPr>` emits them at their
  rank (before `<w:trPrChange>`) with #295 id tokens. The resolver
  (`resolve_revisions`) resolves rows in the mark walk, after a table's
  cells and before the paragraph in front of it: an accepted deletion /
  rejected insertion removes the row (`remove_table_rows`, comment anchors
  via `remap_table_cells`; a table left without rows goes via
  `remap_block_splice`). `revision_entries` lists row changes of
  top-level tables as `RevisionSlot::Row { row, index }` (path = the
  table), `revisions_snapshot` rows carry `row`.
- **Structural edits by command (issue #442).** With review mode on,
  `InsertRow` / `DeleteRow` / `InsertTable` / `InsertSectionBreak` go
  through `engine::tracked` recorders (`tracked_insert_row` /
  `tracked_delete_row` / `tracked_insert_table` /
  `tracked_insert_section_break_at`; body and story paths): a new row is
  an inserted row, a deleted row is `mark_rows_deleted` (marked whole +
  its text, the reviewer's own inserted row removed), a new table is
  `stamp_inserted` (every row inserted) and — when it needs an escape
  paragraph — a tracked split of the paragraph in front (so reject
  restores the document exactly), a section break marks the mark that
  carries it inserted (reject = the #367 merge). No new `Command`. The
  writer emits them through the existing `<w:trPr>` / mark-revision
  paths; untouched source rows re-emit byte for byte. Harness:
  `tools/roundtrip` step 63.
  Tab in a table's last cell appends its row through the same insertion
  (`row_inserted`, issue #601): recorded in review mode, and - though it
  travels as `MoveCaret { NextCell }`, a selection move - held to
  `InsertRow`'s protection class (`Engine::protection_class`, issue #745).
- **Nested tables (issue #440).** Every revision walker reaches every
  nesting depth down to `engine::MAX_TABLE_NESTING` (64, the
  reader's `MAX_TABLE_NESTING_DEPTH`; the #378 bound): the resolver's
  text pass / `has_revisions` / the move-marker sweep walk
  `engine::for_each_paragraph_nested` (`fields::for_each_paragraph_deep` is
  the same walk since issue #697), the mark / row walk (`resolve_marks_in`)
  recurses with the same bound, `revision_entries` lists rows and cell
  paragraphs of nested tables (so `AcceptRevision` / `RejectRevision`
  by `revision_id` reach them), and a tracked row deletion records the
  text of nested tables too (`mark_rows_deleted`). `revisions_snapshot`
  lists every entry — cell paragraphs included — with its full `path`
  and table `depth` (the review pane's depth marker); `block` is the
  top-level block. Harness: `tools/roundtrip` step 62.
- **Run padding (issue #245).** Pretty-print whitespace inside a source
  `<w:r>` rides `SourceRun::pad` (`open` / `after_rpr` / `close`) and is
  re-emitted on every regenerated piece of the run; a source bare `<w:t>`
  whose text already had edge whitespace (`SourceRun::bare_edge_ws`) keeps
  its bare spelling.
- **Field source form (issue #246).** A field read from `.docx` carries
  `Field::source` (`engine::FieldSource`): a `<w:fldSimple>`'s start tag
  + `</w:fldSimple>`, or a complex field's source prologue (begin run —
  `<w:ffData>` included — through the separate run; the markers captured
  inside it are dropped, the bytes carry them) + its end run. The writer
  (`open_field` / `close_field`) re-emits them; a `<w:fldSimple>` only
  outside a `<w:del>` and while its element nests with every regenerated
  wrapper (`simple_field_nests`), else the complex form.
  **An edited code changes its own letters in those bytes (issue #274):
  `writer::field_code`.** `ffData`, the name bookmark, `fldLock` / `dirty`,
  rsids, run looks, the spaces around the code and the runs of a field nested
  in it stay; the patched bytes are read back and written only when they say
  exactly the new code, else the standard form is built (a nested field that
  comes or goes). Never drop a `Field::source` because the code changed: its
  `instruction` says what the BYTES say. In right-to-left text the engine
  marks its runs (`fields::marked_right_to_left`, #827). Harness:
  `tools/roundtrip` step 221.
- **A locked field (`w:fldLock`, Ctrl+F11 in Word) shows what it has (#1205).**
  Whoever works fields out (page, save, F9, Find) walks
  `Paragraph::live_fields`, never `p.fields`: it leaves out a locked one and
  what stands in its result (ECMA-376 §17.16.18). The lock is
  `FieldSource::locked`; a changed code keeps it, a locked `SEQ` still counts. In
  a `.doc` it is a bit of the part's `Plcfld` (`format-doc` `anchors.rs`).
- **Field results are replaced, never their neighbours (issues #695 /
  #696 / #697).** DATE / TIME pictures render through ONE renderer,
  `fields::render_date_time_picture` (ECMA-376 §17.16.4.1: `d`…`dddd`,
  `M`…`MMMM`, `yy` / `yyyy`, `h` / `H`, `m`, `s` / `ss`, `am/pm`,
  `'quoted'` literals); month / day / am-pm names are in the result run's
  language (`engine::DateLanguage`, resolved only by
  `StyleCascade::field_language`: `w:bidi` for Arabic text, else `w:val`,
  else the document default; digits stay ASCII, `\h` / `\u` / `\s` go
  through `DateCalendar`, #782 / #827); a picture whose input is
  absent evaluates to `None` — the cached result stands, never a
  half-rendered one. A result splice takes `fields::field_splice_order`
  (disjoint ranges, a nested result goes with the outer one), and the
  restamp / code view / `has_any_fields` reach every table depth. TOC
  regeneration (`DocumentTree::regenerate_tocs`) replaces the RESULT
  only: text before the `begin` is split off with its overlays
  (`split_at` / `concat`), a Tail paragraph whose content follows the
  `end` (`TocRegion::tail_kept` — the `end` at the start of the paragraph
  after the result, Word's shape once the empty closing paragraph was
  deleted, or text after it) stays its own paragraph and is collected as
  a heading, bookmarks inside the old result move to its start, and the
  Head / Tail keep their `FieldSource`. `SetFieldInstruction` goes through
  `Field::normalized_code` (`{ CODE }` unwrapped; a local field cannot
  become a TOC, a TOC cannot become another kind).
- **Field phases (issue #350).** Text (`<w:t>`, `<w:delText>`, tabs,
  breaks) never enters the visible paragraph while any open field is in
  its instruction part (`field_code_hidden`) — a nested field's RESULT
  there is code too: `IF { MERGEFIELD x } = …` shows only the IF's
  result, the inner field gets no overlay and joins the outer
  `Field::instruction` as `{ MERGEFIELD x }` (Word's code-view spelling);
  its bytes ride the outer field's source prologue. Nesting is capped at
  32 (`FieldCap`; deeper fields are hidden code), a `separate` / `end`
  with no open field is ignored (its run kept verbatim), and a field
  still in its instruction part at `</w:p>` is closed there
  (`close_open_field_code`) — a stray `begin` can no longer hide every
  later paragraph — with the broken code kept as one content marker
  (`MarkupCapture::close_field_spans`). Result-part fields still span
  paragraphs (TOC). Each case is a `DocxWarning`. Written
  from the model, `{ CODE }` in an instruction is a field again
  (`writer_nested_code.rs`, #408); a picture or a note mark in field code is no
  object.
- Offsets are remapped by `delete_text`, `split_at`, `concat` and — for
  every in-place text change — `Paragraph::splice_text` (`engine::
  text_remap`, issues #250 / #252), which returns the `TextEdit` the
  caller also feeds to `DocumentTree::remap_text_edit`, so the source
  markup and the tree-level `comment_ranges` see ONE edit record
  (insert / tracked insert + own-insertion delete / inline objects /
  accept-reject / rich paste / field restamp all route through it — a
  restamp that left the markup stale used to drop the `_GoBack` bookmark
  after a FILENAME field, issue #246).
  `SourceMarkup::text_len` still makes an unaware edit go *stale* in a
  release build (runs / markers ignored, never misplaced); test builds
  (`engine` feature `markup-assert`, on in `cfg(test)` and engine-wasm's
  dev-deps) assert on every `UndoStack::push` that nothing went stale.
- **Start-tag spelling (issues #248 / #290).** `SourceAttr::ws` keeps the
  whitespace before an attribute when it is not one space (a `<w:p>` /
  `<w:tr>` start tag broken over several lines), `SourceAttr::spelled` what
  stands behind its name when that is not `="value"` (single quotes, spaces
  around the `=`, spaces before the `>`); only `attrs_xml` writes them. A
  value a save changes is written plainly.
- `tools/corpus-native` reports `edit_check.source_bytes_rewritten` (bytes
  of the original the edited save rewrote; 0 = pure insertion) — the
  primary bound since issue #251, see "Round-trip diff bounds" above — next
  to the informational size-delta bound, and (when `> 0`) a cheap
  `rewrite_cause` tag (`hyperlink` / `comment anchor` / `form field` /
  `sdt` / `fldSimple` / `move` / `table` / `rPr` / `other`) tracking the
  corpus against issues #242–#249. Two one-byte shapes are tagged first,
  by shape (issue #248): `empty <w:p/>` (#267 — typing into a
  self-closing paragraph rewrites its `/`) and `t preserve` (a bare
  `<w:t>` gaining `xml:space="preserve"` — two insertions the
  single-region metric reports as one rewritten `>`).
- **The regenerator is measured on its own (issue #384).**
  `format_docx::writer::regen_check` runs one ordinary `write_docx` with a
  probe on: every clean paragraph (body and cells, any depth) is also
  regenerated in the exact write context and compared with its source
  bytes; `tools/corpus-native --regen-check` histograms the mismatches by
  class (`proofErr-order` / `whitespace` / `instrText-space` / `smartTag` /
  `mixed` / `other`, the same shapes `classify_rewrite` now tags). The
  classes it found are fixed by construction:
  - **Marker slots.** Every marker records where it sat among
    the wrapper boundaries at its offset (`SourceMarker::closes_after` /
    `opens_before`, counted by `MarkupCapture` from `wrapper_open` /
    `wrapper_close` / the field `separate` / `end` — a run holding a field
    character is a boundary, any other run ends the stretch). The writer
    builds the ends (field, revision, hyperlink, span tails) and starts
    (span heads, hyperlink, revision, field) at an offset as pieces and
    interleaves the markers by slot (`emit_boundaries`), clamped to what
    is there — a `<w:proofErr/>` before `</w:hyperlink>` stays inside the
    link, an edit that moved a marker can never make it cross a wrapper.
    The openers and closers of wrappers have slots too: one that begins or
    ends where a link, a change or a field does stays on its side of it.
  - `_Toc*` bookmarks keep their source position as *verified* markers
    (`SourceMarker::toc_bookmark`): replayed while the paragraph still owns
    the bookmark (then it does not wrap the content there), dropped
    otherwise (a split's right half).
  - A TOC's Head / Tail carry `Field::source` too (the verbatim prologue —
    untrimmed instruction, run properties, whitespace — and the end run);
    `emit_span_event` writes them while the instruction is unchanged.
  - In-paragraph `<w:smartTag>` / `<w:customXml>` are opener / closer
    pairs like a run-level `<w:sdt>` (#272); `<w:delInstrText>` is read as
    the instruction of a field inside a deletion (a source prologue is
    respelled where it goes into or out of one, #1095); fields and tracked
    ranges nest by their length, the shorter one inside; of two fields over
    the same text the reader names the inner one first; `RunPad::inner` / the
    lead keep
    whitespace between a run's children; an empty `<w:pict/>` run is kept
    verbatim; a source paragraph with no text mints no empty run and stays
    self-closing when nothing is inside.
  Harness: `tools/roundtrip` step 56 (`regen_classes.docx`).

## `settings.xml` toggles are patched only when they change (issue #354)

`settings.xml` rides the passthrough; `parts::settings::parse_settings_xml`
is its ONE parse. The writer owns five toggles (`writer_settings_patch.rs`:
`evenAndOddHeaders`, `trackRevisions`, `mirrorMargins`,
`displayBackgroundShape` (#860), `autoHyphenation` (#1215)) and compares each
live value with what that parse reads from the SOURCE part — not
`settings_dirty`: equal → bytes kept (any spelling); on → every
occurrence removed and the bare element inserted at its CT_Settings rank
(after the last ranked child before it); off → removed. A package without
the part gets one (content-type override + relationship) only when a
toggle is on; a tree without a package (a `.doc`) also says its protection there
(#1083). Review mode is engine state (`tracking_changes`, no undo
step): `trackRevisions` seeds it on open and `Engine::save_docx_bytes`
stamps it back (`saved_track_revisions`: under `trackedChanges` protection
the document's own value is kept). A new owned toggle is one `TOGGLES` row.
The `<w:footnotePr>` / `<w:endnotePr>` of the whole document go the same way,
child by child (#1339): the ids of the separators in them stay, and those this
save puts into the notes part come behind them (#1263).
`<w:documentProtection>` (#447 / #1343) is compared and patched the same way,
in Word's spelling (`w:cryptAlgorithmSid`, `w:hash`; a Strict part has only the
newer one).
Harness: `tools/roundtrip` step 65 (`track_revisions.docx`,
`mirror_margins.docx`) and step 250 (mirrored margins switched in Page
Setup, `Command::SetPageSetup`, #610).
`<w:defaultTabStop>` (#639) is no toggle: it is read into
`DocumentSettings::default_tab_stop` and passes through with the part
(`default_tab_stop.docx`); only a part minted for a package that has none
writes it. So does `<w:decimalSymbol>` (#881,
`DocumentSettings::decimal_symbol`: one mark, else unset). A `<w:tab w:val="bar">` is `TabKind::Bar`: read, written back,
never a stop.
`compatibilityMode` (#1001) likewise: a file that was read keeps what it says,
also nothing (then it is a Word 2007 document, [MS-DOCX]); a document made here
(engine-wasm `in_word_2013_mode`: start page, New, `.txt`, `.html`) asks for
15 and its minted part says so, or Word opens it in compatibility mode.

## `styles.xml` is patched, not regenerated (issue #371)

`ModifyStyle` (`styles_dirty`) no longer rebuilds the part from the
engine's paragraph-style table (which dropped every character / table /
numbering style, `<w:latentStyles>`, unmodeled `<w:docDefaults>` children
and the unmodeled children of the styles it kept). With a source part
(`write_docx`, the UI save path through `source_package` included),
`writer::styles_patch` copies it and re-writes only:

- a paragraph style whose model (`<w:name>`, `basedOn`, `next`, pPr, rPr)
  no longer equals what its source `<w:style>` element produced (the
  part re-parsed — no recorded model needed): spliced child by child
  (`ppr_splice::splice_style` — `<w:pPr>` through the #419 pPr splice, the
  `<w:rPr>` through `splice_rpr`: unchanged children keep their bytes,
  unmodeled ones such as `<w:kern>` / `<w:lang>` / `<w:link>` /
  `<w:uiPriority>` / `<w:rsid>` stay, a changed child adopts its source
  twin by meaning);
- `<w:docDefaults>`, only when the defaults changed (regenerated whole);
- a style the source does not have, appended before `</w:styles>`: one that
  came with a paste (`source_xml`, #1301) as its own file wrote it, with what
  is another here or was changed since spliced in the same way.

Only the LAST source element of an id is compared (the parsed table's).
`build_styles_xml` remains the path for a package without `styles.xml`
(`build_minimal_docx`, an engine-authored tree); it defines every character
style the package's runs name, edited or not (issue #627,
`character_styles_to_write`). Character styles are mirrored and patched like
the paragraph ones (issue #801). Numbering styles are not mirrored: the
part's own bytes are the source of truth, and format-docx's `StyleTable`
models their id / name / type / `basedOn` for the read-time cascade. A
clipboard fragment sends the source's part, patched once a style was edited
(`build_fragment_docx`). Table styles are mirrored READ-ONLY (issue #356, below);
the patch writes only those that are new.
Harness: `tools/roundtrip` step 58 (`styles_patch.docx`);
`tools/corpus-native`'s `style_check` (bold toggled on `Heading1` or the
first paragraph style: only that element of `styles.xml` may change).

Issue #658 — a style's user-interface children (`<w:uiPriority>`,
`<w:qFormat>`, `<w:semiHidden>`, `<w:unhideWhenUsed>`, `<w:hidden>`) are
read for every style type into `StyleDef::gallery` and mirrored onto
`engine::ParagraphStyle::gallery` (what `DocumentTree::style_gallery`, the
style menu's list, orders and filters by). No command edits them: the
patch keeps a source style's bytes, and `emit_paragraph_style` writes the
model's flags (CT_Style order) for a style it builds from the table.

## `numbering.xml` is patched, not regenerated (issue #765)

A list edit (`NumberingDefinitions::dirty`) no longer rebuilds the part from
the model, which does not hold everything a level says: it dropped `w:pStyle`,
`w:nsid` / `w:tmpl` / durable ids, picture bullets. `writer_numbering.rs`
`saved_part` re-reads the
SOURCE part and compares: nothing differs → the source bytes; else
`patched_part`:

- a new `<w:abstractNum>` goes after the last one (before the first
  `<w:num>`), a new `<w:num>` after the last one (before
  `<w:numIdMacAtCleanup>`), in the root's own prefix scope;
- a changed level is spliced child by child (`level_xml` →
  `ppr_splice::splice_children`): an unchanged child keeps its bytes, an
  unmodeled one stays, `<w:ind>` changes its own attributes;
- a num minted from another one copies the LEVEL bytes of its source
  (`LvlOverride::lvl_from`, else the abstract's `<w:lvl>`), so a moved or
  restarted list keeps its bold red numbers; a level whose bytes use a prefix
  bound below the root is written from the model instead.

A part it cannot read is built whole (`built_part`); a package without one gets
the part, its relationship and content type only when a paragraph uses a list.
The clipboard's `.docx` fragment goes through the same function with the source
package's part (`build_fragment_docx`). `writer_part_edit.rs` (`scan`,
`insert_before` / `insert_after`, `open_up`) is the ONE splicer of a part's root
children, `settings.xml` included. Harness: `tools/roundtrip` steps 105-109
(`numbering_part.rs`; `shared_abstract_numbering.docx`, whose markers are Word's
own, `rich_numbering.docx`, `web_numbering.docx`); e2e
`list-numbering-word.spec.ts`.

## Table source markup (issue #248)

A *regenerated* (dirty) table stays byte-close to its source through
`Table::source_markup` / `TableRow::source_markup` /
`TableCell::source_markup` (`engine::TableSourceMarkup`,
`RowSourceMarkup`, `CellSourceMarkup`; captured by `parts::table`,
replayed by `writer::regenerate_table` / `emit_table_row` /
`emit_table_cell`):

- `<w:tbl>` / `<w:tr>` / `<w:tc>` attributes (row rsids,
  `w14:paraId`) re-emit verbatim.
- Each property element (`<w:tblPr>`, `<w:tblGrid>`, `<w:trPr>`,
  `<w:tcPr>`) is an `engine::SourceElement<T>`: `lead` (the whitespace
  before it, always re-emitted with the element), the source bytes and
  the model they produced. The bytes are re-emitted only while the live
  model equals `model` and only inside `write_docx` (the #199 rule);
  otherwise the element regenerates and adopts its unchanged empty
  children's source spelling (`PrChildren::adopt`). `<w:tblGrid>` bytes
  carry `<w:tblGridChange>` (the reader no longer appends its history
  columns to the live grid).
- `<w:tblPrEx>` (#103) is unmodeled: captured whole (its borders no
  longer overwrite the table's) and always re-emitted, first in `<w:tr>`.
- Between rows and between cells, the reader runs one `BlockEnvelopes`
  tracker per level (generic over `schema::block_envelope::
  PassthroughSlot`: blocks, rows, cells): whitespace, range markers, unknown
  elements and `<w:sdt>` / `<w:customXml>` wrappers around rows or cells ride the
  row's / cell's `body_xml` (`before` / `after`), and the writer keeps
  them balanced with an `EnvelopeStack` per level — exactly the #120
  block-level mechanism.
- Nothing is offset- or index-anchored: the markup lives ON the row /
  cell objects, so every table command (row / column insert + delete,
  merge, split, cell typing) carries it with the content it describes; a
  fresh row / cell has none and is written plainly; the property bytes
  re-verify at every write. Never add an index-keyed side table.
- Harness: `tools/roundtrip` steps 30 (`table_source_markup.docx`) and 337.
- **Row flags are `CT_OnOff` (issue #735).** `<w:cantSplit>` / `<w:tblHeader>`
  read through `ct_rpr::toggle_on` — the ONE ST_OnOff parser (bare element,
  `true` / `1` / `on` = ON; `false` / `0` / `off` = OFF), like `<w:bidiVisual>`
  and every run toggle. An explicit OFF is the override of a table style's
  value (`RowProperties::cant_split_off` / `header_off`, issue #726): written
  `w:val="0"`, or as the source spelled it (`PrChildren::adopt`); a row that
  never said anything gets nothing. Turning a flag ON writes it bare.
- **`<w:bidiVisual>` has three states (issue #786).** ON is
  `TableProperties::bidi_visual`, an explicit OFF `bidi_visual_off` (written
  back in the source's spelling; `w:val="0"` when the
  editor made it), absent = the table style's (`TableStyle::bidi_visual`,
  folded over `basedOn`). Ask `TableProperties::is_bidi_visual(styles)` /
  `DocumentTree::table_is_bidi_visual` whether a table IS right to left —
  layout, the cache check, cell navigation, the read-back and both HTML
  writers do — never `props.bidi_visual` alone. Turning it off a table whose
  style turns it on records the OFF. Harness: step 74.
- **An unchanged property child keeps its source spelling (issue #441).**
  `adopt_source_children` takes the source twin whenever the container's
  reader reads the SAME value from both (and reads something): a bare
  `<w:trHeight w:val>` never gains `w:hRule="atLeast"`, `w:val="1"` stays, a
  cell's `pct25` pattern survives an alignment edit. The attribute-superset
  test is only for children the reader takes nothing from.
- **Document text in a regenerated table attribute is escaped (issue #736).**
  The `<w:tblStyle>` id and an artwork border name (`BorderStyle::Other`,
  every `emit_border_edge` caller: `<w:tblBorders>`, `<w:tcBorders>`,
  `<w:pBdr>`, `<w:pgBorders>`) go through `push_escaped_attr`; the reader holds
  them UNESCAPED, and a raw `&` / `"` made the #468 save gate refuse the whole
  part. Every other table attribute is a number, a fixed token or a hex colour
  (`<w:tblW>`, `<w:tblInd>`, `<w:tblCellMar>`, `<w:gridCol>`, `<w:trHeight>`,
  `<w:gridSpan>`, `<w:vMerge>`, `<w:shd>`, `<w:vAlign>`, `<w:jc>`,
  `<w:tblLayout>`); a new one that carries document text must be escaped too.
  Harness: `tools/roundtrip` step 71 (`table_toggles.rs`); e2e
  `table-row-toggles.spec.ts`.

## Complex-script run properties (issues #359 / #104 / #249)

- Every Latin run slot has a complex-script twin on `SpanStyle`:
  `font_size` / `font_size_cs` (`<w:sz>` / `<w:szCs>`), `bold` /
  `bold_cs` (`<w:b>` / `<w:bCs>`), `italic` / `italic_cs`, `font_family`
  (`w:ascii`, else `w:hAnsi`) / `font_family_cs` (`w:cs`), `font_theme` /
  `font_theme_cs` (`w:cstheme`). Read apart, cascaded independently (an
  unset twin takes the cascade's twin, never the Latin value — Word's
  rule), written from their own slot. Never fold one into the other.
- Layout picks the set per RUN, by its mark alone (issue #852, measured in
  Word): `<w:rtl/>` (`SpanStyle::rtl`) or a grab-bag `<w:cs/>` shows all its
  text in the twins, any other run in the Latin set, whatever script its
  letters are in (`SpanStyle::forces_complex_script`; `text-model.md`). One
  exception, measured too (#1288): the numbers of an `<w:rtl/>` run (0 to 9,
  with `,` `.` `:` between two digits, not behind Latin letters) are drawn in
  the `ascii` FONT, at the twins' size and weight (`font_slots::numbers`).
- **A run has four fonts, and Word picks one for every CHARACTER (issue
  #415, `engine/src/font_slots.rs`).** `font_family` is the name of `w:ascii`
  (of `w:hAnsi` where that has none); `font_bindings` says what each slot
  holds: that `Name`, one of its own (`Named`), a `Theme` font, or nothing (the
  slot keeps what the level below showed). No bindings = one name in both Latin
  slots. `FontClass::of` has Word's ranges, `SpanStyle::font_stretches` cuts a
  run where its font changes: never ask one class for a whole run. A font from
  a tool claims `ascii` + `hAnsi` (+ `cs`), and `eastAsia` when it is loaded
  and has such letters (`Engine::picked_font`, `FontSlot::All`). A save spells
  the slots the run names, no others. Harness: `tools/roundtrip` step 47f.
- **`w:hint="eastAsia"` (#1235) sends what East Asian and Latin text share**
  (quotes, Greek, Cyrillic, "×", with a Chinese `w:lang w:eastAsia` also "à")
  into the East Asian font: `font_slots::FontHint`, the ranges of
  [MS-OI29500]. On the page only once that font is loaded
  (`StyleContext::hints_at_no_face`): Word always has one, here a stand-in
  would draw the quotes of a Chinese file in a third font. Its other values
  change nothing here and stay in the file.
- Engine-authored formatting sets both (`SpanStyle::with_cs_twins`:
  `ApplyFormatting` and `ModifyStyle` with no `font_slot`, HTML paste);
  `font_slot` = `Latin` / `ComplexScript` narrows it
  (`picked_font::into_font_slot`, the one routing).
- `SpanStyle::char_style` is the run's `<w:rStyle>` id (nothing else of the
  style is in the span, #801); the writer emits it first. A source
  `<w:rPrChange>`'s recorded `<w:rStyle>` rides `Revision::prev_attrs`
  the same way, so rejecting the change writes it back (#295 × #104).
- The paragraph mark (`Paragraph::mark_style`, #293) goes through the
  same `apply_rpr`, so its twins (`<w:bCs>`, `<w:szCs>`, `w:cs`) are
  modeled there too, and so is its `<w:rStyle>`.
- On/off properties write an explicit OFF (`<w:b w:val="0"/>`).
- A regenerated `<w:rPr>` adopts its source by MEANING
  (`schema::source_markup::adopt_source_rpr_children`): a child whose
  source twin folds to the same model value keeps the source bytes
  (`<w:b w:val="false" />`); a
  changed `<w:rFonts>` / `<w:u>` keeps its unowned attributes
  (a `w:hint` other than `eastAsia`, the name beside a `w:eastAsiaTheme` that
  stays, `w:color`); a
  source child the model reads as nothing (`<w:rFonts w:hint="cs"/>`) is
  re-emitted (`w:color auto` is a value, #1070). `<w:rStyle>` is never
  resurrected.
- `raw_font_family` (a family the registry does not ship) follows the
  chosen `font_slot` like `font_family` does (issue #424): a
  complex-script-only edit writes it to `w:cs` and leaves the Latin
  slot alone, a both-slots edit writes it to every slot, and a new name
  at any cascade level replaces both fields — never let a raw name
  rename the other slot or hide behind an inherited family.
- Read-back (issue #423): `SelectionChanged` carries
  `resolved_font_latin` / `resolved_font_cs` + `font_source` (Explicit /
  Theme / Style / Default, and `Substituted` when a substitute face
  serves the named family — issue #329) and `slot_formats`, so the
  toolbar and the Font dialog show the family the caret's text actually
  resolves to; `attrs_at_caret.font_family` keeps its old meaning.
- Substitution (issue #329) is layout-only: the document keeps the name
  it was written with (`w:rFonts` is never rewritten to the substitute);
  `DocumentLoaded` / `FontLoaded.substituted` report what layout swaps.
- Harness: `tools/roundtrip` step 45 (`complex_script_size.docx`, a
  `<w:bCs/>` + `<w:rStyle>` run, a Word-shaped Arabic run), step 47
  (raw family per slot, both storage forms) and step 48 (each Font
  dialog section writes only its own slot).

## Formulas (issue #858)

- `<m:oMath>` / `<m:oMathPara>` (ECMA-376 Part 1 §22.1) in a paragraph is ONE
  inline object, `InlineKind::Math`: `U+FFFC` in the text, a read-only tree for
  layout and reading, and the element's own bytes in
  `InlineObject::source_xml`. **A save writes the bytes, never the tree**, so
  what the reader does not model cannot be lost. `parts::omml` is the one
  reader (body, cells, stories, paste); an unknown element shows its text. An
  edit makes new bytes out of the old ones (`omml_write.rs`, `equations.md`).
- The bytes carry the namespace bindings they use (`self_bound`), so a formula
  can move to another part or document.
- An element with nothing to see in it (`<m:oMath/>`) stays markup, as does
  one that stands between two paragraphs (#899).
- **Bounds.** `engine::math` holds a formula to `MAX_MATH_DEPTH` objects inside
  each other, `MAX_MATH_NODES` nodes and `MAX_MATH_TEXT` bytes; past them the
  structure goes and the text stays. The nodes lie in one flat `Vec`, so
  cloning, comparing and dropping never recurse; a restored snapshot's tree is
  checked (`MathFormula::is_sound`).
- A comment that starts or ends inside a formula is anchored in front of it or
  behind it.
- `MathFormula::linear_text` ([UnicodeMath](https://www.unicode.org/notes/tn28/))
  is what the clipboard's plain text, the accessibility label and the PDF say.
  HTML carries the bytes too (`engine::html_math`), read back by
  `HtmlTarget::with_formula_reader`.
- **Hidden, size and colour (#857 / #1027) are what a save changes in the
  bytes of a formula nobody edited** (`parts/omml_look.rs`). In a file every
  run and every object of the formula says `<w:vanish/>`, `<w:sz>` and
  `<w:color>` for itself; in the model the span over the sentinel does. The
  reader makes the span of what all runs agree on and leaves hidden runs out
  of the tree when only some are hidden; the writer rewrites the bytes only
  when they say something else than the span. A size or colour the span does
  not name stays each part's own.
- Harness: `tools/roundtrip` step 155; fixture `test_fixtures::formulas` (its
  document part is committed as text, `formulas_document.xml`, for the golden
  and the e2e; `NGE_UPDATE_FIXTURES=1 cargo test -p format-docx formula`).

## Hidden text and character spacing (issues #857 / #855)

- `<w:vanish>` is `SpanStyle::vanish` (`None` unset, `Some(false)` an
  explicit off, written as `w:val="0"`), folded like bold (a character style
  toggles the paragraph level, #801, and that one a table style's, #913); `<w:spacing>` (twips), `<w:w>`
  (percent, read with or without `%`) and `<w:position>` (half-points) of a
  run are `SpanStyle::advanced` (`engine::CharAdvanced`, clamped to Word's
  ranges on read; an explicit spacing of `0` or width of `100` is kept, it
  overrides a style). A width out of range, 0 or over 600 %, says nothing and
  stays in the file (`engine::said_char_scale`, measured, #1039). A
  mark's (`mark_style`) and a style's go the same way.
- `<w:webHidden/>` and `<w:specVanish/>` ride the grab bag untouched.
  `<w:trPr><w:hidden/>` hides nothing (Word for the web prints such a row,
  #915).
- `<w:dstrike>`, `<w:bdr>`, `<w:em>`, `<w:u w:color>` and the four effects are
  typed (`SpanStyle::letters`, #1208 / #912), so are `<w:kern>` and the `w14`
  elements of letters (`SpanStyle::typography`); an untouched run keeps its
  own spelling of them (`writer_letter_look_tests`). `<w14:ligatures>` we write
  brings its binding (`roots::OWN_LIGATURES`); `roots::share_ligatures` moves
  it to the root of the part, with `mc:Ignorable`, or an older Word refuses
  the file.
- The saved file always holds the hidden text; only what leaves the
  document another way (clipboard, HTML, PDF, plain text) omits it.
- Harness: `tools/roundtrip` steps 145 / 146 (`char_effects.rs`).

## Charts are read, changed where their numbers were, and made (issues #859 / #947)

- `parts::chart` reads `word/charts/*.xml` into `engine::chart::ChartSpec`, held
  to `MAX_CHARTS` / `MAX_CHART_SERIES` / `MAX_CHART_POINTS` /
  `MAX_CHART_TEXT_CHARS` whatever the part claims (`c:ptCount` is never an
  allocation), and whoever opened the file is told (`ChartSpec::cut_short`,
  `pictures.md`); a damaged part is a chart without data, never a refused
  document. The object keeps its `source_xml`, the part passes through with the
  package: a save is byte-identical, an edit elsewhere a pure insertion.
  A resized or dragged chart is patched like a shape (`drawing_patch`: its
  `InlineObject::drawing` is the shapes reader's "Chart" frame, never painted).
- `stamp_part_charts` gives each chart object the name of its part through the
  rels of the part it stands in (a header has its own); a relationship that
  leads nowhere reads as `chart:<rId>`, a chart with nothing behind it.
- `read_plots` is the one place that says which kinds are read and which are
  only named (`unread_kind`); a third pair of axes, or groups whose axes do not
  belong together, are a "Combination chart" that is not drawn. A label's words
  written by hand come in pieces (`LabelPiece`): the text a file keeps for a
  field in them is literally `[VALUE]`, so it is worked out, never shown. Colours
  and fonts are resolved here (theme, `lumMod` …), layout never sees the theme.
- **"Edit Data" patches, it never rewrites a chart** (`format-docx::chart_edit`,
  `Command::GetChart` / `SetChart`): `markup.rs` knows where every element of the
  part begins and ends, an edit replaces those ranges, so what this editor does
  not know stays. New elements keep the schema's order: Word refuses a chart
  that breaks it. `workbook.rs` writes the same numbers into the few cells the
  formulas (`c:f`) name; it never writes over a cell that is not the chart's
  (`ChartNow::locked` instead), and a table there keeps the size and the headings
  of its cells, or Excel "repairs" the file.
- **The package never changes.** An edited part or workbook is a file of the
  DOCUMENT (`DocumentTree::media`, under its name in the package,
  `chart_edit/files.rs`): undo and recovery hold it like a picture, a save puts
  it in the place of the package's (`saved_file`). So every reader of a chart
  file asks the media FIRST, its relationships through `chart_edit::rows_of`.
  Two charts over one workbook (a copy): the edited one gets its own, the
  original or the copy, and a save asks EVERY chart shown for such a workbook
  (#1396): one that came with the file stands in no `Reference`.
- **A new chart is an edited one** (`chart_edit/new.rs`, `Command::InsertChart`,
  `@nge/ui` `ChartsMenu`): the smallest chart and the smallest workbook are made
  in code and go through the edit of "Edit Data", so how a kind is written stays
  in one place. Its object names the part by its name in the document
  (`r:id="/word/charts/nge_chart_1.xml"`); part, rows and content types come with
  the save (`media_plan`), only while an object names it. A series turned into
  slices gives them colours (`dPt`), or LibreOffice draws them white; without a
  theme in the document every colour is spelled out (`spelled_out`), because each
  program has another theme in mind.
- Harness: `tools/roundtrip` steps 205-209 (`charts.docx`, `report_charts.docx`,
  built in code by `test_fixtures::charts_docx` / `report_charts_docx`); fuzz:
  `docx_gen::build_chart_docx`, a generator of its own because the committed
  seeds pin `build_docx`'s bytes.

## Legacy `.doc` import (issue #567)

Moved to `.claude/rules/doc-import.md`.

## Bookmarks, captions, references and tables of figures (issue #866)

- **Bookmarks have ONE reading, `engine/src/bookmarks.rs`** (`bookmarks`,
  `all_bookmarks`, `bookmark(name)`): the model's own bookmarks and the source
  markers of the ones only transported (`<w:bookmarkStart>` / `End`, across
  paragraphs and at block level) paired by id, the first of a name wins, names
  compare case-insensitively (of two that differ only in case, the exact one). A
  start nothing closes is no bookmark. Links, the PDF and references read it too
  (`anchor_place`, `Paragraph::bookmarks_at`); never scan `SourceMarker`s for a
  bookmark beside it. The ONE list on the wire is
  `Event::DocumentOutline.bookmarks` (every story, `hidden` / `area`; the link
  dialog keeps the body's visible ones), the ONE way there `GoToPlace` (enters
  the story through find's `story_entry`; `select` covers the bookmark, a
  followed link does not). `check_bookmark_name` is Word's rule for a name. Text typed at the start
  of a bookmark or inside it joins it, at its end it stays outside; a bookmark
  goes when all its text does. Adding or deleting one is never a tracked change.
- **A caption is text and a `SEQ` field** (`engine/src/captions.rs`): `Figure `
  + `SEQ Figure \* ARABIC` + the text, in the `caption` style. The sequence is
  named after the label with `_` for the spaces (`sequence_name`). One counter
  numbers them, `renumber_sequences` (`\c` `\n` `\r` `\s`, stories in order; a
  number format it does not know keeps its text): `InsertCaption` and F9 ask it,
  a save does not. "Figure 2-1" (`CaptionChapter`, #1035) has the chapter in
  front, `STYLEREF 1 \s` and a separator, and counts with `\s 1`: such a `SEQ`
  starts over behind a heading of that level or a higher one, whichever figure
  came last. Without such a heading it is refused; one without a number reads
  `0`, as in Word. F9 brings the `STYLEREF`s up to date before what repeats them.
- **An entry of a table of contents looks as its style says** (#146): `toc N`,
  found by its name under any id, else minted as Word defines it. The entry
  itself carries only the tab stops the style lacks; the page number's stands at
  the edge of the column, and an update moves it there (#1111).
- **What is listed is one walk over body and cells, `toc_headings`, for every
  switch** (#147 / #148): `\o` = the built-in heading styles and nothing else,
  `\u` = outline levels, `\t`, `\b`, and `\f` / `\l` = `TC` fields, which show
  nothing and stay source markup (`tc_fields.rs`).
- **A table of contents stands in any list of blocks, and lists the document**
  (#1147): `TocRegion::home` leads to its table cell (none = the body's own
  blocks), `path(b)` to one of its paragraphs; one in a text box, a header or a
  note is a region of that story's tree (`stories_with_tocs`). ONE driver
  updates them all, `with_updated_tocs`, the last one first so that no path
  ahead of it moves, plain and under review. A cell merged over is not walked.
  The reader reads the paragraphs of a cell one by one, so a list that ends in
  a later one (`tocs_in_markup`) is read once more with them, and what it warns
  of is what that last reading found (`CellWarnings`); any other field over the
  paragraphs of a cell stays runs of markup. The page number stands at the edge
  of the section's column also in a cell, as in Word for the web.
- **`\s Name` puts the number of the `SEQ Name` in front of the page, with the
  sign of `\d`** (a hyphen without it), as the counting machinery gives it: a
  hidden `SEQ \h` counts. A heading has its own, a `TC` field the one in front
  of it, an entry behind none the page alone. Not measured in Word.
- An entry is plain text, also of a heading with a word formatted by hand
  (Word for the web, measured).
- **The page of an entry is asked for by its `TocPlace`** (paragraph outside
  every TOC + byte): an update moves blocks, never places. `PageLabels` answers
  for the part of the paragraph that byte is in; a `PAGEREF` asks the same.
- A TOC written as `<w:fldSimple>` or without a `separate` is read as Head +
  Tail like any other. Text typed at the closing mark follows it, a decided
  revision keeps it (#984).
- **A field over several paragraphs is whole, or it is text** (#1177): ONE rule,
  `engine/src/whole_fields.rs`, asked by `push_edit` and by a decided revision,
  so no command looks for itself. What lost an end, or all between its ends,
  loses the rest of its marks; an end exactly at the edge of a deletion stays
  (`beside_gap`, and `pieces_inside` for a decided one: they agree; the entries
  of a list brought up to date under review are in the field, whatever goes in
  front of it, `new_behind`); what a file brought half stays half, and an empty
  list of contents that a rejected update leaves is one still. In a table cell
  such a field is runs of markup (its code, `FieldBuilder::stays_code`, and its
  `end`), which the same rule reads.
- **Of two ends at one place the first in `Paragraph::fields` comes first**
  (#1171): a list may begin where another one ends, and an empty field has both
  its ends there. Read them with `field_ends`, sort with `sort_fields`, never by
  `start`. Text and Enter go behind the ends and in front of the first beginning
  (`slot_for_text`); `split_beside_end` parts a paragraph between two of them.
- A new table builds only itself (`regenerate_tocs_at`); the others wait for F9,
  as in Word (#1218). At the end of a section it stands in front of the break
  (#1381), like Insert Table.
- **A table of figures is a `TOC` with `\c`** (or `\a`: without label and
  number): `TocSwitches::captions`. Same collector, builder and resolver as the
  table of contents; entries in `table of figures` (`TableofFigures`). Captions
  in table cells are listed, those in text boxes are not.
- **A cross-reference is a `REF` / `PAGEREF` / `NOTEREF` on a bookmark**
  (`engine/src/references.rs`). `with_reference_mark` puts a hidden `_Ref…`
  bookmark over exactly what is repeated (a heading's text, "Figure 3", a
  note's mark) or uses the one that is there; `with_reference_field` inserts
  the field. ONE rule says what a reference shows, at the insertion and at F9:
  `reference_value`. What it cannot tell keeps the cached text (text over
  several paragraphs, `\d`, `\* Upper`, `PAGEREF \p`, no layout yet); a
  target that is gone shows Word's error text. A `STYLEREF` in the text is
  one of them (`Places::styled`, #1317). A paragraph number in context
  joins the levels above it unless its `lvlText` spells them (`%1.%2`).
- F9 order, `Engine::updated_references_and_tocs`: `SEQ`, `STYLEREF`, `REF` /
  `NOTEREF`, the tables, then `PAGEREF`. A save updates none of them. In review
  mode the page numbers come from a twin of the document that is updated
  without records, and only results that changed are recorded (`review.md`).
- **A bookmark goes along with text that is cut** (#1035): `Covered` in
  `bookmarks.rs` says which ones a range covers whole, `html_bookmark.rs` writes
  their ends, `settle_pasted_bookmarks` gives one its name only while it is free
  in the document. So a copy leaves it with the original, and in review mode it
  stays with the struck text.
- Not built: captions in stories (#1035); citations (#1034).
- Both tables inserted in review mode are recorded, and an update keeps the
  record (`toc_recorded`, `inserted_by`).
- `caption` and `table of figures` are Word's built-in definitions
  (`builtin_paragraph_style`), minted when first used and in no style menu until
  then (`BUILTIN_PARAGRAPH_STYLES` stays the menu's list).
- roundtrip steps 235 (bookmarks), 236 (captions), 237 / 238 (references), 239
  (table of figures).

## What a file says of itself (issue #127)

- `docProps/core.xml` has one writer, `parts::core_props`: a file made here gets
  the part and its two rows, an opened one keeps its own with the values the
  save changed put in place (`modified`, `lastModifiedBy`, `revision`), and one
  without the part gets none. `Engine::saving` (`engine-wasm/src/file_says.rs`) decides that a
  save has something new; without a change since the last one, or with a clock
  that does not say its `utc_offset`, nothing is written.
- Made here is what `note_made` says, never "has no package": an old `.doc`, a
  text and HTML have none either, and somebody else made them at another time.
  About that the new file is silent, and AUTHOR keeps the name it shows.
- CREATEDATE, SAVEDATE and PRINTDATE show it on the page (#1068). A save paints
  nothing itself, its clock is not the page's: SAVEDATE is painted when the
  shell puts the page's clock back (`Engine::saving`), and only where a field
  shows a time of the file does a new one lay anything out.
- The name is the one given for comments and changes, never "You": nobody named
  is written as nobody, also over the name of whoever saved it before.

## Don't add scope you can't preserve
- Phase 1 doesn't preserve formatting runs. Adding partial run support without proper preservation will fail the round-trip diff bound on existing fixtures.
- Phase 2+ will introduce `Run` model with bold/italic/font/size. Add corresponding XML emission only when the parser reads them too.
