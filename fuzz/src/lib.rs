//! Structure-aware generators + per-target run functions (D5.5, issue #90).
//!
//! Every `fuzz_targets/*.rs` file is a thin `fuzz_target!` wrapper around
//! one `run_*` function here. Factoring the actual logic into this library
//! crate means `examples/smoke.rs` — a plain, stable-Rust binary with no
//! libFuzzer / nightly dependency — can drive the exact same code with a
//! deterministic PRNG and the committed `corpus/` seeds (binding rule 6:
//! nightly is not installed on this machine, so this is how the generators
//! are proven to work without `cargo +nightly fuzz run`).

pub mod command_gen;
pub mod doc_gen;
pub mod docx_gen;
pub mod html_gen;
pub mod layout_gen;
pub mod metafile_gen;
pub mod package_check;
pub mod snapshot_gen;
pub mod util;

use arbitrary::Unstructured;

/// `docx_reader` (D5.5) — build a schema-shaped WML document inside a
/// minimal OPC package from `data` (never raw bytes fed straight to the
/// parser — see `docx_gen`), then feed the assembled `.docx` bytes to
/// `format_docx::read_docx`. The reader must never panic; returning `Err`
/// on a deliberately-hostile package is the correct, expected outcome.
pub fn run_docx_reader(data: &[u8]) {
    /* Issue #348 — an input that IS a ZIP package (the committed `.docx`
    seeds, a hostile package from `corpus/docx_reader/hostile_*`, a mutation
    of either) is also read as-is, under tight limits so a compression
    bomb seed reaches the typed refusal in milliseconds. */
    if data.starts_with(b"PK\x03\x04") {
        let _ = read_raw_package(data);
    }
    let mut u = Unstructured::new(data);
    let Some(bytes) = docx_gen::build_docx(&mut u) else {
        return;
    };
    if let Ok(archive) = format_docx::read_docx(&bytes) {
        assert_reads_inside_bounds(&archive, "docx_reader");
    }
    /* Issue #503 (residue) - and a second package of nothing but measures at
    Word's edges (border widths, tab-stop lists, margins). */
    if let Some(bytes) = docx_gen::build_measure_docx(&mut Unstructured::new(data))
        && let Ok(archive) = format_docx::read_docx(&bytes)
    {
        assert_reads_inside_bounds(&archive, "docx_reader (measures)");
    }
    /* Issue #191 - and a third one of cropped, turned and mirrored pictures. */
    if let Some(bytes) = docx_gen::build_picture_docx(&mut Unstructured::new(data)) {
        check_framed_pictures(&bytes);
    }
    /* Issue #859 - and one of charts, read and laid out. */
    if let Some(bytes) = docx_gen::build_chart_docx(&mut Unstructured::new(data)) {
        check_charts(&bytes);
    }
}

/// `doc_reader` (issue #567) — the legacy Word 97-2003 `.doc` importer
/// (`format_doc::read_doc`). An input that IS a compound file (a committed
/// `corpus/doc_reader/` seed, a mutation of one) is read as-is; every input
/// is also read as a splice (`doc_gen::spliced`: a valid image from the
/// input's head with the rest overwriting its streams). The importer must
/// never panic; an `Err` is a correct answer to a hostile file. An import
/// must hold the model's rules: Word's bounds, text XML can carry, spans
/// inside their paragraph (table cells included, issue #576), tables of
/// the shape the engine reads (rows, cells, blocks ending in a paragraph,
/// spans inside the grid, no deeper than the `.docx` model nests), and a
/// `.docx` save whose parts carry no forbidden character.
pub fn run_doc_reader(data: &[u8]) {
    if data.starts_with(&format_docx::opc::cfb::CFB_SIGNATURE) {
        check_doc_import(data);
    }
    if let Some(bytes) = doc_gen::spliced(data) {
        check_doc_import(&bytes);
    }
}

/// `html_reader` (issue #1145) — HTML of generated pieces (see `html_gen`),
/// opened as a file and pasted: the readers end, and a table they build has
/// rows with cells, inside the grid a table may have.
/// An input that is markup (a committed seed, a mutation of one) is read as
/// it stands too.
pub fn run_html_reader(data: &[u8]) {
    if data.starts_with(b"<") {
        check_html(&String::from_utf8_lossy(data));
    }
    check_html(&html_gen::gen_html(&mut Unstructured::new(data)));
}

fn check_html(html: &str) {
    let page = engine::html::from_html_document(html);
    let notes = page.notes.iter().flat_map(|note| &note.body);
    for block in page.blocks.iter().chain(notes) {
        check_read_table(block);
    }
    let pasted = engine::html::from_html_blocks(html);
    pasted.iter().for_each(check_read_table);
    if let Some(cells) = engine::copied_cells(&pasted) {
        let doc = engine::DocumentTree::from_text("x");
        let table = engine::BlockPath::top(0);
        let doc = doc.insert_table(table.clone(), 1, 1);
        let _ = doc.paste_cells(&table, (0, 0), cells, None);
    }
}

fn check_read_table(block: &engine::Block) {
    let Some(table) = block.as_table() else {
        return;
    };
    let spans = table.row_spans();
    assert_eq!(spans.len(), table.rows.len());
    assert!(table.grid_width() <= engine::MAX_TABLE_COLS as usize);
    for row in &table.rows {
        assert!(!row.cells.is_empty(), "html_reader: a row without cells");
        for (_, start, span) in row.grid_extents() {
            assert!(
                start + span <= table.grid_width(),
                "html_reader: a cell outside the grid"
            );
        }
        for cell in &row.cells {
            cell.blocks.iter().for_each(check_read_table);
        }
    }
}

/// [`run_doc_reader`]'s invariants over one file `bytes`, opened with the
/// password the generator gives a protected one (issue #582).
pub fn check_doc_import(bytes: &[u8]) {
    let import = match format_doc::read_doc_with_password(bytes, Some(doc_gen::PASSWORD)) {
        Ok(import) => import,
        Err(e) => {
            /* The message is shown verbatim: it must render. */
            let _ = e.to_string();
            return;
        }
    };
    let doc = &import.document;
    if let Some(why) = engine::first_point_field_beyond_bound(doc) {
        panic!("doc_reader: the imported model holds an out-of-bound field: {why}");
    }
    if let Some(why) = engine::first_font_size_beyond_bound(doc) {
        panic!("doc_reader: the imported model holds an out-of-bound font size: {why}");
    }
    assert!(
        doc.paragraph_count() as usize <= format_doc::MAX_PARAGRAPHS.max(1),
        "doc_reader: more paragraphs than the importer's cap"
    );
    /* Issue #575 — the imported style table is one the engine's cascade
    can use: every paragraph's style is in it, at most one style is the
    default, and every `basedOn` / `next` names a style of the table. */
    assert!(
        doc.styles.values().filter(|s| s.is_default).count() <= 1,
        "doc_reader: more than one default paragraph style"
    );
    for s in doc.styles.values() {
        for link in [&s.based_on, &s.next].into_iter().flatten() {
            assert!(
                doc.styles.contains_key(link),
                "doc_reader: a style links to a style the table does not hold"
            );
        }
    }
    assert_doc_table_shapes(doc.blocks.iter(), 0);
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        assert!(
            p.text.chars().all(|c| engine::text_input::is_xml_char(c)
                || [
                    engine::text_input::PAGE_BREAK,
                    engine::text_input::COLUMN_BREAK
                ]
                .contains(&c)),
            "doc_reader: imported text holds a character XML cannot carry"
        );
        assert!(
            !p.text.contains(['\r', '\n']),
            "doc_reader: a paragraph mark leaked into the text"
        );
        let mut prev_end = 0u32;
        for s in &p.spans {
            assert!(
                s.start < s.end
                    && s.start >= prev_end
                    && p.text.is_char_boundary(s.start as usize)
                    && p.text.is_char_boundary(s.end as usize),
                "doc_reader: a style span is not a sorted in-paragraph range"
            );
            prev_end = s.end;
        }
        if let Some(id) = &p.style_id {
            assert!(
                doc.styles.contains_key(id),
                "doc_reader: a paragraph names a style the table does not hold"
            );
        }
    });
    if let Ok(saved) = format_docx::save_docx(doc)
        && let Some((part, offset, ch)) = format_docx::first_forbidden_character(&saved)
    {
        panic!(
            "doc_reader: the .docx save of an import holds U+{:04X} in {part} at {offset}",
            ch as u32
        );
    }
}

/// Issue #576 — every table the `.doc` importer builds: rows, each with
/// cells, each with blocks ending in a paragraph; a grid; every span
/// inside it; nesting no deeper than the `.docx` model's
/// (`MAX_TABLE_NESTING_DEPTH`, the outermost table at 0).
fn assert_doc_table_shapes<'a>(blocks: impl Iterator<Item = &'a engine::Block>, depth: u32) {
    for block in blocks {
        let engine::Block::Table(t) = block else {
            continue;
        };
        assert!(
            depth < format_docx::parts::table::MAX_TABLE_NESTING_DEPTH,
            "doc_reader: a table nested past the model's depth"
        );
        assert!(
            !t.rows.is_empty() && !t.grid.is_empty(),
            "doc_reader: a table without rows or grid"
        );
        for row in &t.rows {
            assert!(!row.cells.is_empty(), "doc_reader: a row without cells");
            assert!(
                row.grid_columns() <= t.grid.len(),
                "doc_reader: a row reaches past the grid"
            );
            for cell in &row.cells {
                assert!(
                    cell.props.grid_span >= 1 && usize::from(cell.props.grid_span) <= t.grid.len(),
                    "doc_reader: a cell span outside the grid"
                );
                assert!(
                    matches!(cell.blocks.last(), Some(engine::Block::Paragraph(_))),
                    "doc_reader: a cell that does not end in a paragraph"
                );
                assert_doc_table_shapes(cell.blocks.iter(), depth + 1);
            }
        }
    }
}

/// Issue #503 - whatever a file spelled, the model the reader built holds
/// Word's bounds (point fields, border widths, tab-stop lists).
fn assert_reads_inside_bounds(archive: &format_docx::DocxArchive, target: &str) {
    if let Some(why) = engine::first_point_field_beyond_bound(&archive.document) {
        panic!("{target}: the read model holds an out-of-bound field: {why}");
    }
}

/// Issue #348 — the resource bounds the fuzz targets read raw packages
/// under: the stock XML shape caps, byte budgets small enough that a bomb
/// is refused without inflating megabytes per iteration.
pub const FUZZ_PACKAGE_LIMITS: format_docx::PackageLimits = format_docx::PackageLimits {
    max_part_bytes: 4 * 1024 * 1024,
    max_total_bytes: 8 * 1024 * 1024,
    ..format_docx::PackageLimits::DEFAULT
};

/// Issue #348 — `data` read directly as a `.docx` package under
/// [`FUZZ_PACKAGE_LIMITS`].
pub fn read_raw_package(data: &[u8]) -> Result<format_docx::DocxArchive, format_docx::DocxError> {
    format_docx::read_docx_with_limits(
        data,
        engine::DefaultPageSize::A4,
        true,
        &FUZZ_PACKAGE_LIMITS,
    )
}

/// Issue #859 - what [`docx_gen::build_chart_docx`] is for: a chart is held to
/// the model's bounds whatever its part says, the document lays out (every
/// chart is drawn, or named in its frame), and a save without an edit returns
/// every part byte for byte. Answers the kind the chart was read as.
pub fn check_charts(bytes: &[u8]) -> String {
    use engine::chart::{MAX_CHART_POINTS, MAX_CHART_SERIES};
    let archive = format_docx::read_docx(bytes).expect("a chart package reads");
    let doc = &archive.document;
    let same = format_docx::write_docx(&archive, doc).expect("a chart package saves");
    assert!(
        document_xml_of(&same) == document_xml_of(bytes),
        "docx_reader (charts): a zero-edit save changed document.xml"
    );
    let charts = doc.charts.as_deref().expect("the document names a chart");
    let mut kind = String::new();
    for spec in charts.values() {
        assert!(spec.series().count() <= MAX_CHART_SERIES);
        for s in spec.series() {
            for n in [s.values.len(), s.xs.len(), s.categories.len()] {
                assert!(n <= MAX_CHART_POINTS, "{n} points");
            }
        }
        kind = spec.kind_label().to_string();
    }
    check_chart_edits(doc);
    let mut engine = engine_wasm::Engine::new_headless(doc.clone());
    engine.ensure_layout_for_fuzzing().expect("lays out");
    assert!(engine.layout_page_count_for_fuzzing() <= 6);
    kind
}

/// Issue #947 - every chart whose numbers can be changed takes a row and other
/// numbers, and the saved file says them.
fn check_chart_edits(doc: &engine::DocumentTree) {
    use format_docx::chart_edit::{chart_of, with_chart};
    for name in doc.charts.iter().flat_map(|c| c.keys()) {
        let Some(now) = chart_of(doc, name) else {
            continue;
        };
        let mut wanted = now.data;
        wanted.categories.push("More & <more>".into());
        for (i, s) in wanted.series.iter_mut().enumerate() {
            s.values[0] = Some(i as f64 - 0.5);
            s.values.push(Some(1e-9));
        }
        wanted.labels = !wanted.labels;
        let new = match with_chart(doc, name, &wanted) {
            Ok(new) => new.expect("another chart"),
            Err(_) => continue,
        };
        let saved = format_docx::save_docx(&new).expect("saves");
        let read = format_docx::read_docx(&saved).expect("reads").document;
        let part = read.charts.iter().flat_map(|c| c.keys()).next();
        let after = part
            .and_then(|part| chart_of(&read, part))
            .expect("a chart");
        assert_eq!(after.data.categories, wanted.categories);
        let numbers = |s: &format_docx::chart_edit::SeriesData| s.values.clone();
        let of = |d: &format_docx::chart_edit::ChartData| -> Vec<_> {
            d.series.iter().map(numbers).collect()
        };
        assert_eq!(of(&after.data), of(&wanted));
    }
}

/// Issue #191 - what [`docx_gen::build_picture_docx`] is for: the framing the
/// reader takes from a picture is inside its bounds, a save without an edit
/// returns the part byte for byte, and after a resize (and, for a floating
/// one, a drag) of every picture the saved file holds the new numbers with
/// the crop, the rotation and the mirror it had. Answers `(pictures, how many
/// of them kept the markup the model does not hold)`, for the sweep test.
pub fn check_framed_pictures(bytes: &[u8]) -> (usize, usize) {
    let archive = format_docx::read_docx(bytes).expect("a picture package reads");
    let doc = &archive.document;
    if let Some(why) = engine::first_image_beyond_bound(doc) {
        panic!("docx_reader (pictures): the read model holds {why}");
    }
    let same = format_docx::write_docx(&archive, doc).expect("a picture package saves");
    assert!(
        document_xml_of(&same) == document_xml_of(bytes),
        "docx_reader (pictures): a zero-edit save changed document.xml"
    );
    let pictures = |doc: &engine::DocumentTree| {
        let mut out = Vec::new();
        for (i, block) in doc.blocks.iter().enumerate() {
            let engine::Block::Paragraph(p) = block else {
                continue;
            };
            for io in &p.inline_objects {
                let engine::InlineKind::Image {
                    width_emu,
                    height_emu,
                    framing,
                    ..
                } = io.kind
                else {
                    continue;
                };
                let offsets = io
                    .anchor
                    .as_deref()
                    .map(|a| (a.simple_pos, a.position_h.offset, a.position_v.offset));
                let at = (engine::BlockPath::top(i as u32), io.at);
                out.push((at, (width_emu, height_emu), framing, offsets));
            }
        }
        out
    };
    let mut edited = doc.clone();
    for ((path, at), (w, h), _, offsets) in pictures(doc) {
        edited = edited.resize_inline_image_at(&path, at, w / 2 + 1, h / 3 + 1);
        if offsets.is_some() {
            edited = edited.move_floating_image_at(&path, at, -12_700, 25_400);
        }
    }
    let want = pictures(&edited);
    let saved = format_docx::write_docx(&archive, &edited).expect("an edited package saves");
    let back = format_docx::read_docx(&saved).expect("an edited package reads");
    assert_eq!(
        pictures(&back.document),
        want,
        "docx_reader (pictures): a resized or dragged picture came back changed"
    );
    let kept = String::from_utf8_lossy(&document_xml_of(&saved))
        .matches(docx_gen::PICTURE_ALT)
        .count();
    (want.len(), kept)
}

/// `docx_roundtrip` (D5.5, new target) — read -> write -> read must be
/// stable, never panic, and (issue #358) preserve the document's text. Runs the cycle twice: the writer's own
/// passthrough-vs-resynthesize split (`DocxArchive.other_entries` verbatim,
/// `word/document.xml` freshly serialized) means a bug that only manifests
/// on the SECOND save (e.g. a `dirty` flag that doesn't reset) would slip
/// past a single read/write/read.
pub fn run_docx_roundtrip(data: &[u8]) {
    /* Issue #468 — a committed `.docx` seed (the well-formedness seeds of
    `corpus/docx_reader/wf_*`, a mutation of one) is also taken as the
    package itself, so the read => write => read invariants run over the
    exact malformed shapes, not only over what the generator can spell. */
    if data.starts_with(b"PK\x03\x04") {
        check_roundtrip(data);
    }
    let mut u = Unstructured::new(data);
    let Some(bytes) = docx_gen::build_docx(&mut u) else {
        return;
    };
    check_roundtrip(&bytes);
}

/// [`run_docx_roundtrip`]'s invariants over one package `bytes`.
pub fn check_roundtrip(bytes: &[u8]) {
    let Ok(archive_a) = format_docx::read_docx(bytes) else {
        return;
    };
    let doc_a = archive_a.document.clone();
    let Ok(written_a) = format_docx::write_docx(&archive_a, &doc_a) else {
        // A parseable archive that the writer can't re-serialize is a real
        // bug, but `write_docx` returning `Err` (not panicking) is the
        // contract — nothing further to exercise on this input.
        return;
    };
    let archive_b = match format_docx::read_docx(&written_a) {
        Ok(a) => a,
        Err(e) => {
            if trace_enabled() {
                eprintln!(
                    "[docx_roundtrip] re-read refused: {e}\n  source document.xml: {}\n  saved document.xml: {}",
                    String::from_utf8_lossy(&document_xml_of(bytes)),
                    String::from_utf8_lossy(&document_xml_of(&written_a)),
                );
            }
            panic!(
                "docx_roundtrip: read_docx parsed the ORIGINAL package but \
                 rejected write_docx's own output — the writer produced an \
                 archive its own reader can't parse back"
            );
        }
    };
    /* Issue #434 — the writer's output is well-formed: the reader repairs
    a malformed source up front (`MalformedPart { repaired: true }`), so
    the re-read must need no repair. Only a part the FIRST read already
    found beyond repair (and kept as it was) may be reported again. */
    if let Some(part) = needless_repair(&archive_a.warnings, &archive_b.warnings) {
        if trace_enabled() {
            eprintln!(
                "[docx_roundtrip] the save needed a repair ({part}):\n  warnings: {:?}\n  saved document.xml: {}",
                archive_b.warnings,
                String::from_utf8_lossy(&document_xml_of(&written_a)),
            );
        }
        panic!("docx_roundtrip: write_docx produced a part that is not well-formed");
    }
    /* Issue #358 — read => write => read preserves the text (every
    generated and spliced package that parsed at all). No exception any
    more (issue #435): a prefix no `xmlns:` declares (the generator's root
    omits the drawing / mc bindings one time in eight) is bound on the
    root by the reader's up-front repair, so the first read already sees
    what the writer's save makes every later read see. */
    if trace_enabled() && doc_a.to_plain_text() != archive_b.document.to_plain_text() {
        eprintln!(
            "[docx_roundtrip] text drift:\n  before: {:?}\n  after:  {:?}\n  source document.xml: {}\n  saved document.xml: {}",
            doc_a.to_plain_text(),
            archive_b.document.to_plain_text(),
            String::from_utf8_lossy(&document_xml_of(bytes)),
            String::from_utf8_lossy(&document_xml_of(&written_a)),
        );
    }
    assert!(
        doc_a.to_plain_text() == archive_b.document.to_plain_text(),
        "docx_roundtrip: a zero-edit save changed the document text"
    );
    check_inserted_picture(&archive_a);
    let doc_b = archive_b.document.clone();
    let Ok(written_b) = format_docx::write_docx(&archive_b, &doc_b) else {
        panic!("docx_roundtrip: second write_docx failed after a successful first round-trip");
    };
    let _ = format_docx::read_docx(&written_b);
}

/// Issue #434 — the first part the re-read of a save reports as malformed
/// (`DocxWarning::MalformedPart`) that the first read did not already find
/// beyond repair: a part the writer produced not well-formed.
fn needless_repair(
    first: &[format_docx::DocxWarning],
    second: &[format_docx::DocxWarning],
) -> Option<String> {
    use format_docx::DocxWarning::MalformedPart;
    second.iter().find_map(|w| match w {
        MalformedPart { part, .. }
            if !first.iter().any(
                |f| matches!(f, MalformedPart { part: p, repaired: false, .. } if p == part),
            ) =>
        {
            Some(part.clone())
        }
        _ => None,
    })
}

/// `word/document.xml` of a package (empty when unreadable) — trace output.
fn document_xml_of(docx: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(docx)) else {
        return Vec::new();
    };
    let Ok(mut f) = z.by_name("word/document.xml") else {
        return Vec::new();
    };
    let mut v = Vec::new();
    let _ = f.read_to_end(&mut v);
    v
}

/// Cap on how many commands one fuzz input drives — bounds wall-clock per
/// run regardless of how much entropy `data` happens to carry.
const MAX_COMMAND_SEQUENCE: usize = 64;

/// `rpc_command` (D5.5, scaled up) — a structure-aware sequence of
/// `Command`s (insert/delete/format/table/section/story ops, per issue #90
/// scope) against a seeded document, driven end to end through the real
/// `Engine::apply` dispatcher (via `Engine::apply_sync`, the native-fuzzing
/// entry point — see `crates/engine-wasm`'s `fuzz-native` feature) including
/// the auto-repaint -> layout pipeline, then the native glyph rasterizer.
/// Invariants asserted after every command: no panic (the fuzz harness
/// itself), the undo stack never exceeds its 100-snapshot bound, the
/// live selection always resolves inside the current document,
/// (issue #341) a command answered with `Event::Error` changed nothing
/// (`Engine::state_fingerprint_for_fuzzing`), and (issue #471) a table
/// command never leaves a row whose spans do not sum to the grid width
/// (`keeps_tables_square`).
pub fn run_rpc_command(data: &[u8]) {
    let mut u = Unstructured::new(data);
    let seed_text = command_gen::gen_seed_text(&mut u);
    let mut engine = engine_wasm::Engine::new_headless(engine::DocumentTree::from_text(&seed_text));
    let commands = command_gen::gen_command_sequence(&mut u, MAX_COMMAND_SEQUENCE);
    let trace = trace_enabled();
    /* Issue #107 - what a session makes from its own text is saved as a
    package Word takes. Of a file somebody else made the faults are kept. */
    let mut own = true;
    let mut marks_held = engine.check_object_marks_for_fuzzing().is_ok();
    for (step, cmd) in commands.into_iter().enumerate() {
        own &= !brings_a_document(&cmd);
        if trace {
            eprintln!(
                "[rpc_command] step {step}: {}",
                format!("{cmd:?}").chars().take(300).collect::<String>()
            );
        }
        /* Kept only for the failure message: the variant name (not the
        payload, which would defeat the smoke driver's per-message
        dedup) tells triage WHICH command broke an invariant. Formatted
        lazily — `assert!`'s message arguments run only on failure. */
        let keep = cmd.clone();
        /* Issue #407 — a command carrying a NaN / ±inf number anywhere
        must be refused by the dispatcher's finite() guard. */
        let non_finite = cmd.first_non_finite();
        /* Issue #341 — "error => no mutation": the document, selection,
        active story and undo depth before the command. */
        let before = engine.state_fingerprint_for_fuzzing();
        /* Issues #471 / #634 / #635 - table shape defects (rows whose
        spans miss the grid width, orphan vMerge continuations, cell-less
        rows, row-less tables), before. Only measured for a command that
        is meant to keep tables square. */
        let defects_before =
            keeps_tables_square(&keep).then(|| engine.table_shape_defects_for_fuzzing());
        let started = trace.then(std::time::Instant::now);
        let evt = engine.apply_sync(cmd);
        if let Some(t) = started {
            eprintln!(
                "[rpc_command]   -> {} in {} ms",
                format!("{evt:?}").chars().take(80).collect::<String>(),
                t.elapsed().as_millis()
            );
        }
        if let Some(bad) = &non_finite {
            assert!(
                matches!(
                    &evt,
                    bridge::Event::Error {
                        kind: Some(bridge::ErrorKind::InvalidArgument),
                        ..
                    }
                ),
                "{} carried a non-finite {} but was not refused: {}",
                variant_name(&keep),
                bad.field,
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
        /* Issue #469 — every error reply to a dispatched command names
        that command by its wire name (stamped by `Engine::apply`). */
        if let bridge::Event::Error {
            command, message, ..
        } = &evt
        {
            assert_eq!(
                command.as_deref(),
                Some(keep.kind().wire_name().as_str()),
                "{} answered Event::Error without its wire name: {message}",
                variant_name(&keep)
            );
        }
        if let bridge::Event::Error { message, .. } = &evt
            && !is_post_commit_report_error(message)
        {
            let after = engine.state_fingerprint_for_fuzzing();
            let changed: Vec<&str> = engine_wasm::Engine::FINGERPRINT_PARTS
                .iter()
                .zip(before.iter().zip(after.iter()))
                .filter(|(_, (b, a))| b != a)
                .map(|(n, _)| *n)
                .collect();
            assert!(
                changed.is_empty(),
                "{} answered Event::Error but changed: {} [{}]",
                variant_name(&keep),
                changed.join(", "),
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
        /* Issue #467 — a saved package never holds a character XML 1.0
        forbids, whatever string a command brought in. */
        if let bridge::Event::DocumentSaved { bytes, .. } = &evt {
            assert_no_forbidden_character(bytes, &variant_name(&keep));
        }
        /* Issue #471 - a table command (merge included: a rectangle that
        only partly covers a merged region is refused, one that encloses
        regions absorbs them) leaves every row's span sum equal to the
        grid width. Issues #634 / #635 - and it never orphans a vertical
        merge's continuations (a row insert inside a run extends it, a
        deleted restart row hands the merge down) or leaves a row without
        a cell / a table without a row (the last one takes the table). A
        count, not a flag, so a defect an opened `.docx` carries is not
        blamed on the command. */
        if let Some(defects_before) = defects_before {
            let defects_after = engine.table_shape_defects_for_fuzzing();
            assert!(
                defects_after <= defects_before,
                "{} left {defects_after} table shape defect(s) (ragged rows, orphan \
                 continuations, empty rows / tables; was {defects_before}): {}",
                variant_name(&keep),
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
        assert!(
            engine.undo_depth() <= 100,
            "undo depth exceeded its 100-snapshot bound after {}",
            variant_name(&keep)
        );
        // Issue #117 — `SetSelection` / `ExtendSelection` used to store the
        // wire range verbatim (the #90 finding that made this a known
        // fail); every selection path now clamps through the engine's
        // `clamp_pos`, and the check is story-aware, so this must hold
        // after EVERY command. A fail here is a real regression.
        assert!(
            engine.selection_is_valid(),
            "live selection escaped the document bounds after {}",
            variant_name(&keep)
        );
        /* Issue #619 - every object mark in the text has its object, and the
        other way round, whichever door the text came through. A restored
        snapshot is not text from a door: it is taken as it is. */
        let marks = engine.check_object_marks_for_fuzzing();
        if matches!(keep, bridge::Command::Recover { .. }) {
            marks_held = marks.is_ok();
        } else if marks_held && let Err(why) = marks {
            panic!(
                "{} left an object mark without its object: {why}",
                variant_name(&keep)
            );
        }
        /* Issue #459 - a command that authors or moves a picture never
        leaves one past Word's 22 in (model extent / offset and laid-out
        image rect). */
        if touches_images(&keep)
            && let Err(why) = engine.check_image_bounds_for_fuzzing()
        {
            panic!(
                "{} left a picture past the 22 in bound: {why} [{}]",
                variant_name(&keep),
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
        /* Issue #501 - and a command that sets a size (or brings text in
        with its own) never leaves a run / mark outside Word's 1..=1638 pt. */
        if touches_font_sizes(&keep)
            && let Err(why) = engine.check_font_sizes_for_fuzzing()
        {
            panic!(
                "{} left a font size past Word's 1..=1638 pt: {why} [{}]",
                variant_name(&keep),
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
        /* Issue #503 - and a command that sets a page / paragraph point
        field (or brings a document in) never leaves one outside Word's
        22 in, nor margins that swallow a page. */
        if touches_point_fields(&keep)
            && let Err(why) = engine.check_point_fields_for_fuzzing()
        {
            panic!(
                "{} left a point field past Word's limits: {why} [{}]",
                variant_name(&keep),
                format!("{evt:?}").chars().take(160).collect::<String>()
            );
        }
    }
    /* Issue #445 — the sequence may have given the document a password: what
    is looked at below is the package, not the encrypted file around it. */
    engine.apply_sync(bridge::Command::SetDocumentPassword {
        password: None,
        withheld: false,
    });
    /* Issue #467 — and whatever the sequence left, saving it yields no
    forbidden character (a typed refusal is a different invariant's). */
    if let bridge::Event::DocumentSaved { bytes, .. } = engine.apply_sync(bridge::Command::SaveDocx)
    {
        assert_no_forbidden_character(&bytes, "SaveDocx after the sequence");
        if own {
            let faults = package_check::package_faults(&bytes);
            let new = |f: &&String| !STILL_OPEN.iter().any(|known| f.contains(known));
            if let Some(fault) = faults.iter().find(new) {
                panic!("the saved package is not one Word takes: {fault}");
            }
        }
    }
    // Layout + the native (browser-free) rasterizer, exercised end to end
    // over whatever the command sequence left the document as.
    if engine.ensure_layout_for_fuzzing().is_ok() {
        let _ = engine.rasterize_last_layout_for_fuzzing();
        /* Issue #459 - and the laid-out document of the whole sequence
        holds no picture past the bound. */
        if let Err(why) = engine.check_image_bounds_for_fuzzing() {
            panic!("the sequence left a picture past the 22 in bound: {why}");
        }
    }
}

/// Issue #503 - the commands that can put a page size, margin, column
/// gutter, indent, spacing, line height, tab stop (or, residue, a border
/// stroke width / a tab-stop list longer than 64) into the model (the
/// ones `check_point_fields_for_fuzzing` is run after): the direct setters,
/// a style edit, the doors that bring a whole document in (the `.docx`
/// reader clamps per attribute and repairs margins that swallow the page;
/// HTML paste reads none of these properties) and the commands that copy
/// or reshape a section.
fn touches_point_fields(cmd: &bridge::Command) -> bool {
    use bridge::Command as C;
    matches!(
        cmd,
        C::SetPageMargins { .. }
            | C::SetPageOrientation { .. }
            | C::SetColumns { .. }
            | C::SetSectionDirection { .. }
            | C::SetPageBorders { .. }
            | C::SetLineNumbering { .. }
            | C::SetDropCap { .. }
            | C::SetPageSetup { .. }
            | C::SetParagraphIndent { .. }
            | C::SetLineSpacing { .. }
            | C::SetParagraphSpacing { .. }
            | C::SetParagraphProperties { .. }
            | C::SetTabStops { .. }
            | C::SetCellBorders { .. }
            | C::SetTableProperties { .. }
            | C::DistributeTable { .. }
            | C::AutoFitTable { .. }
            | C::MoveTableLine { .. }
            | C::SetParagraphBorders { .. }
            | C::ModifyStyle { .. }
            | C::InsertSectionBreak { .. }
            | C::PasteHtml { .. }
            | C::LoadDocx { .. }
            | C::OpenDocument { .. }
    )
}

/// Faults of a saved package the tracker has: the picture of a deleted note
/// (issue #1117).
const STILL_OPEN: [&str; 1] = ["nothing refers to word/media/"];

/// The commands that put another document in the place of the session's own.
fn brings_a_document(cmd: &bridge::Command) -> bool {
    use bridge::Command as C;
    matches!(
        cmd,
        C::OpenDocument { .. } | C::LoadDocx { .. } | C::Recover { .. }
    )
}

/// Issue #501 - the commands that can put a font size on a run or a mark
/// (the ones `check_font_sizes_for_fuzzing` is run after).
fn touches_font_sizes(cmd: &bridge::Command) -> bool {
    use bridge::Command as C;
    matches!(
        cmd,
        C::ApplyFormatting { .. }
            | C::ApplyFormattingPatches { .. }
            | C::ApplyCharacterStyle { .. }
            | C::ModifyStyle { .. }
            | C::PasteHtml { .. }
            | C::LoadDocx { .. }
            | C::OpenDocument { .. }
    )
}

/// Issue #459 - the commands that author, resize, move or re-wrap a
/// picture (the ones `check_image_bounds_for_fuzzing` is run after).
fn touches_images(cmd: &bridge::Command) -> bool {
    use bridge::Command as C;
    matches!(
        cmd,
        C::InsertImage { .. }
            | C::ResizeImage { .. }
            | C::MoveImage { .. }
            | C::SetImageWrap { .. }
            | C::SetImageFraming { .. }
            | C::SetImageAltText { .. }
            | C::ReplacePicture { .. }
            | C::SetShapeLook { .. }
            | C::InsertShape { .. }
            | C::SetChart { .. }
            | C::InsertChart { .. }
            | C::PasteHtml { .. }
    )
}

/// Issue #467 — a `.docx` the engine handed back (`Event::DocumentSaved`)
/// must hold no character XML 1.0 cannot carry in any XML part. Bytes that
/// are not a zip (an HTML / plain-text save) are not packages and pass.
fn assert_no_forbidden_character(bytes: &[u8], after: &str) {
    if let Some((part, offset, ch)) = format_docx::first_forbidden_character(bytes) {
        panic!(
            "{after}: the saved package holds U+{:04X} at char {offset} of {part}",
            ch as u32
        );
    }
}

/// Issue #471 - the table commands that must keep every row's span sum
/// equal to the grid width. Issue #484 - every one of them, `DeleteColumn`
/// included: the column commands address GRID columns and narrow / widen a
/// merged cell instead of deleting or skipping it by its cell index.
fn keeps_tables_square(cmd: &bridge::Command) -> bool {
    use bridge::Command as C;
    matches!(
        cmd,
        C::MergeCells { .. }
            | C::SplitCell { .. }
            | C::SplitCells { .. }
            | C::InsertRow { .. }
            | C::DeleteRow { .. }
            | C::InsertColumn { .. }
            | C::DeleteColumn { .. }
            | C::InsertTable { .. }
            | C::InsertTableAtCaret { .. }
            | C::DeleteTable { .. }
            | C::DeleteTableSelection { .. }
            | C::SetCellShading { .. }
            | C::SetCellBorders { .. }
            | C::SetTableProperties { .. }
            | C::ApplyTableStyle { .. }
            | C::DistributeTable { .. }
            | C::AutoFitTable { .. }
            | C::MoveTableLine { .. }
            | C::SortTable { .. }
    )
}

/// Issue #422 — `ENGINE_FUZZ_TRACE=1` prints every generated command
/// before it runs (`run_rpc_command`), so a slow or memory-hungry input
/// found by `examples/smoke.rs --log-inputs` can be pinned to one command.
fn trace_enabled() -> bool {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("ENGINE_FUZZ_TRACE").is_some_and(|v| v != "0"))
}

/// Issue #341 — the one documented exception to "`Event::Error` => no
/// mutation". Some commands COMMIT their edit (or move the selection, which
/// is the whole command) and only then build the reply: the selection
/// geometry (`selection_changed`) or the auto-repaint. On a headless engine
/// that has not had its first `RenderPage` there is no selection, layout
/// config or font yet, so that reply step answers an `Event::Error` for an
/// edit that already landed (the `LoadDocx` doc comment states the same
/// contract: "the document itself is loaded"). The shell never reaches this
/// state — it paints before it edits — so these messages are reply-stage
/// degradations, not lost atomicity. Anything else answering `Error` must
/// have left the document, selection, story, name and undo depth alone.
fn is_post_commit_report_error(message: &str) -> bool {
    message.starts_with("selection_changed: no active selection")
        || message.starts_with("build_pages: no layout config cached")
        || (message.starts_with("font `") && message.ends_with("not loaded"))
}

/// Commands a post-restore "one apply round" drives.
const MAX_RESTORE_ROUND: usize = 4;

/// Restore `snapshot` (+ detached `package`) into a fresh engine and prove
/// the result is usable: `Ok` or a typed error, never a panic; on `Ok`
/// the engine invariants hold, one `apply` round (commands from `tail`)
/// keeps them, and the same bytes sent through `Command::Recover` answer
/// `Event::Recovered`. Returns the first restore's outcome.
fn restore_and_check(
    snapshot: &[u8],
    package: Option<&[u8]>,
    tail: &[u8],
) -> Result<(u8, bool), String> {
    let fresh = || engine_wasm::Engine::new_headless(engine::DocumentTree::from_text("fresh"));
    let commands = |tail: &[u8]| {
        command_gen::gen_command_sequence(&mut Unstructured::new(tail), MAX_RESTORE_ROUND)
    };
    let mut engine = fresh();
    let outcome = engine.restore_for_fuzzing(snapshot, package);
    if outcome.is_ok() {
        if let Err(why) = engine.check_invariants_for_fuzzing() {
            panic!("snapshot_decode: right after a successful restore: {why}");
        }
        /* Issue #503 - a snapshot is a door like any other: whatever its
        bytes carried, the restored model holds Word's size / point bounds
        (`DocumentTree::repair_bounds`), so layout never sees a hostile
        value. (Used to be exempt: "a hostile snapshot may restore to
        anything".) */
        if let Err(why) = engine.check_font_sizes_for_fuzzing() {
            panic!("snapshot_decode: right after a successful restore: {why}");
        }
        if let Err(why) = engine.check_point_fields_for_fuzzing() {
            panic!("snapshot_decode: right after a successful restore: {why}");
        }
        /* Issue #679 - the drawing measures too (`repair_bounds`). */
        if let Err(why) = engine.check_image_bounds_for_fuzzing() {
            panic!("snapshot_decode: right after a successful restore: {why}");
        }
        /* Issue #687 (item 3) - and every undo-window entry, not only the
        current document: an Undo installs one only the restore repaired. */
        if let Err(why) = engine.check_history_for_fuzzing() {
            panic!("snapshot_decode: right after a successful restore: {why}");
        }
        /* Issue #686 - the restored document copies: the clipboard
        serializer slices the text by every span / object offset (a span
        past its text used to trap here, and recovery restored it again). */
        let _ = engine.apply_sync(bridge::Command::SelectAll);
        let copied = engine.apply_sync(bridge::Command::GetSelectionAsClipboard {
            include_docx: Some(true),
        });
        assert!(
            matches!(
                copied,
                bridge::Event::ClipboardPayload { .. } | bridge::Event::Error { .. }
            ),
            "snapshot_decode: copying the restored document answered {}",
            format!("{copied:?}").chars().take(160).collect::<String>()
        );
        for cmd in commands(tail) {
            let name = variant_name(&cmd);
            let _ = engine.apply_sync(cmd);
            if let Err(why) = engine.check_invariants_for_fuzzing() {
                panic!("snapshot_decode: after restore then {name}: {why}");
            }
            if let Err(why) = engine.check_font_sizes_for_fuzzing() {
                panic!("snapshot_decode: after restore then {name}: {why}");
            }
        }
        if engine.ensure_layout_for_fuzzing().is_ok() {
            let _ = engine.rasterize_last_layout_for_fuzzing();
        }
    }
    // The production entry: Recover = restore + replayed tail.
    let mut recovering = fresh();
    let evt = recovering.apply_sync(bridge::Command::Recover {
        snapshot: snapshot.to_vec(),
        log_tail: commands(tail),
        renderer_downgrade: None,
        package: package.map(<[u8]>::to_vec),
    });
    assert!(
        matches!(evt, bridge::Event::Recovered { .. }),
        "Command::Recover must answer Event::Recovered for any snapshot bytes"
    );
    if let Err(why) = recovering.check_invariants_for_fuzzing() {
        panic!("snapshot_decode: after Command::Recover: {why}");
    }
    /* Issue #503 - and Recover = restore + the replayed tail, which runs
    through the same argument guards as a live command. */
    if let Err(why) = recovering.check_font_sizes_for_fuzzing() {
        panic!("snapshot_decode: after Command::Recover: {why}");
    }
    if let Err(why) = recovering.check_point_fields_for_fuzzing() {
        panic!("snapshot_decode: after Command::Recover: {why}");
    }
    if let Err(why) = recovering.check_image_bounds_for_fuzzing() {
        panic!("snapshot_decode: after Command::Recover: {why}");
    }
    outcome
}

/// `snapshot_decode` (issue #341) — `engine::snapshot` envelopes, valid
/// and mutated, through `Engine::restore` / `Command::Recover`.
///
/// Three input shapes: a committed seed container
/// (`snapshot_gen::SEED_MAGIC`: snapshot + detached package), a raw
/// `NGES` envelope (libFuzzer's own byte mutations of one), or — the
/// structure-aware path — arbitrary bytes that build a session, snapshot it
/// with the engine, and mutate the MessagePack tree
/// (`snapshot_gen::mutate_snapshot`). An unmutated snapshot must restore.
pub fn run_snapshot_decode(data: &[u8]) {
    let tail = &data[data.len().saturating_sub(64)..];
    if let Some((snapshot, package)) = snapshot_gen::parse_seed(data) {
        let _ = restore_and_check(snapshot, package, tail);
        return;
    }
    if data.starts_with(b"NGES") {
        let _ = restore_and_check(data, None, tail);
        return;
    }
    let mut u = Unstructured::new(data);
    if u.is_empty() {
        return;
    }
    let mut session = snapshot_gen::base_engine(&mut u);
    let detach = u.ratio(1, 2).unwrap_or(false);
    let Some((bytes, _, package)) = snapshot_gen::capture(&mut session, detach) else {
        return;
    };
    let mutate = u.ratio(5, 6).unwrap_or(true);
    let snapshot = if mutate {
        snapshot_gen::mutate_snapshot(&mut u, &bytes, package.as_deref())
    } else {
        bytes
    };
    // The detached package itself: intact, absent, or one byte off.
    let mut package = package;
    let mut tampered = false;
    match u.int_in_range(0u8..=7).unwrap_or(0) {
        0 => {
            tampered = package.is_some();
            package = None;
        }
        1 => {
            if let Some(p) = package.as_mut()
                && !p.is_empty()
            {
                let i = u.choose_index(p.len()).unwrap_or(0);
                p[i] ^= 0x55;
                tampered = true;
            }
        }
        _ => {}
    }
    let tail = u.take_rest();
    let outcome = restore_and_check(&snapshot, package.as_deref(), tail);
    if !mutate {
        let (_, package_lost) = outcome
            .unwrap_or_else(|e| panic!("an unmutated engine snapshot failed to restore: {e}"));
        assert!(
            tampered || !package_lost,
            "an unmutated snapshot with its intact package reported the package lost"
        );
    }
}

/// The `Command` variant's name (`InsertTable`, `SetSelection`, …) — the
/// leading identifier of its `Debug` rendering.
fn variant_name(cmd: &bridge::Command) -> String {
    let dbg = format!("{cmd:?}");
    dbg.split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or("?")
        .to_string()
}

/// Page-count bound standing in for a wall-clock watchdog — see the doc
/// comment on `Engine::layout_page_count_for_fuzzing` for why an in-process
/// thread-based watchdog was not used. A bounded random paragraph/table
/// tree laid out on A4 should never legitimately need this many pages;
/// blowing past it means the paginator is not making forward progress.
const MAX_PAGES: usize = 2000;

/// `layout_paginate` (D5.5, new target) — random paragraph/table/section
/// trees straight into the paginator (`Engine::ensure_layout_for_fuzzing`,
/// which calls `build_pages` -> `Paginator` -> `layout_paragraph` exactly
/// like a real `RenderPage` would), independent of the `Command`-sequence
/// surface `rpc_command` covers. Bypasses OOXML entirely — this is about
/// the layout engine's robustness against extreme/malformed structural
/// trees (zero-size cells, mismatched grid/row column counts, degenerate
/// page geometry), not about `.docx` parsing or the RPC surface.
///
/// Issue #318 — a [`layout_gen::NESTING_MAGIC`]-prefixed input is a tower
/// of nested tables up to [`layout_gen::MAX_FUZZ_NESTING`] deep instead
/// (`corpus/layout_paginate/seed_nested_200`): the cost of nested-table
/// layout used to grow like `F(2·depth)`, so a deep tower hung the target
/// (libFuzzer `-timeout`) instead of degrading with `NestingCapped`.
pub fn run_layout_paginate(data: &[u8]) {
    let doc = layout_gen::gen_layout_document(data);
    let mut engine = engine_wasm::Engine::new_headless(doc);
    if engine.ensure_layout_for_fuzzing().is_err() {
        // A missing font / layout config is an engine setup error, not a
        // paginator bug — `new_headless` always seeds both, so in practice
        // this arm is unreached, but treat it as a clean bail-out rather
        // than asserting (no layout ran, so there is nothing to bound).
        return;
    }
    assert!(
        engine.layout_page_count_for_fuzzing() <= MAX_PAGES,
        "paginator emitted more than {MAX_PAGES} pages for a bounded random \
         input — treat as a non-terminating / runaway layout bug"
    );
    let _ = engine.rasterize_last_layout_for_fuzzing();
}

/// `format_pdf_image_decode` (D5.5, issue #227) — feed raw bytes STRAIGHT
/// to `format_pdf::prepare_image` for every enabled decoder (PNG/JPEG/
/// GIF/WebP/BMP/TIFF; `format_pdf::sniff`'s magic-byte + content-type
/// dispatch decides which one runs). Deliberately does NOT consume any
/// prefix bytes as separate "control" fields the way `command_gen`'s
/// generators do — the committed corpus seeds under
/// `fuzz/corpus/image_decode/` are raw, real (adversarial) image bytes
/// with a format's magic sequence at byte 0, same as the media a `.docx`
/// relationship actually carries; consuming a prefix would shift that
/// magic out of place and desync every committed seed from the format it
/// was built to exercise. `content_type` / `alpha` still vary — from the
/// data's own bytes, without shifting it — so the declared-content-type
/// fallback path (WMF/SVG have no magic) and both
/// `AlphaMode`s get real coverage too.
///
/// Asserts the typed-skip contract (module doc of `format_pdf`'s
/// `image.rs`, issue #208's allocation-bounds audit): never a panic, no
/// allocation described by anything past `MAX_IMAGE_PIXELS` (a JPEG, which is
/// handed on as it is, claims `MAX_JPEG_PIXELS` at most, issue #1413), and a
/// SUCCESSFUL decode is XObject-ready — real dimensions, a sample buffer
/// sized exactly `width * height * channel_count` (channel count from
/// `ImageColor`) for `ImageEncoding::Raw`, and non-empty passthrough
/// bytes for `ImageEncoding::Dct`; any alpha mask is exactly
/// `width * height` bytes.
pub fn run_format_pdf_image_decode(data: &[u8]) {
    const CONTENT_TYPES: &[&str] = &[
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/bmp",
        "image/x-bmp",
        "image/tiff",
        "image/x-wmf",
        "image/x-emf",
        "image/svg+xml",
        "application/octet-stream",
        "",
    ];
    // `sniff` checks the real magic bytes FIRST for every format that has
    // one — a "wrong" declared type here never hides a real PNG/JPEG/…
    // from its own decoder, it only feeds the "declared X, actually
    // garbage" and WMF/SVG-by-content-type-alone paths, which have no
    // magic of their own to sniff.
    let content_type =
        CONTENT_TYPES[data.first().copied().unwrap_or(0) as usize % CONTENT_TYPES.len()];
    let alpha = if data.len().is_multiple_of(2) {
        format_pdf::AlphaMode::SoftMask
    } else {
        format_pdf::AlphaMode::Flatten([255, 250, 240])
    };
    match format_pdf::prepare_image(data, content_type, alpha) {
        Ok(img) => {
            assert!(
                img.width > 0 && img.height > 0,
                "a successfully decoded image must have real dimensions"
            );
            let bound = match img.encoding {
                format_pdf::ImageEncoding::Dct => format_pdf::MAX_JPEG_PIXELS,
                _ => format_pdf::MAX_IMAGE_PIXELS,
            };
            assert!(
                u64::from(img.width) * u64::from(img.height) <= bound,
                "image ({}, {}) exceeds its bound of {bound} pixels: it must be \
                 checked before any decode this size could complete",
                img.width,
                img.height
            );
            let pixels = img.width as usize * img.height as usize;
            match img.encoding {
                format_pdf::ImageEncoding::Dct => assert!(
                    !img.data.is_empty(),
                    "a DCT-passthrough stream must carry the source JPEG bytes"
                ),
                format_pdf::ImageEncoding::Raw => {
                    let channels = match img.color {
                        format_pdf::ImageColor::Gray => 1,
                        format_pdf::ImageColor::Rgb => 3,
                        format_pdf::ImageColor::Cmyk => 4,
                    };
                    assert_eq!(
                        img.data.len(),
                        pixels * channels,
                        "raw sample buffer must be exactly width * height * channels \
                         for a {:?} image",
                        img.color
                    );
                }
            }
            if let Some(alpha) = &img.alpha {
                assert_eq!(
                    alpha.len(),
                    pixels,
                    "an /SMask alpha buffer must be exactly one byte per pixel"
                );
            }
        }
        Err(_) => {
            // A typed `ImageSkipReason` is the correct, expected outcome
            // for hostile or unsupported bytes — nothing further to
            // assert; the exporter turns this into a `PdfWarning` and
            // leaves the image's rect blank (never a panic).
        }
    }
}

/// `metafile_play` (issue #1082) — a Windows metafile, as documents carry them,
/// through the player: the input as the file itself, and as the records of one
/// of each kind ([`metafile_gen`]).
pub fn run_metafile_play(data: &[u8]) {
    check_metafile(data);
    for file in metafile_gen::files(data) {
        check_metafile(&file);
    }
}

/// Never a panic, and what is played holds what the painters count on: finite
/// numbers, no more marks, words and bitmaps than the player promises.
fn check_metafile(file: &[u8]) {
    use layout::metafile::{MAX_BITMAPS, MAX_MARKS, MAX_WORDS, What, read};
    let Some(m) = read(file) else {
        return;
    };
    let finite = |all: &[f32]| all.iter().all(|v| v.is_finite());
    assert!(m.size.width > 0.0 && m.size.height > 0.0 && finite(&[m.size.width, m.size.height]));
    assert!(!m.marks.is_empty() && m.marks.len() <= MAX_MARKS);
    assert!(m.bitmaps() <= MAX_BITMAPS);
    let mut words = 0;
    for mark in &m.marks {
        assert!(mark.clip.is_none_or(|clip| finite(&clip)));
        match &mark.what {
            What::Path(path) => assert!(path.is_finite(), "{path:?}"),
            What::Words(w) => {
                words += 1;
                assert!(w.em > 0.0 && !w.text.is_empty(), "{w:?}");
                assert!(finite(&[w.at.x, w.at.y, w.em, w.stretch, w.turn]), "{w:?}");
                assert!(w.width.is_none_or(f32::is_finite), "{w:?}");
            }
            What::Bitmap(b) => assert!(b.number < m.bitmaps() && finite(&b.rect), "{b:?}"),
        }
    }
    assert!(words <= MAX_WORDS);
    for number in 0..m.bitmaps().min(4) {
        let Some(pixels) = m.bitmap(file, number) else {
            continue;
        };
        let _ = format_pdf::prepare_image(&pixels, "", format_pdf::AlphaMode::SoftMask);
    }
}

/// Issue #348 — the hostile `.docx` seeds of `corpus/docx_reader/`: `(file
/// name, package bytes, the limit [`read_raw_package`] must refuse it with
/// — `None` when it must read)`. Built by `format_docx::test_fixtures`, so
/// no blob is hand-maintained; `examples/regen-seeds` writes them.
pub fn hostile_docx_seeds() -> Vec<(&'static str, Vec<u8>, Option<format_docx::PackageLimit>)> {
    use format_docx::PackageLimit;
    use format_docx::test_fixtures as fx;
    vec![
        (
            "hostile_declared_4gib_part.docx",
            fx::lying_size_docx(4 * 1024 * 1024 * 1024),
            None,
        ),
        (
            "hostile_declared_u64_max_part.docx",
            fx::lying_size_docx(u64::MAX - 1),
            None,
        ),
        (
            "hostile_bomb_16mib_zeros.docx",
            fx::compressible_bomb_docx(16 * 1024 * 1024),
            Some(PackageLimit::PartBytes),
        ),
        (
            "hostile_sdt_5000_nested.docx",
            fx::nested_sdt_docx(5000),
            Some(PackageLimit::XmlDepth),
        ),
        (
            "table_nested_60_deep.docx",
            fx::nested_tables_docx(60),
            None,
        ),
    ]
}

/// Issue #468 — what a well-formedness seed must reach through the raw
/// package path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WfOutcome {
    /// The package opens (repaired or reported), and read => write => read
    /// keeps the text with a save that needs no repair.
    Opens,
    /// The main part has no faithful repair: `DocxError::MalformedXml`
    /// (answered as the typed `DocumentUnreadable`).
    Refused,
}

/// Issue #468 — the main part of a well-formedness seed: the stock prolog
/// and `w` / `r` / `mc` root around `body`.
fn wf_document(body: &[u8]) -> Vec<u8> {
    [
        wf_prolog(),
        wf_root(),
        b"<w:body>",
        body,
        b"<w:sectPr/></w:body></w:document>",
    ]
    .concat()
}

fn wf_prolog() -> &'static [u8] {
    b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n"
}

fn wf_root() -> &'static [u8] {
    concat!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
        r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
        r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">"#
    )
    .as_bytes()
}

/// Issue #468 — the `.docx` seeds of `corpus/docx_reader/wf_*`: `(file name,
/// package bytes, outcome)`, one per shape the well-formedness scan judges
/// beyond a plain lexical repair (XML name syntax, UTF-16 parts, a root
/// wrapped in junk). Built from `format_docx::test_fixtures`, written by
/// `examples/regen-seeds`, pinned by `tests::well_formed_seeds_are_committed`.
pub fn well_formed_docx_seeds() -> Vec<(&'static str, Vec<u8>, WfOutcome)> {
    use format_docx::test_fixtures::package_with_document_xml_bytes as package;
    let para = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>").into_bytes();
    let styles: &[u8] = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="A"><w:na;me w:val="A"/></w:style></w:styles>"#;
    /* A UTF-16 main part: Arabic + a surrogate pair, the declaration
    naming UTF-16. */
    let utf16_main = |little_endian: bool| {
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\" standalone=\"yes\"?>\n{}{}",
            String::from_utf8_lossy(wf_root()),
            "<w:body><w:p><w:r><w:t>\u{627}\u{644}\u{639}\u{631}\u{628}\u{64A}\u{629} \u{1F600}</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
        );
        let mut out = if little_endian {
            vec![0xFF, 0xFE]
        } else {
            vec![0xFE, 0xFF]
        };
        for u in text.encode_utf16() {
            out.extend_from_slice(&if little_endian {
                u.to_le_bytes()
            } else {
                u.to_be_bytes()
            });
        }
        package(&out, &[])
    };
    /* A root wrapped in junk: `<w:t>` around the real `<w:document>`. */
    let wrapped = |inner: &[u8]| {
        package(
            &[
                wf_prolog(),
                b"<w:t xml:space=\"preserve\">junk".as_slice(),
                inner,
                b"</w:t>",
            ]
            .concat(),
            &[],
        )
    };
    let one_document: Vec<u8> = [
        wf_root(),
        b"<w:body>",
        &para("wrapped"),
        b"<w:sectPr/></w:body></w:document>",
    ]
    .concat();
    vec![
        (
            "wf_wrapped_root.docx",
            wrapped(&one_document),
            WfOutcome::Opens,
        ),
        (
            "wf_wrapped_two_roots.docx",
            wrapped(&[one_document.clone(), one_document.clone()].concat()),
            WfOutcome::Refused,
        ),
        (
            "wf_wrapped_no_root.docx",
            wrapped(b"<w:body><w:p/></w:body>"),
            WfOutcome::Refused,
        ),
        (
            "wf_utf16le_document.docx",
            utf16_main(true),
            WfOutcome::Opens,
        ),
        (
            "wf_utf16be_document.docx",
            utf16_main(false),
            WfOutcome::Opens,
        ),
        (
            "wf_bad_tag_name_main.docx",
            package(&wf_document(b"<w:p;><w:r><w:t>a</w:t></w:r></w:p>"), &[]),
            WfOutcome::Refused,
        ),
        (
            "wf_bad_tag_name_sibling.docx",
            package(&wf_document(&para("a")), &[("word/styles.xml", styles)]),
            WfOutcome::Opens,
        ),
    ]
}

/// Issue #564 — the raw-package `docx_roundtrip` seeds
/// `corpus/docx_roundtrip/repro_564_*.docx`: `(file name, package bytes, the
/// defect class the refusal names)`, one per place a TABLE CELL's blocks may
/// not stand (the cell walker used to read a `<w:p>` nested in a cell
/// paragraph as the inner paragraph only, dropping the outer text — a
/// zero-edit save kept that text, so the invariant never saw it). The
/// generator cannot spell them (`docx_gen` closes every element it opens),
/// so they are packages built from `format_docx::test_fixtures`, written by
/// `examples/regen-seeds`, pinned by `tests::cell_placement_seeds_are_committed`.
/// Issue #620 — `repro_620_*`: the table's own structure, a cell in a cell /
/// a row in a row (the inner one used to replace the outer, text and all)
/// and a cell in no row.
pub fn cell_placement_docx_seeds() -> Vec<(&'static str, Vec<u8>, &'static str)> {
    use format_docx::test_fixtures::package_with_document_xml_bytes as package;
    let root: Vec<u8> = [
        &wf_root()[..wf_root().len() - 1],
        b" xmlns:x=\"urn:example:unmodeled\">",
    ]
    .concat();
    let table = |inner: &str| -> Vec<u8> {
        [
            wf_prolog(),
            root.as_slice(),
            b"<w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid>",
            inner.as_bytes(),
            b"</w:tbl><w:sectPr/></w:body></w:document>",
        ]
        .concat()
    };
    let cell = |inner: &str| table(&format!("<w:tr><w:tc>{inner}</w:tc></w:tr>"));
    vec![
        (
            "repro_564_cell_nested_paragraph.docx",
            package(
                &cell(
                    "<w:p><w:r><w:t>outer</w:t></w:r><x:junk><w:p><w:r><w:t>inner</w:t></w:r></w:p>\
                     </x:junk><w:r><w:t>tail</w:t></w:r></w:p>",
                ),
                &[],
            ),
            "inside a paragraph",
        ),
        (
            "repro_564_cell_table_in_paragraph.docx",
            package(
                &cell(
                    "<w:p><w:r><w:t>outer</w:t></w:r><w:tbl><w:tblPr/><w:tblGrid>\
                     <w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>inner</w:t>\
                     </w:r></w:p></w:tc></w:tr></w:tbl></w:p>",
                ),
                &[],
            ),
            "inside a paragraph",
        ),
        (
            "repro_564_row_stray_paragraph.docx",
            package(
                &table(
                    "<w:tr><w:p><w:r><w:t>stray</w:t></w:r></w:p><w:tc><w:p><w:r><w:t>cell</w:t>\
                     </w:r></w:p></w:tc></w:tr>",
                ),
                &[],
            ),
            "outside a table cell",
        ),
        (
            "repro_620_cell_in_cell.docx",
            package(
                &cell(
                    "<w:p><w:r><w:t>outer</w:t></w:r></w:p>\
                     <w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc>",
                ),
                &[],
            ),
            "a table cell at byte",
        ),
        (
            "repro_620_row_in_row.docx",
            package(
                &table(
                    "<w:tr><w:tc><w:p><w:r><w:t>outer</w:t></w:r></w:p></w:tc>\
                     <w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tr>",
                ),
                &[],
            ),
            "inside a table row",
        ),
        (
            "repro_620_cell_outside_row.docx",
            package(
                &table(
                    "<w:tc><w:p><w:r><w:t>outer</w:t></w:r></w:p></w:tc>\
                     <w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr>",
                ),
                &[],
            ),
            "outside a table row",
        ),
    ]
}

/// Issue #636 — the raw-package `docx_roundtrip` seeds
/// `corpus/docx_roundtrip/repro_636_*.docx`: `(file name, package bytes,
/// whether a save can add a picture)`, one per spelling of the
/// relationships / content-types root the row splice has to find (a
/// self-closing one, prefixed ones, none at all). [`check_inserted_picture`]
/// is the invariant they exercise. Written by `examples/regen-seeds`, pinned
/// by `tests::package_row_seeds_are_committed`.
pub fn package_row_docx_seeds() -> Vec<(&'static str, Vec<u8>, bool)> {
    use std::io::Write;
    let rels_ns = "http://schemas.openxmlformats.org/package/2006/relationships";
    let types_ns = "http://schemas.openxmlformats.org/package/2006/content-types";
    let types = |p: &str| {
        let decl = if p.is_empty() {
            "xmlns".to_string()
        } else {
            format!("xmlns:{}", p.trim_end_matches(':'))
        };
        format!(
            "<{p}Types {decl}=\"{types_ns}\">\
             <{p}Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <{p}Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <{p}Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
             </{p}Types>"
        )
    };
    let dot_rels = format!(
        "<Relationships xmlns=\"{rels_ns}\"><Relationship Id=\"rId1\" \
         Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" \
         Target=\"word/document.xml\"/></Relationships>"
    );
    let document = wf_document(b"<w:p><w:r><w:t>picture here</w:t></w:r></w:p>");
    let package = |types: &str, rels: &str| -> Vec<u8> {
        let mut out = Vec::new();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
        for (name, body) in [
            ("[Content_Types].xml", types.as_bytes()),
            ("_rels/.rels", dot_rels.as_bytes()),
            ("word/document.xml", document.as_slice()),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .and_then(|()| zip.write_all(body).map_err(Into::into))
                .expect("an in-memory zip");
        }
        zip.finish().expect("an in-memory zip");
        out
    };
    vec![
        (
            "repro_636_self_closing_rels.docx",
            package(&types(""), &format!("<Relationships xmlns=\"{rels_ns}\"/>")),
            true,
        ),
        (
            "repro_636_prefixed_roots.docx",
            package(
                &types("ct:"),
                &format!("<r:Relationships xmlns:r=\"{rels_ns}\"></r:Relationships >"),
            ),
            true,
        ),
        (
            "repro_636_no_rels_root.docx",
            package(&types(""), "<!-- no root -->"),
            false,
        ),
    ]
}

/// Issue #636 — a picture inserted into a document read from `archive`
/// survives the save: the write either refuses (a rels / content-types part
/// with no root to add a row to is a typed `MalformedXml`) or produces a
/// package whose re-read finds the picture's bytes. `true` when it did.
pub fn check_inserted_picture(archive: &format_docx::DocxArchive) -> bool {
    const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nissue 636";
    let doc = &archive.document;
    if !matches!(doc.blocks.front(), Some(engine::Block::Paragraph(_))) {
        return false;
    }
    let edited = doc.insert_inline_image_at(
        engine::LogicalPos::new(engine::BlockPath::top(0), 0),
        engine::ImageBlob {
            content_type: "image/png".into(),
            data: PICTURE.to_vec().into(),
        },
        914_400,
        914_400,
    );
    let Ok(saved) = format_docx::write_docx(archive, &edited) else {
        return false;
    };
    let back = format_docx::read_docx(&saved).expect("docx_roundtrip: a save with a picture reads");
    assert!(
        back.document.media.values().any(|b| b.data == PICTURE),
        "docx_roundtrip: an inserted picture was lost by the save"
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #564 — the committed cell-placement seeds are exactly what
    /// [`cell_placement_docx_seeds`] builds (re-run `examples/regen-seeds`);
    /// each holds the `docx_roundtrip` invariants, is refused by the reader
    /// (`MalformedXml` naming the class — no text drift is possible because
    /// there is no save) and, opened through the real dispatcher, answers
    /// the typed `DocumentUnreadable` with the open document untouched.
    #[test]
    fn cell_placement_seeds_are_committed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_roundtrip");
        for (name, bytes, class) in cell_placement_docx_seeds() {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            run_docx_roundtrip(&bytes);
            let err = format_docx::read_docx(&bytes).expect_err("refused, not opened");
            assert!(
                matches!(&err, format_docx::DocxError::MalformedXml(d) if d.contains(class)),
                "{name}: {err:?}"
            );
            let mut engine =
                engine_wasm::Engine::new_headless(engine::DocumentTree::from_text("keep me"));
            let before = engine.state_fingerprint_for_fuzzing();
            let evt = engine.apply_sync(bridge::Command::OpenDocument {
                bytes,
                format: bridge::DocFormat::Docx,
                name: Some(name.to_string()),
                defaults: None,
                limits: None,
                password: None,
            });
            let bridge::Event::Error { kind, message, .. } = evt else {
                panic!("{name}: a damaged package answers Error, got {evt:?}");
            };
            assert_eq!(
                kind,
                Some(bridge::ErrorKind::DocumentUnreadable),
                "{name}: {message}"
            );
            assert!(message.contains(class), "{name}: {message}");
            assert!(!message.contains("outer") && !message.contains("inner"));
            assert_eq!(engine.state_fingerprint_for_fuzzing(), before, "{name}");
        }
    }

    /// Issue #636 — the committed package-row seeds are exactly what
    /// [`package_row_docx_seeds`] builds (re-run `examples/regen-seeds`),
    /// hold the `docx_roundtrip` invariants, and take a picture — or refuse
    /// the save when the rels part has no root.
    #[test]
    fn package_row_seeds_are_committed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_roundtrip");
        for (name, bytes, takes_a_picture) in package_row_docx_seeds() {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            run_docx_roundtrip(&bytes);
            let archive = format_docx::read_docx(&bytes).expect("opens");
            assert_eq!(check_inserted_picture(&archive), takes_a_picture, "{name}");
        }
    }

    /// Issue #567 — the splice mode is not vacuous: a fair share of
    /// pseudo-random inputs still reach a successful import (the walk, the
    /// FKPs and the SEPX run), the rest a typed refusal.
    #[test]
    fn doc_splices_mostly_reach_the_walk() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut imported = 0usize;
        const N: usize = 400;
        for i in 0..N {
            let len = 8 + i % 200;
            let data: Vec<u8> = (0..len)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            if let Some(bytes) = doc_gen::spliced(&data) {
                check_doc_import(&bytes);
                let read = format_doc::read_doc_with_password(&bytes, Some(doc_gen::PASSWORD));
                imported += usize::from(read.is_ok());
            }
        }
        assert!(imported * 5 >= N, "only {imported} of {N} splices imported");
    }

    /// Issue #567 — the committed `doc_reader` seeds are exactly what
    /// [`doc_gen::doc_seeds`] builds (re-run `examples/regen-seeds`), each
    /// imports, and the target's invariants hold on it and on a splice.
    #[test]
    fn doc_seeds_are_committed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/doc_reader");
        for (name, bytes) in doc_gen::doc_seeds() {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            let import = format_doc::read_doc_with_password(&bytes, Some(doc_gen::PASSWORD))
                .unwrap_or_else(|e| panic!("{name} must import: {e}"));
            assert!(import.document.paragraph_count() >= 1, "{name}");
            run_doc_reader(&bytes);
        }
        /* A splice from a short input is a valid image before its
        overwrites: with none, it imports. */
        let plain = doc_gen::spliced(&[0, 1, 5, b'a', b'b', b'c', b'd', b'e'])
            .expect("a splice from eight bytes");
        assert!(format_doc::read_doc(&plain).is_ok());
    }

    /// Issue #468 — the committed well-formedness seeds are exactly what
    /// [`well_formed_docx_seeds`] builds (re-run `examples/regen-seeds`), and
    /// each reaches its outcome through the raw-package path; an opening seed
    /// also holds the `docx_roundtrip` invariants.
    #[test]
    fn well_formed_seeds_are_committed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_reader");
        for (name, bytes, outcome) in well_formed_docx_seeds() {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            run_docx_reader(&bytes);
            let got = read_raw_package(&bytes);
            match outcome {
                WfOutcome::Opens => {
                    assert!(got.is_ok(), "{name}: {:?}", got.err());
                    check_roundtrip(&bytes);
                }
                WfOutcome::Refused => assert!(
                    matches!(&got, Err(format_docx::DocxError::MalformedXml(_))),
                    "{name}: {:?}",
                    got.as_ref().map(|_| "read")
                ),
            }
        }
    }

    /// libFuzzer always executes the zero-length input first, and under
    /// `-fork` every worker attributes an exit-time failure to it (that is
    /// how the nightly lane produced the empty reproducers of issues 323
    /// and 324). Every target body must take it without panicking. The
    /// leak that actually tripped LeakSanitizer is only observable under
    /// the nightly sanitizer runtime; its stable guards are
    /// `LoadedFont::parse`'s unit test and the process-wide font shared by
    /// `Engine::new_headless`.
    #[test]
    fn every_target_body_accepts_the_empty_input() {
        run_docx_reader(&[]);
        run_docx_roundtrip(&[]);
        run_rpc_command(&[]);
        run_layout_paginate(&[]);
        run_snapshot_decode(&[]);
        run_format_pdf_image_decode(&[]);
    }

    /// Issues #358 / #583 — `dictionaries/<name>` parses as a libFuzzer
    /// dictionary (`[name=]"value"` per line, `\\` / `\"` / `\xNN`
    /// escapes, `#` comments) and every word fits libFuzzer's 64-byte
    /// limit, so a typo cannot silently weaken the nightly `-dict=` legs.
    fn dictionary(name: &str) -> std::collections::HashSet<Vec<u8>> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("dictionaries")
            .join(name);
        let dict = std::fs::read_to_string(&path).expect(name);
        let mut words = std::collections::HashSet::new();
        for (n, line) in dict.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let q = line
                .find('"')
                .unwrap_or_else(|| panic!("line {}: no quoted value", n + 1));
            let name = &line[..q];
            assert!(
                name.is_empty()
                    || name.strip_suffix('=').is_some_and(|k| !k.is_empty()
                        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')),
                "line {}: bad keyword {name:?}",
                n + 1
            );
            let body = &line[q..];
            assert!(
                body.len() >= 2 && body.ends_with('"'),
                "line {}: unterminated",
                n + 1
            );
            let inner = &body.as_bytes()[1..body.len() - 1];
            let mut word = Vec::new();
            let mut i = 0;
            while i < inner.len() {
                match inner[i] {
                    b'\\' => match inner.get(i + 1) {
                        Some(&c @ (b'\\' | b'"')) => {
                            word.push(c);
                            i += 2;
                        }
                        Some(b'x') => {
                            let hex = inner
                                .get(i + 2..i + 4)
                                .and_then(|h| std::str::from_utf8(h).ok())
                                .and_then(|h| u8::from_str_radix(h, 16).ok());
                            word.push(hex.unwrap_or_else(|| panic!("line {}: bad \\x", n + 1)));
                            i += 4;
                        }
                        _ => panic!("line {}: bad escape", n + 1),
                    },
                    b'"' => panic!("line {}: unescaped quote", n + 1),
                    c => {
                        word.push(c);
                        i += 1;
                    }
                }
            }
            assert!(
                !word.is_empty() && word.len() <= 64,
                "line {}: {} bytes",
                n + 1,
                word.len()
            );
            assert!(words.insert(word), "line {}: duplicate word", n + 1);
        }
        words
    }

    #[test]
    fn dictionaries_are_well_formed() {
        let docx = dictionary("docx.dict");
        assert!(docx.len() > 150, "only {} words", docx.len());
        assert!(docx.contains(b"<w:fldChar w:fldCharType=\"begin\"/>".as_slice()));
        let doc = dictionary("doc.dict");
        for code in doc_gen::SPRMS {
            assert!(doc.contains(code.to_le_bytes().as_slice()), "{code:#06X}");
        }
    }

    /// Issues #439 / #434 (and #482 / #483, #491 / #492 / #511 / #530 /
    /// #536) — every committed `docx_roundtrip` reproducer
    /// (`corpus/docx_roundtrip/repro_*`, raw fuzz inputs the generator turns
    /// into malformed packages) holds the read => write => read invariant.
    /// The generator-independent spellings of the same shapes are
    /// `format_docx`'s `reader_well_formed_tests` and
    /// `reader_block_placement_tests`.
    #[test]
    fn committed_docx_roundtrip_reproducers_hold() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_roundtrip");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).expect("corpus/docx_roundtrip") {
            let path = entry.expect("entry").path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("repro_"))
            {
                run_docx_roundtrip(&std::fs::read(&path).expect("seed"));
                seen += 1;
            }
        }
        assert!(seen >= 1, "the #439 reproducer is committed");
    }

    /// Issue #491 (item 2) — the #483 reproducer's generated package has a
    /// main part beyond a faithful repair (`DocxError::MalformedXml`).
    /// Opened through the real dispatcher it answers the typed
    /// `DocumentUnreadable` — not an untyped error — naming the part, with
    /// the open document untouched (issue #341).
    #[test]
    fn the_483_reproducer_opens_as_document_unreadable() {
        let seed = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("corpus/docx_roundtrip/repro_483");
        let data = std::fs::read(&seed).expect("repro_483 is committed");
        let mut u = Unstructured::new(&data);
        let bytes = docx_gen::build_docx(&mut u).expect("the generator builds a package");
        let err = format_docx::read_docx(&bytes).expect_err("#483: refused, not repaired");
        assert!(
            matches!(err, format_docx::DocxError::MalformedXml(_)),
            "{err:?}"
        );

        let mut engine =
            engine_wasm::Engine::new_headless(engine::DocumentTree::from_text("keep me"));
        let before = engine.state_fingerprint_for_fuzzing();
        let evt = engine.apply_sync(bridge::Command::OpenDocument {
            bytes,
            format: bridge::DocFormat::Docx,
            name: Some("repro_483.docx".to_string()),
            defaults: None,
            limits: None,
            password: None,
        });
        let bridge::Event::Error { kind, message, .. } = evt else {
            panic!("a damaged package answers Error, got {evt:?}");
        };
        assert_eq!(
            kind,
            Some(bridge::ErrorKind::DocumentUnreadable),
            "{message}"
        );
        assert!(message.contains("word/document.xml"), "{message}");
        assert_eq!(engine.state_fingerprint_for_fuzzing(), before);
    }

    /// Issues #536 / #530 (their duplicates #586 / #588 / #591 / #594 / #595
    /// / #597, and the closed #491, #492, #511) — each nightly
    /// input builds a package with a block where no block may stand (a
    /// `<w:p>` before the body, unclosed so the EOF repair makes it enclose
    /// the body, or nested in another paragraph by the same repair). Issue
    /// #719 is the paragraph-content half: a `<w:r>` between blocks, whose
    /// text landed on the next paragraph while the save carried no bytes for
    /// it. Its zero-edit save used to read back duplicated or lost text; the read
    /// now refuses it (`MalformedXml`, so `check_roundtrip` has no save to
    /// compare) and the real dispatcher answers the typed
    /// `DocumentUnreadable` with the open document untouched. The
    /// generator-independent spellings are `format_docx`'s
    /// `reader_block_placement_tests` (which also pin these packages).
    #[test]
    fn the_536_cluster_reproducers_open_as_document_unreadable() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_roundtrip");
        for (seed, class) in [
            ("repro_491", "outside the document body"),
            ("repro_492", "outside the document body"),
            ("repro_511", "outside the document body"),
            ("repro_536", "outside the document body"),
            ("repro_530", "inside a paragraph"),
            // Later nightly duplicates of the two root causes (a CLOSED stray
            // `<w:p>` before the body; two unclosed ones; an unclosed
            // paragraph the EOF repair nests the next one in).
            ("repro_595", "outside the document body"),
            ("repro_597", "outside the document body"),
            ("repro_586", "outside the document body"),
            ("repro_591", "outside the document body"),
            ("repro_588", "inside a paragraph"),
            ("repro_594", "inside a paragraph"),
            // Issue #719 — the same family, one level down: a stray RUN
            // that carries content (`<w:r><w:br/></w:r>`) between two
            // top-level tables.
            ("repro_719", "outside a paragraph"),
        ] {
            let data = std::fs::read(dir.join(seed)).expect("the reproducer is committed");
            run_docx_roundtrip(&data);
            let bytes = docx_gen::build_docx(&mut Unstructured::new(&data))
                .expect("the generator builds a package");
            let Err(err) = format_docx::read_docx(&bytes) else {
                panic!("{seed}: opened, not refused");
            };
            assert!(
                matches!(&err, format_docx::DocxError::MalformedXml(d) if d.contains(class)),
                "{seed}: {err:?}"
            );
            let mut engine =
                engine_wasm::Engine::new_headless(engine::DocumentTree::from_text("keep me"));
            let before = engine.state_fingerprint_for_fuzzing();
            let evt = engine.apply_sync(bridge::Command::OpenDocument {
                bytes,
                format: bridge::DocFormat::Docx,
                name: Some(format!("{seed}.docx")),
                defaults: None,
                limits: None,
                password: None,
            });
            let bridge::Event::Error { kind, message, .. } = evt else {
                panic!("{seed}: a damaged package answers Error, got {evt:?}");
            };
            assert_eq!(
                kind,
                Some(bridge::ErrorKind::DocumentUnreadable),
                "{seed}: {message}"
            );
            assert!(message.contains(class), "{seed}: {message}");
            assert_eq!(engine.state_fingerprint_for_fuzzing(), before, "{seed}");
        }
    }

    /// Issues #477–#481 — every committed `snapshot_decode` reproducer
    /// (`corpus/snapshot_decode/repro_*`, raw nightly inputs that drive the
    /// structure-aware session + mutation path) runs without a panic:
    /// the base session's edits lay out, the restore answers `Ok` or a
    /// typed error, the post-restore round keeps the engine invariants and
    /// `Command::Recover` answers `Recovered`. The generator-independent
    /// spellings are engine-wasm's `fuzz_finding_tests` and the engine's
    /// `typing_after_an_anchor_inside_a_span_splits_the_span`.
    #[test]
    fn committed_snapshot_decode_reproducers_hold() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/snapshot_decode");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).expect("corpus/snapshot_decode") {
            let path = entry.expect("entry").path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("repro_"))
            {
                run_snapshot_decode(&std::fs::read(&path).expect("seed"));
                seen += 1;
            }
        }
        assert!(seen >= 5, "the #477–#481 reproducers are committed");
    }

    /// Issue #422 — the committed reproducer scenario runs to completion
    /// (one solid stroke per patterned underline, not millions of fills).
    #[test]
    fn the_422_reproducer_seed_completes() {
        run_rpc_command(&command_gen::Scenario::PatternedUnderlineGiantImage.seed_bytes());
    }

    /// Issue #341 — the committed `snapshot_decode` seeds are exactly what
    /// [`snapshot_gen::snapshot_seeds`] builds (re-run `examples/regen-seeds`
    /// after changing the engine's snapshot shape), and every one reaches
    /// `restore` without a panic: the valid ones restore, the hostile ones
    /// are refused with a typed error.
    #[test]
    fn snapshot_seeds_are_committed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/snapshot_decode");
        let seeds = snapshot_gen::snapshot_seeds();
        assert!(seeds.len() >= 8, "expected the full seed set");
        for (name, bytes) in seeds {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            run_snapshot_decode(&bytes);
            let (snapshot, package) = snapshot_gen::parse_seed(&bytes).expect("seed container");
            let mut e = engine_wasm::Engine::new_headless(engine::DocumentTree::new());
            let got = e.restore_for_fuzzing(snapshot, package);
            let hostile = ["bad_magic", "truncated", "unsupported_version"]
                .iter()
                .any(|h| name.contains(h));
            assert_eq!(got.is_err(), hostile, "{name}: {got:?}");
        }
    }

    /// Issues #686 / #687 / #679 — the `repro_686_offsets` seed really
    /// carries what the restore must repair (so its committed run through
    /// `run_snapshot_decode` exercises the repair, the copy round and the
    /// history check, not a clean document).
    #[test]
    fn the_offsets_seed_is_hostile() {
        let doc = snapshot_gen::hostile_offsets_document();
        assert!(engine::check_text_offsets(&doc).is_err());
        assert!(engine::first_image_beyond_bound(&doc).is_some());
        assert!(engine::first_point_field_beyond_bound(&doc).is_some());
        let (_, seed) = snapshot_gen::snapshot_seeds()
            .into_iter()
            .find(|(n, _)| *n == "repro_686_offsets")
            .expect("seed");
        let (snapshot, _) = snapshot_gen::parse_seed(&seed).expect("container");
        let mut e = engine_wasm::Engine::new_headless(engine::DocumentTree::new());
        e.restore_for_fuzzing(snapshot, None).expect("restores");
        e.check_invariants_for_fuzzing().expect("repaired");
        e.check_history_for_fuzzing().expect("every entry repaired");
    }

    /// Issue #341 — the v1 seed really is a format-1 envelope naming an FNV
    /// key, and the v2 one a `sha256-` key; both restore their package.
    #[test]
    fn snapshot_seeds_cover_both_package_key_formats() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/snapshot_decode");
        let read = |n: &str| std::fs::read(dir.join(n)).expect(n);
        let key_of = |snap: &[u8]| {
            let Some(snapshot_gen::Mp::Map(m)) = snapshot_gen::Mp::parse(&snap[5..]) else {
                panic!("payload is a map")
            };
            m.into_iter()
                .find_map(|(k, v)| match (k, v) {
                    (snapshot_gen::Mp::Str(k), snapshot_gen::Mp::Str(v))
                        if k == b"package_hash" =>
                    {
                        String::from_utf8(v).ok()
                    }
                    _ => None,
                })
                .expect("package_hash")
        };
        let v1 = read("seed_v1_detached_pkg_fnv");
        let (snap, pkg) = snapshot_gen::parse_seed(&v1).unwrap();
        assert_eq!(snap[4], 1);
        assert!(key_of(snap).starts_with("pkg-"));
        let mut e = engine_wasm::Engine::new_headless(engine::DocumentTree::new());
        assert_eq!(e.restore_for_fuzzing(snap, pkg), Ok((1, false)));
        let v2 = read("seed_v2_detached_sha256");
        let (snap, pkg) = snapshot_gen::parse_seed(&v2).unwrap();
        assert!(key_of(snap).starts_with("sha256-"));
        let mut e = engine_wasm::Engine::new_headless(engine::DocumentTree::new());
        /* The version the seed was written with, whatever is written now. */
        assert_eq!(e.restore_for_fuzzing(snap, pkg), Ok((snap[4], false)));
        // The package missing / mismatched is reported, not fatal.
        for n in [
            "seed_v2_detached_package_missing",
            "seed_v2_detached_package_mismatch",
        ] {
            let b = read(n);
            let (snap, pkg) = snapshot_gen::parse_seed(&b).unwrap();
            let mut e = engine_wasm::Engine::new_headless(engine::DocumentTree::new());
            assert_eq!(e.restore_for_fuzzing(snap, pkg), Ok((snap[4], true)), "{n}");
        }
    }

    /// Issue #341 — re-encoding an unmutated snapshot tree reproduces the
    /// engine's bytes (the mutator edits the tree, not the encoding), and a
    /// mutated one still never panics the restore.
    #[test]
    fn snapshot_tree_round_trips_and_mutations_do_not_panic() {
        let (_, bytes) = snapshot_gen::snapshot_seeds()
            .into_iter()
            .find(|(n, _)| *n == "seed_v2_inline_media_refs")
            .expect("seed");
        let (snap, _) = snapshot_gen::parse_seed(&bytes).unwrap();
        let tree = snapshot_gen::Mp::parse(&snap[5..]).expect("msgpack");
        let mut again = snap[..5].to_vec();
        tree.encode(&mut again);
        assert!(again == snap, "Mp must re-encode what rmp_serde wrote");
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..200 {
            let mut noise = Vec::new();
            for _ in 0..96 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                noise.push(state as u8);
            }
            let mutated = snapshot_gen::mutate_snapshot(&mut Unstructured::new(&noise), snap, None);
            run_snapshot_decode(&mutated);
        }
    }

    #[test]
    fn metafile_seeds_are_committed() {
        for (name, bytes) in metafile_gen::seeds() {
            let path = format!("{}/corpus/metafile_play/{name}", env!("CARGO_MANIFEST_DIR"));
            let committed = std::fs::read(&path).unwrap_or_default();
            assert!(committed == bytes, "{name}: run examples/regen-seeds");
            run_metafile_play(&bytes);
        }
        /* The two files are pictures, and the records become some. */
        let [(_, emf), (_, wmf), (_, records)] = &metafile_gen::seeds()[..] else {
            panic!("three seeds");
        };
        let [first, second] = &metafile_gen::files(records);
        for file in [emf, wmf, first, second] {
            assert!(layout::metafile::read(file).is_some());
        }
    }

    /// Issue #348 — the committed hostile `docx_reader` seeds are exactly
    /// what [`hostile_docx_seeds`] builds (re-run `examples/regen-seeds`
    /// after changing a builder), and each reaches its expected outcome
    /// through the raw-package path without a panic.
    #[test]
    fn hostile_docx_seeds_are_committed_and_typed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/docx_reader");
        for (name, bytes, expect) in hostile_docx_seeds() {
            let committed = std::fs::read(dir.join(name))
                .unwrap_or_else(|e| panic!("{name}: {e} — run examples/regen-seeds"));
            assert!(
                committed == bytes,
                "{name} is stale — run examples/regen-seeds"
            );
            run_docx_reader(&bytes);
            let got = read_raw_package(&bytes);
            match expect {
                Some(limit) => assert!(
                    matches!(
                        &got,
                        Err(format_docx::DocxError::PackageTooLarge { limit: l, .. }) if *l == limit
                    ),
                    "{name}: {:?}",
                    got.as_ref().map(|_| "read")
                ),
                None => assert!(got.is_ok(), "{name}: {:?}", got.err()),
            }
        }
    }
}
