---
description: Opening legacy Word 97-2003 files (.doc) — a read-only importer into the same document tree.
paths:
  - "crates/format-doc/**"
  - "crates/engine-wasm/src/doc_form_tests.rs"
  - "crates/engine-wasm/src/doc_open_tests.rs"
  - "crates/engine-wasm/src/doc_review_tests.rs"
  - "fuzz/src/doc_gen.rs"
  - "fuzz/src/doc_gen/**"
  - "ts/e2e/helpers/doc.ts"
  - "ts/e2e/helpers/doc-password.ts"
  - "ts/e2e/open-doc.spec.ts"
  - "ts/e2e/open-doc-review.spec.ts"
---

# Legacy `.doc` import (issue #567)

- **One dispatch, by bytes.** `Engine::load_docx_bytes_with_limits` sends an OLE
  compound file that is not an MS-OFFCRYPTO encrypted OOXML package
  (`format_doc::is_legacy_compound_file`, over `format_docx::
  sniff_compound_file`) to `crates/format-doc`; everything else goes to
  the `.docx` reader. The file name never decides the format (`@nge/core`
  `docFormatForFileName` maps `.doc` / `.dot` to `docx`). The import is
  read-only: no source package, so a save writes a fresh `.docx` and the
  document name `x.doc` becomes `x.docx` (`docx_name_for_legacy`).
- **Refusals have ONE table**, the second one in `open_error.rs`
  (`doc_open_error_event`): `Encrypted` / `UnsupportedEncryption` ->
  `EncryptedDocument`, `WrongPassword` -> `WrongPassword`, `Container` /
  `Malformed` -> `DocumentUnreadable` (`<stream>:
  <structure>: <fixed phrase + numbers>`, never document bytes),
  `TooLarge` -> `PackageTooLarge`, a non-Word OLE file or a Word 6/95 FIB
  -> `InvalidDocument`. A new `DocError` variant does not compile there
  until classified.
- **A password to open (issue #582, `crypt.rs`; [MS-DOC] 2.2.6, [MS-OFFCRYPTO]
  2.3.5 to 2.3.7).** The first 68 bytes of WordDocument are readable, so
  `fib::Base` is read first; the password is checked against the stored
  verifier, and only then are the three streams decrypted in place: nothing
  behind `crypt::decrypt` knows of it. XOR, RC4 and RC4 CryptoAPI (40 to 128
  bits); any other scheme is refused by its name. The password is tried whole,
  then its first 15 characters: that is what LibreOffice stores of a longer
  one. `DocImport::had_password` makes the `.docx` keep it. Checked against
  files Word wrote (both RC4 kinds); for XOR there is none, its numbers come
  from the specification and LibreOffice opens what the test writer makes.
- **Honest UX.** What the importer leaves out (linked pictures, tables nested
  deeper than the model nests, the former formatting of a changed table) and
  every structure too damaged to read whole is COUNTED
  during the walk (`report.rs`) and rides `DocumentLoaded.warnings` as
  `ReadWarningKind::LegacyContentNotImported` (one entry per class); a newly
  modelled class drops its counter, a newly skipped one adds one — never
  drop content silently. Its sentence has an Arabic one (`@nge/core`
  `arabic.ts`).
- **Tables (issue #576, [MS-DOC] 2.4.3 / 2.6.3).** Every paragraph mark
  records its table depth (`sprmPFInTable` / `sprmPItap` / `sprmPDtap`) and
  what it ends (`table::Membership::mark`: 0x07 = a cell mark, + `sprmPFTtp`
  the row mark; deeper, a 0x0D with `sprmPFInnerTableCell` /
  `sprmPFInnerTtp`); a row mark carries its row's table sprms (`tap::Tap`,
  read through `sprmPHugePapx` from the Data stream when they did not fit the
  FKP page). `table::assemble` builds `engine::Table`s in ONE pass with an
  explicit stack (no recursion), depth bounded by `format_docx`'s
  `MAX_TABLE_NESTING_DEPTH` (deeper paragraphs stay plain paragraphs of the
  deepest cell, counted as `LegacyContent::Tables`). Rows of different
  direction, table style or place are different tables. A place beside the text
  (`table_place.rs`, #624) is the `<w:tblpPr>` a `.docx` has for it, kept and
  read by that reader (`ct_tbl::keep_tbl_pr_children`); 0 down the page is no
  place, 1 is where the page or the paragraph begins. The grid is the UNION of
  every row's `rgdxaCenter` edges (cells span the columns between their
  edges — Word 2000+ horizontal merges; the Word 97 `horzMerge` flags /
  `sprmTMerge` fold merged cells into their first one; vertical merges from
  `TCGRF.vertMerge` / `sprmTVertMerge`), at most 255 columns (`grid_span` is a
  `u8`, else one even column per cell + autofit); the indent is the leading
  edge, `fAutofit` off = `TableLayout::Fixed`. A body or cell that would end
  in a table gets an empty paragraph after it. Tests build tables with
  `test_builder::{Para::cell, Para::row_end, sprm::def_table, Tc}`.
- **Styles and fonts (issue #575) go through the ONE cascade.** The STSH
  (`stsh.rs`) and the `SttbfFfn` (`ffn.rs`) land in the structures the
  `.docx` reader fills (`styles.rs`): paragraph styles become
  `DocumentTree::styles` entries holding their OWN `UpxPapx` / `UpxChpx`
  (`based_on` / `next` by id; Normal, `istd` 0, is `is_default`); the
  default CHP (10 pt, `Stshif.ftcAsci` / `STSHI.ftcBi`) is
  `style_run_defaults`; a paragraph — body or table cell alike, and the
  empty paragraphs table assembly adds (`StyleSheet::empty_paragraph`) —
  keeps `style_id` (`None` for Normal, as Word writes a `.docx`) and its
  direct PAPX as `direct_overrides`, and its `props` come from
  `StyleCascade::recompute` — never a second fold in the importer. A run's
  span is its direct CHPX and the NAME of its character style (`sprmCIstd` ->
  `char_style`), whose definition is an entry of `DocumentTree::char_styles`
  (#801); both styles are folded at layout like `.docx`. Toggle
  operands 0x80 / 0x81 resolve against the chain under the level that
  carries them (`CharProps::resolve`); a physical `sprmPJc80` against the
  style's direction. Font slots keep the font table's NAME
  (`family_from_docx`), so layout substitutes it like a `<w:rFonts>` name.
  Ids: built-in `sti` -> Word's id (`Heading1`; always for Normal and the
  headings), others from the name, unique. TABLE styles (`stk` 3, a row's
  `sprmTIstd`) are not imported into the engine's table-style model
  (#356), so a table takes only its direct TAP. A damaged sheet / table never refuses the
  document: what it holds is used and `LegacyContent::Styles` reports the
  damage.
- **ONE walk reads every story (issue #578).** `reader::Walk::story` turns a
  range of character positions into paragraphs, for the main text as for a
  header, a note, a comment or a text box; `stories.rs` cuts the parts
  (`fib::Parts`) into stories and puts each where the `.docx` reader puts it.
  What stands for something else (a field's characters, a note's number, a
  picture, a shape, a symbol) is decided in the walk alone (`Walk::special`)
  and asked of `fields.rs`, `anchors.rs` or `art.rs` by its position in the
  whole document. Never a second reader for a story.
- **Fields (issue #577)** follow the `.docx` reader's rules (`fields.rs`):
  code is never text, a nested one joins the outer instruction, `HYPERLINK`
  with an address becomes a link (`engine::Field::as_hyperlink`).
- **Modifiers are applied in their order (issue #1093).** A style that comes
  later in a paragraph's or a run's properties (`sprmPIstd`, `sprmCIstd`, and
  the `Permute` forms of a pasted text) takes the direct formatting in front
  of it away: `ParaProps::take_style`, `CharProps::reset`. What tells of the
  paragraph itself (table depth, tracked changes) stays.
- **Tracked changes (issue #1081, `revisions.rs`)** become the records the
  `.docx` reader makes. `sprmCFRMarkIns` / `sprmCFRMarkDel` on text are
  `Paragraph::revisions` (touching runs of one change are one record), on a
  paragraph's mark `mark_revisions`, on a row's mark the row's. Former
  formatting is what stands in front of a WALL (`sprmCWall`, `sprmPWall`,
  `sprmSWall`), the present one all of it; `sprm…PropRMark` says who and when.
  Without both there is no change. The authors are `SttbfRMark` (pair 51), the
  first is "Unknown". A table's former formatting has no record in the model:
  the new one shows and `LegacyContent::TrackedChanges` counts the table. A
  comment is plain text and takes what was accepted. [MS-DOC] knows no moves.
- **Lists (issue #577).** `LSTF` / `LFO` become an `<w:abstractNum>` / a
  `<w:num>` (`lists.rs`); counting and markers are the engine's. A paragraph's
  own indents win over its level's.
- **Paragraph and section properties land in the model's fields, never in a
  second fold** (issues #626 / #843 / #873): borders of every generation of
  Word (`borders.rs`), shading, tab stops as changes to the style's
  (`props::tab_changes`), automatic and contextual spacing; `dop.rs` has the
  document's switches, `sections.rs` / `sepx.rs` page numbering, line numbers,
  columns and page borders. What the model only reads and transports
  (`ct_ppr::ppr_child_is_read_only`) goes into the grab bag as well, or a save
  drops it.
- **Pictures and text boxes (issues #581 / #578), [MS-ODRAW].** `officeart.rs`
  reads records, properties and pictures and knows nothing of Word; `art.rs`
  adds the PICF of a picture in the line and the `Spa` of a shape beside the
  text. The rectangle of a `Spa` is what the TURNED shape covers once it is
  turned nearer to a quarter (`art::own_box`); what the shape says about its
  place wins over the anchor. A shape's name and
  alternative text go into `doc_pr_xml`, escaped. A picture's border is
  `InlineObject::look` (#1376): the line of its shape, else the four `Brc80` of
  its PICF, whose exact color the shape names (0x039B).
- **Every other shape is an `engine::Drawing` (`drawing.rs`).** What follows
  from its numbers (a preset's name and adjust values, a gradient, a dash, an
  outline computed from formulas) is asked of `format_docx::shapes`, never
  worked out here. As with a `.docx`: ONE text in a shape or a group = a text box
  to type into, several = one object (#940). Text that runs up or down is
  painted; WordArt fills its shape when it stands alone and is plain text in a
  group (#944). Each text is shown once, by the first shape that has it, in a
  plain box where the outline cannot be read (counted, as is one without text).
- **Frames (`frames.rs`)** are the `<w:framePr>` of a `.docx` in the grab bag, a
  drop cap's too. The model's styles know no frame: a paragraph says its style's
  as its own.
- **Form fields (`forms.rs`)** are read from the Data stream into the
  `<w:ffData>` of a `.docx`, and only `engine::form_field` reads that. The runs
  of a box or a list are the object's bytes, their `<w:rPr>` written by
  `format_docx::run_properties_xml`. One whose data is damaged is counted.
- **Protection (`dop.rs`)** becomes `DocumentSettings::protection`, and its
  password goes on ending it (#1328), though nobody here knows it: the file has
  32 bits of it (`lKeyProtDoc`), and that number is what Word hashes for a
  `.docx` (`format_docx::with_old_password`). The bytes of "test" in the tests
  are those a letter to Bugtraq (July 14, 2005) gives for a file of Word 2003;
  no file Word wrote was opened here. The salt is new at every opening, so two
  imports of one file differ there, and the hash takes 100 000 rounds: the fuzz
  generator gives a password to few files.
- **A property of letters without a field in the model** (an effect, a double
  strike: `props::EFFECTS`) goes into the run's grab bag as a `.docx` has it.
  So do the size from which on pairs are kerned (laid out too, #912) and the
  emphasis mark. A style of a `.doc` has them in the bag of its `run` (#1365),
  which only the writer reads; `describe::saved_style` shows a test the element.
- **Nothing trusts a number of the file.** `le.rs`, `plc.rs` and
  `officeart::records` answer `None` past the end, an allocation follows bytes
  that are there, and what one import may cost in characters, paragraphs,
  runs, decoded formatting and pictures is `budget.rs` (issue #655): a new
  structure that can name the same bytes twice spends from it.
- **A test imports, saves and reads again** (`describe::
  assert_survives_a_save`): two trees compared fact by fact, so a value the
  writer drops fails here. A new `DocSpec` field is written only when it is
  set, because the seeds pin the bytes of today's specs.
- **Borrowed code.** Parts of `format-doc` are modified from WordCraft
  (MIT OR Apache-2.0): every such file carries the "Modified from
  WordCraft ... at commit ..." header and a row in `THIRD-PARTY-NOTICES.md`.
  A further borrow adds both; the container stays our bounded
  `format_docx::opc::cfb` reader (no `cfb` crate).
- **Fixtures are built in code.** Unit tests, the fuzz-native open tests
  and the e2e (`ts/e2e/helpers/doc.ts`) build their `.doc` images in
  memory (`format_doc::test_builder`); the only committed `.doc` bytes are
  the fuzz seeds, written by `fuzz/examples/regen-seeds` and pinned by a
  fuzz-crate test. A property code the importer newly reads joins the
  generator's list (`fuzz/src/doc_gen/beside.rs`) and `dictionaries/doc.dict`.
