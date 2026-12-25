/* Phase 4 §10 / Backlog #10 / Phase 5 PR 3b — accessibility mirror reconciler.
 *
 * Applies the engine's incremental `A11yPatch` stream to the visually-hidden
 * mirror DOM. Before deltas, every keystroke rebuilt the whole `<p>` list, so
 * the browser recomputed the accessibility tree for the entire document. Now a
 * keystroke patches exactly one node, and the browser only re-derives a11y
 * for that node.
 *
 * Issue #165: text-box stories are `TEXT_BOX` nodes — `role="group"` regions
 * right after their anchor paragraph (nested boxes inside their parent's
 * region), named from the box's `docPr`, holding the body's exact `<p dir>` /
 * `<span>` structure. The region of the story being edited carries
 * `aria-current="true"` (`setActiveStory`, fed by `editing_story`).
 *
 * Issue #203: footnote / endnote stories are `NOTE` nodes. A footnote is an
 * `<aside role="doc-footnote">` right after the paragraph of its first
 * reference; endnotes are the contiguous TAIL of the node list, and the
 * reconciler wraps that tail in ONE `<section role="doc-endnotes">` (an
 * `<ol>` of `<li>` notes — DPUB-ARIA 1.1's replacement for the deprecated
 * `doc-endnote` role). A reference mark is an `<a role="doc-noteref">`
 * linking (`href`) to its note region's DOM id. Because the endnote section
 * nests nodes one level below the mirror root, patch indices address a
 * LOGICAL slot list (`slots`), not `root.children` directly.
 *
 * Issue #215: an inline image / text box's `U+FFFC` placeholder is an
 * `A11yRun` carrying `object` instead of raw placeholder text (`text` is
 * empty). An image run becomes `<img role="img" alt="…">` (alt from the
 * picture's `descr`/`name`); a text box run becomes a plain `<a>` linking
 * to its `TEXT_BOX` region's DOM id (`textBoxDomId`), the same way a note
 * reference links to its note region.
 *
 * Issue #758: list items are real (nested) lists — `<ul role="list">` of
 * `<li role="listitem" aria-level>`; the item holds its marker as text
 * (`.a11y-marker`, "1. "), then the paragraph's own `<p dir>`, then the
 * regions anchored in it, then its nested list. The engine sends a FLAT
 * list of nodes; `lists.ts` works out who nests in whom and `arrange` moves
 * only the elements that are not already in place, so a keystroke in an
 * item replaces that item's `<p>` and an Enter inserts one `<li>`.
 *
 * Issue #628: a heading is a `<p role="heading" aria-level>`. A NUMBERED
 * heading is a heading, not a list item (a list of one item before every
 * chapter is noise): its number opens the heading's own text, so the
 * screen reader's list of headings reads "1.2 Scope".
 *
 * Issue #1323: text under a tracked change stands in an `<ins>` / `<del>` that
 * says whose it is, commented text in a `<mark>` whose `aria-details` names the
 * thread: a `role="comment"` region behind the paragraph its text begins in.
 *
 * Issue #1189: a word with a small text over it is a `<ruby>`, the small text
 * its `<rt>`, said behind the word.
 *
 * Phase 5 PR 3b: nodes are now `A11yNode` (`Paragraph | Table`), not flat
 * paragraphs. Tables render as `<table role="table">` with `<tr role="row">`
 * and `<td role="gridcell" aria-rowspan aria-colspan>`. Continue-rows of a
 * vMerge span are not emitted — the Restart cell carries the resolved
 * `aria-rowspan`.
 *
 * Issue #1071: an edit in a table sends the rows it changed (`ROWS`), the
 * others keep their elements.
 *
 * The reconciler owns `root`'s children outright — Solid renders `root` as a
 * bare `ref` host and never touches what is inside it. Patches are positional:
 * the engine sends a Shift first (issue #829: the block numbers of what stands
 * behind an Enter, in place, so a table keeps its element and the reader its
 * cell), then the Updates, then either Inserts (ascending index) or Removes,
 * then the Relabels (a list marker's text alone, by final index), so applying
 * them in array order is correct. */
import type {
    A11yCell,
    A11yChange,
    A11yComment,
    A11yGuide,
    A11yNode,
    A11yNoteKind,
    A11yNoteRef,
    A11yLink,
    A11yObjectRef,
    A11yParagraph,
    A11yPatch,
    A11yRow,
    A11yRun,
} from '../engine/types';

import { shownAddress, t } from '@nge/core';
import { authorName } from '@nge/ui';
import { planLists, type ListShape, type NodeShape } from './lists';
import { byLanguage, languageOf, languageOfParagraph, type TextLanguage } from './text-language';

/** What the attributes of an element say in the language of the interface, or
 *  its text (`TEXT`): they are said again when it changes
 *  (`A11yReconciler.relabel`). */
const spoken = new WeakMap<Element, Map<string, () => void>>();
const TEXT = '';

/** Issue #1324 - an element is read in the language of its name, whatever the
 *  text around it is in; `named` are the ones the document names for it. */
function say(el: Element, attribute: string, words: () => string, named?: readonly string[]): void {
    const put = (): void => {
        const now = words();
        if (attribute === TEXT) el.textContent = now;
        else el.setAttribute(attribute, now);
        if (attribute !== 'alt' && attribute !== 'aria-label' && attribute !== TEXT) return;
        setAttr(el, 'lang', languageOf(now, named) ?? null);
    };
    put();
    const all = spoken.get(el) ?? new Map<string, () => void>();
    spoken.set(el, all.set(attribute, put));
}

/** Inline CSS for a run, so a screen reader can announce its formatting. */
function runStyle(r: A11yRun): string {
    const parts: string[] = [];
    if (r.bold) parts.push('font-weight:bold');
    if (r.italic) parts.push('font-style:italic');
    if (r.underline) parts.push('text-decoration:underline');
    return parts.join(';');
}

/** Issue #203 — the DOM id of a note region (`A11yNote.id` is the engine's
 *  stable `footnote-<w:id>` / `endnote-<w:id>`). */
export function noteDomId(id: string): string {
    return `nge-a11y-${id}`;
}

/** Issue #215 — the DOM id of a text-box region (`A11yTextBox.id` is the
 *  engine's stable `<path>@<at>` story address). */
export function textBoxDomId(id: string): string {
    return `nge-a11y-tb-${id}`;
}

/** Issue #1323 — the DOM id of a comment's region (`A11yComment.id`). */
export function commentDomId(id: string): string {
    return `nge-a11y-${id}`;
}

/** Issue #203 — "Footnote 3" / "Endnote iv" (bare kind for a custom mark). */
function noteLabel(kind: A11yNoteKind, marker: string): string {
    if (!marker) return t(kind === 'Endnote' ? 'Endnote' : 'Footnote');
    return t(kind === 'Endnote' ? 'Endnote {marker}' : 'Footnote {marker}', { marker });
}

/** The objects that only stand between two parts of the text, with their name
 *  (a horizontal line has none). */
const SEPARATORS: Partial<Record<A11yObjectRef['kind'], string>> = {
    HORIZONTAL_LINE: '',
    PAGE_BREAK: 'Page break',
    COLUMN_BREAK: 'Column break',
};

/** Issue #215 — build the element for an inline object run: an
 *  `<img role="img">` for a picture (alt from the engine's `descr`/`name`,
 *  falling back to a generic label so an unlabeled picture is still
 *  discoverable rather than treated as decorative), (issue #858) a
 *  `role="math"` whose label is the formula in one line, (issue #860) a
 *  separator for a horizontal line, (issue #871) one that says "Page break"
 *  or "Column break", or a plain `<a>` referencing the
 *  `TEXT_BOX` region for a text box — the object IS the run's content, so
 *  `run.text` is empty and never rendered here. */
function buildObjectRun(object: A11yObjectRef, languages?: readonly string[]): HTMLElement {
    if (object.kind === 'IMAGE') {
        const { alt } = object;
        const img = document.createElement('img');
        img.setAttribute('role', 'img');
        if (alt === undefined) say(img, 'alt', () => t('Image'));
        else say(img, 'alt', () => alt, languages);
        return img;
    }
    if (object.kind === 'MATH') {
        const math = document.createElement('span');
        math.setAttribute('role', 'math');
        say(math, 'aria-label', () => object.alt ?? t('Formula'));
        return math;
    }
    const separator = SEPARATORS[object.kind];
    if (separator !== undefined) {
        const line = document.createElement('span');
        line.setAttribute('role', 'separator');
        if (separator !== '') say(line, 'aria-label', () => t(separator));
        return line;
    }
    const a = document.createElement('a');
    a.href = `#${textBoxDomId(object.id)}`;
    a.tabIndex = -1;
    say(a, 'aria-label', () =>
        object.alt ? t('Text box: {name}', { name: object.alt }) : t('Text box'),
    );
    a.dataset.objectRef = object.id;
    return a;
}

/** Issue #203 — the reference mark of a note: a link to its region. */
function buildNoteRef(ref: A11yNoteRef, marker: string): HTMLElement {
    const a = document.createElement('a');
    a.setAttribute('role', 'doc-noteref');
    a.href = `#${noteDomId(ref.id)}`;
    a.tabIndex = -1;
    say(a, 'aria-label', () => noteLabel(ref.kind, marker));
    a.dataset.noteRef = ref.id;
    a.textContent = marker;
    return a;
}

/** Build the elements of one run: the object or the reference mark it is, else
 *  a `<span>` for its text, or one for each language in it (issue #1324;
 *  `around` is the paragraph's). Links are kept out of the tab order: the
 *  hidden textarea owns focus. */
function buildRun(run: A11yRun, around: TextLanguage | undefined): HTMLElement[] {
    const style = runStyle(run);
    const styled = (el: HTMLElement): HTMLElement => {
        if (style) el.style.cssText = style;
        return el;
    };
    if (run.object !== undefined) return [styled(buildObjectRun(run.object, run.languages))];
    if (run.note_ref !== undefined) return [styled(buildNoteRef(run.note_ref, run.text))];
    return byLanguage(run.text, run.languages).map(({ text, lang }) => {
        const el = document.createElement('span');
        if (lang !== undefined && lang !== around) el.lang = lang;
        el.textContent = text;
        return styled(el);
    });
}

/** Where a link leads, in words; an address is the element's own `href`. */
function whereTo(link: A11yLink): string {
    if (link.type === 'URL') return '';
    if (link.type === 'BLOCKED') {
        return t('Cannot be opened: {address}', { address: shownAddress(link.address) });
    }
    return link.name !== '' && !link.name.startsWith('_')
        ? t('Leads to the place {name} in this document', { name: link.name })
        : t('Leads to a place in this document');
}

/** Issue #892 — the element around the text of a link. `role="link"` is said
 *  aloud, the address is the element's own (`href`, or in words for a place in
 *  the document), the document's own tip comes before it (issue #1092: nothing
 *  on the page shows it before a click); following it is `AccessibilityTree`'s,
 *  never the browser's: a followed `<a>` would take the page away from under the
 *  document. Out of the tab order like every link here: the hidden textarea owns
 *  the focus. */
function buildLink(link: A11yLink): HTMLElement {
    const a = document.createElement('a');
    a.setAttribute('role', 'link');
    a.tabIndex = -1;
    if (link.type === 'URL') a.href = link.url;
    else if (link.type === 'PLACE') a.dataset.ngePlace = link.name;
    else a.setAttribute('aria-disabled', 'true');
    if (link.type !== 'URL' || link.tip) {
        say(a, 'aria-description', () =>
            [link.tip, whereTo(link)].filter((words) => words).join('. '),
        );
    }
    return a;
}

/** Issue #1323 — what each kind of change is and says. */
const CHANGES: Record<A11yChange['kind'], { tag: 'ins' | 'del'; words: string }> = {
    INSERTED: { tag: 'ins', words: 'Inserted by {author}' },
    DELETED: { tag: 'del', words: 'Deleted by {author}' },
    MOVED_HERE: { tag: 'ins', words: 'Moved here by {author}' },
    MOVED_AWAY: { tag: 'del', words: 'Moved away by {author}' },
};

/** Issue #1323 — the element around text somebody has to decide on. */
function buildChange(change: A11yChange): HTMLElement {
    const { tag, words } = CHANGES[change.kind];
    const el = document.createElement(tag);
    say(el, 'aria-description', () => t(words, { author: authorName(change.author) }));
    return el;
}

/** Issue #1323 — the element around text with comments. */
function buildCommented(ids: readonly string[]): HTMLElement {
    const el = document.createElement('mark');
    el.setAttribute('aria-details', ids.map(commentDomId).join(' '));
    return el;
}

/** Issue #1189 — the element around a word with a small text over it. */
function buildGuided(guide: A11yGuide): HTMLElement {
    const el = document.createElement('ruby');
    const small = document.createElement('rt');
    small.textContent = guide.text;
    setAttr(small, 'lang', languageOf(guide.text) ?? null);
    el.append(small);
    return el;
}

/** Put `els` behind what `into` holds: in a guided word in front of its small
 *  text, which is said last. */
function appendTo(into: HTMLElement, els: readonly HTMLElement[]): void {
    const small = into.tagName === 'RUBY' ? into.lastElementChild : null;
    if (small === null) into.append(...els);
    else small.before(...els);
}

/** An element around several runs: what it is for, and how it is made. */
interface Wrapper {
    readonly key: string;
    build(): HTMLElement;
}

/** For each word of `runs` with a small text the keys of what stands around
 *  all of it ([`wrappersOf`]). */
function aroundGuided(runs: readonly A11yRun[]): Map<number, Set<string>> {
    const around = new Map<number, Set<string>>();
    for (const run of runs) {
        if (run.guide === undefined) continue;
        const keys = new Set(factsOf(run).map(({ key }) => key));
        const before = around.get(run.guide.word);
        const both = before === undefined ? keys : [...before].filter((key) => keys.has(key));
        around.set(run.guide.word, new Set(both));
    }
    return around;
}

/** The elements a run stands in, outermost first. A guided word is one element,
 *  or its small text would be said for each part of it: what is around the word
 *  is around that element, what is on some of its letters in it. */
function wrappersOf(run: A11yRun, guided: ReadonlyMap<number, Set<string>>): Wrapper[] {
    const facts = factsOf(run);
    const { guide } = run;
    if (guide === undefined) return facts;
    const around = guided.get(guide.word);
    const outside = ({ key }: Wrapper): boolean => around?.has(key) ?? false;
    return [
        ...facts.filter(outside),
        { key: `guide ${guide.word}`, build: () => buildGuided(guide) },
        ...facts.filter((fact) => !outside(fact)),
    ];
}

/** What a run is besides text, the widest first. */
function factsOf(run: A11yRun): Wrapper[] {
    const { comments = [], change, link } = run;
    const all: Wrapper[] = [];
    if (comments.length > 0) {
        all.push({ key: comments.join(' '), build: () => buildCommented(comments) });
    }
    if (change !== undefined) {
        all.push({ key: `${change.kind} ${change.author}`, build: () => buildChange(change) });
    }
    /* A note's mark is a link of its own. */
    if (link !== undefined && run.note_ref === undefined) {
        all.push({ key: JSON.stringify(link), build: () => buildLink(link) });
    }
    return all;
}

/** What a marker says: the sign or number, or of the box of a checklist item
 *  whether it is ticked. */
type Marker = Pick<ListShape, 'marker' | 'checked'>;

/** Issue #758 — a list marker as the text a screen reader speaks before the
 *  item ("1. "). */
function buildMarker(marker: Marker): HTMLElement {
    const el = document.createElement('span');
    el.className = 'a11y-marker';
    setMarker(el, marker);
    return el;
}

function setMarker(el: HTMLElement, { marker, checked }: Marker): void {
    if (checked !== undefined) {
        /* Issue #1226 — voices skip the sign of a box or read its long name. */
        say(el, TEXT, () => `${t(checked ? 'checked' : 'not checked')} `);
        return;
    }
    if (spoken.delete(el)) el.removeAttribute('lang');
    const text = `${marker} `;
    if (el.textContent !== text) el.textContent = text;
}

/** Whether the paragraph shows anything a heading could be named by. */
function hasContent(p: A11yParagraph): boolean {
    const names = (r: A11yRun): boolean =>
        r.object === undefined ? r.text.trim() !== '' : SEPARATORS[r.object.kind] === undefined;
    return p.list !== undefined || p.runs.some(names);
}

/** Build the `<p>` element for one accessibility paragraph.
 *
 *  Issue #628 — a heading is `role="heading"` with its `aria-level` (an
 *  empty one is left a paragraph: "heading level 1, blank" helps nobody),
 *  and issue #758 — a numbered heading starts with its number.
 *
 *  Issue #195 — `dir` is the paragraph's OWN resolved base direction
 *  (explicit bidi → its style cascade → the layout base — never its text,
 *  issue #731 — the engine's layout
 *  resolution), never the document-wide `direction`: an RTL paragraph in
 *  an LTR document must run UAX #9 with an RTL base for the screen reader.
 *  Every `<p>` sets it, so container regions (text box, header / footer,
 *  note) carry no `dir` and nothing is inherited. */
function buildParagraph(p: A11yParagraph): HTMLParagraphElement {
    const el = document.createElement('p');
    const rtl = p.resolved_direction === 'Rtl';
    el.dir = rtl ? 'rtl' : 'ltr';
    /* Issue #1324 — the voice for it: a screen reader takes another one where
       the language changes. */
    const text = p.runs.filter((run) => run.note_ref === undefined);
    const lang = languageOfParagraph(text.flatMap((run) => byLanguage(run.text, run.languages)), rtl);
    if (lang !== undefined) el.lang = lang;
    if (p.heading !== undefined) {
        if (hasContent(p)) {
            el.setAttribute('role', 'heading');
            el.setAttribute('aria-level', String(p.heading));
        }
        if (p.list) el.appendChild(buildMarker(p.list));
    }
    /* Issue #357 — `<w:bdo>` / `<w:dir>` wrappers reach the mirror as the
       UAX #9 controls the engine encodes them with: each opens a
       `<bdo dir>` (override) / `<span dir>` (embedding) that the following
       runs nest in until its U+202C, and the controls themselves are not
       mirrored as text. */
    const stack: HTMLElement[] = [el];
    const top = (): HTMLElement => stack[stack.length - 1] ?? el;
    /* Issues #892 / #1323 — the runs of one link, of one change, under the same
       comments stand in one element. */
    let open: { key: string; el: HTMLElement }[] = [];
    let host: HTMLElement = el;
    const guided = aroundGuided(p.runs);
    const put = (run: A11yRun): void => {
        if (host !== top()) open = [];
        host = top();
        const around = wrappersOf(run, guided);
        const other = around.findIndex((wrapper, i) => open[i]?.key !== wrapper.key);
        open.length = Math.min(open.length, other < 0 ? around.length : other);
        for (const { key, build } of around.slice(open.length)) {
            const wrapper = build();
            appendTo(open.at(-1)?.el ?? host, [wrapper]);
            open.push({ key, el: wrapper });
        }
        appendTo(open.at(-1)?.el ?? host, buildRun(run, lang));
    };
    for (const run of p.runs) {
        if (run.object !== undefined || run.note_ref !== undefined || !BIDI_CONTROL.test(run.text)) {
            put(run);
            continue;
        }
        let piece = '';
        const flush = (): void => {
            if (piece) put({ ...run, text: piece });
            piece = '';
        };
        for (const ch of run.text) {
            const opener = BIDI_OPENERS[ch];
            if (opener !== undefined) {
                flush();
                const wrapper = document.createElement(opener.override ? 'bdo' : 'span');
                wrapper.dir = opener.dir;
                top().appendChild(wrapper);
                stack.push(wrapper);
            } else if (ch === BIDI_POP) {
                flush();
                if (stack.length > 1) stack.pop();
            } else {
                piece += ch;
            }
        }
        flush();
    }
    return el;
}

/** Issue #357 — the embedding / override openers (`engine::run_content`):
 *  LRE / RLE for `<w:dir>`, LRO / RLO for `<w:bdo>`. */
const BIDI_OPENERS: Record<string, { override: boolean; dir: 'ltr' | 'rtl' }> = {
    '‪': { override: false, dir: 'ltr' },
    '‫': { override: false, dir: 'rtl' },
    '‭': { override: true, dir: 'ltr' },
    '‮': { override: true, dir: 'rtl' },
};
/** U+202C POP DIRECTIONAL FORMATTING — closes the innermost wrapper. */
const BIDI_POP = '‬';
const BIDI_CONTROL = /[‪-‮]/;

/** Build a `<td role="gridcell">` for one cell, recursing on nested nodes; one
 *  that heads its column (issue #198) is a `<th scope="col">`. */
function buildCell(cell: A11yCell, header: boolean): HTMLTableCellElement {
    const td = document.createElement(header ? 'th' : 'td');
    td.setAttribute('role', header ? 'columnheader' : 'gridcell');
    if (header) td.setAttribute('scope', 'col');
    if (cell.row_span > 1) td.setAttribute('aria-rowspan', String(cell.row_span));
    if (cell.col_span > 1) td.setAttribute('aria-colspan', String(cell.col_span));
    td.dataset.row = String(cell.row);
    td.dataset.col = String(cell.col);
    fill(td, cell.nodes);
    return td;
}

function buildRow(row: A11yRow): HTMLTableRowElement {
    const tr = document.createElement('tr');
    tr.setAttribute('role', 'row');
    for (const cell of row.cells) tr.appendChild(buildCell(cell, row.header ?? false));
    return tr;
}

/** Issue #1071 — put `patch.rows` where the `removed` ones from row `from` on
 *  stand; the cells behind them get their new row number. */
function replaceRows(table: HTMLElement, patch: Extract<A11yPatch, { type: 'ROWS' }>): void {
    const body = table.querySelector<HTMLTableSectionElement>(':scope > tbody');
    if (!body) return;
    const { from, removed, rows } = patch;
    const old = [...body.rows];
    const behind = old[from + removed] ?? null;
    for (const row of old.slice(from, from + removed)) row.remove();
    for (const row of rows) body.insertBefore(buildRow(row), behind);
    if (rows.length === removed) return;
    old.slice(from + removed).forEach((row, i) => {
        for (const cell of row.cells) cell.dataset.row = String(from + rows.length + i);
    });
}

/** Build the `<table role="table">` element for one accessibility table. */
function buildTable(node: Extract<A11yNode, { kind: 'TABLE' }>): HTMLTableElement {
    const el = document.createElement('table');
    el.setAttribute('role', 'table');
    el.dataset.blockIndex = String(node.block_index);
    const tbody = document.createElement('tbody');
    tbody.setAttribute('role', 'rowgroup');
    for (const row of node.rows) tbody.appendChild(buildRow(row));
    el.appendChild(tbody);
    return el;
}

/** Issue #73 — one referenced header/footer part mirrored as a
 *  landmark container (`role="banner"` for headers, `"contentinfo"`
 *  for footers) so screen readers can reach band text. */
function buildStory(node: Extract<A11yNode, { kind: 'STORY' }>): HTMLElement {
    const el = document.createElement('div');
    el.setAttribute('role', node.header ? 'banner' : 'contentinfo');
    say(el, 'aria-label', () => t(node.header ? 'Page header' : 'Page footer'));
    el.dataset.rid = node.rid;
    fill(el, node.nodes);
    return el;
}

/** Issue #165 — one text box story mirrored as a `role="group"` region,
 *  named from the box's `docPr` name (description → `aria-description`).
 *  `data-story-id` is the box address the engine also reports as
 *  `editing_story.rid`, so the active region can be marked. Issue #215 —
 *  the element's real DOM `id` (`textBoxDomId`) is the link target of
 *  its anchor paragraph's `object` run. */
function buildTextBox(node: Extract<A11yNode, { kind: 'TEXT_BOX' }>): HTMLElement {
    const el = document.createElement('div');
    el.setAttribute('role', 'group');
    say(el, 'aria-label', () => node.name ?? t('Text box'));
    if (node.description !== undefined) el.setAttribute('aria-description', node.description);
    el.id = textBoxDomId(node.id);
    el.dataset.storyId = node.id;
    fill(el, node.nodes);
    return el;
}

/** Issue #203 — one note story: a footnote is an `<aside
 *  role="doc-footnote">`; an endnote an `<li>` the reconciler files into
 *  the `doc-endnotes` section's list. `id` is the reference marks' link
 *  target; `data-story-id` is what `setActiveStory` matches. */
function buildNote(node: Extract<A11yNode, { kind: 'NOTE' }>): HTMLElement {
    const endnote = node.note_kind === 'Endnote';
    const el = document.createElement(endnote ? 'li' : 'aside');
    if (!endnote) el.setAttribute('role', 'doc-footnote');
    el.id = noteDomId(node.id);
    say(el, 'aria-label', () => noteLabel(node.note_kind, node.marker));
    el.dataset.storyId = node.id;
    el.dataset.noteKind = endnote ? 'endnote' : 'footnote';
    fill(el, node.nodes);
    return el;
}

/** Lines of text, each a paragraph in its own language. */
function buildLines(text: string): HTMLElement[] {
    return text.split('\n').map((line) => {
        const el = document.createElement('p');
        const lang = languageOf(line);
        if (lang !== undefined) el.lang = lang;
        el.dir = 'auto';
        el.append(line);
        return el;
    });
}

/** Issue #1323 — a comment and its answers. */
function buildComment(node: A11yComment): HTMLElement {
    const build = (by: string, author: string, text: string): HTMLElement => {
        const el = document.createElement('div');
        el.setAttribute('role', 'comment');
        say(el, 'aria-label', () => t(by, { author: authorName(author) }));
        el.append(...buildLines(text));
        return el;
    };
    const by = node.resolved ? 'Comment by {author}, resolved' : 'Comment by {author}';
    const el = build(by, node.author, node.text);
    el.id = commentDomId(node.id);
    el.dataset.storyId = node.id;
    for (const { author, text } of node.replies ?? []) {
        el.append(build('Answer by {author}', author, text));
    }
    return el;
}

/** Dispatch on `A11yNode.kind` — single entry point for builders + recursion. */
function buildNode(node: A11yNode): HTMLElement {
    if (node.kind === 'TABLE') return buildTable(node);
    if (node.kind === 'STORY') return buildStory(node);
    if (node.kind === 'TEXT_BOX') return buildTextBox(node);
    if (node.kind === 'NOTE') return buildNote(node);
    if (node.kind === 'COMMENT') return buildComment(node);
    return buildParagraph(node);
}

/** One node of a node list, as elements. */
interface Slot {
    /** The node's outermost element: the `<li>` of a list item, else what
     *  `buildNode` made. */
    el: HTMLElement;
    shape: NodeShape;
    /** Issue #758 — the list marker's element (a list item, a numbered
     *  heading). */
    marker: HTMLElement | null;
    /** The paragraph inside a list item's `<li>`; `null` for the rest. */
    para: HTMLElement | null;
    /** Issue #829 — it names body blocks by number: a table, a text box, the
     *  paragraph one is anchored in. */
    numbered: boolean;
}

/** Issue #829 — whether `node` may name a body block by its number. */
function isNumbered(node: A11yNode): boolean {
    if (node.kind === 'PARAGRAPH') return node.runs.some((r) => r.object?.kind === 'TEXT_BOX');
    return node.kind === 'TABLE' || node.kind === 'TEXT_BOX';
}

/** A text box's address with its body block moved by `by`; unchanged when the
 *  address begins with a note or a header part. */
function movedAddress(id: string, by: number): string {
    return id.replace(/^\d+/, (block) => String(Number(block) + by));
}

/** Issue #829 — move every block number `slot` names, in place. */
function shiftSlot(slot: Slot, by: number): void {
    /* An item's own paragraph: its regions and nested lists are other slots. */
    const el = slot.para ?? slot.el;
    if (el.dataset.blockIndex !== undefined) {
        el.dataset.blockIndex = String(Number(el.dataset.blockIndex) + by);
    }
    const inside = el.querySelectorAll<HTMLElement>('[data-story-id], [data-object-ref]');
    for (const named of [el, ...inside]) {
        const { storyId, objectRef } = named.dataset;
        if (storyId !== undefined && named.id === textBoxDomId(storyId)) {
            const id = movedAddress(storyId, by);
            named.dataset.storyId = id;
            named.id = textBoxDomId(id);
        }
        if (objectRef !== undefined) {
            const id = movedAddress(objectRef, by);
            named.dataset.objectRef = id;
            named.setAttribute('href', `#${textBoxDomId(id)}`);
        }
    }
}

/** Issue #758 — what `node` is to the list structure around it. */
function shapeOf(node: A11yNode): NodeShape {
    if (node.kind === 'TEXT_BOX' || node.kind === 'COMMENT') return { kind: 'region' };
    if (node.kind === 'NOTE') return { kind: node.note_kind === 'Endnote' ? 'other' : 'region' };
    if (node.kind !== 'PARAGRAPH' || !node.list) return { kind: 'other' };
    const { num_id: numId, level, marker, checked } = node.list;
    const list = { numId, level, marker, checked };
    return { kind: node.heading === undefined ? 'item' : 'other', list };
}

function sameShape(a: NodeShape, b: NodeShape): boolean {
    const [x, y] = [a.kind === 'region' ? undefined : a.list, b.kind === 'region' ? undefined : b.list];
    return (
        a.kind === b.kind &&
        x?.numId === y?.numId &&
        x?.level === y?.level &&
        x?.marker === y?.marker &&
        x?.checked === y?.checked
    );
}

function setAttr(el: Element, name: string, value: string | null): void {
    if (value === null) el.removeAttribute(name);
    else if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}

/** Build the elements of one node. With `reuse` (the list item the node
 *  replaces) the `<li>` stays and only its content changes, so a screen
 *  reader's position in the list survives the edit. */
function buildSlot(node: A11yNode, reuse?: Slot): Slot {
    const shape = shapeOf(node);
    const built = buildNode(node);
    const numbered = isNumbered(node);
    if (shape.kind !== 'item') {
        const counted = shape.kind === 'other' && shape.list !== undefined;
        const marker = counted ? built.querySelector<HTMLElement>(':scope > .a11y-marker') : null;
        return { el: built, shape, marker, para: null, numbered };
    }
    const { list } = shape;
    let el: HTMLElement;
    let marker: HTMLElement;
    if (reuse?.para && reuse.marker) {
        ({ el, marker } = reuse);
        setMarker(marker, list);
        reuse.para.replaceWith(built);
    } else {
        el = document.createElement('li');
        el.setAttribute('role', 'listitem');
        marker = buildMarker(list);
        el.append(marker, built);
    }
    setAttr(el, 'dir', built.dir);
    /* The marker is read with its item. */
    setAttr(el, 'lang', built.lang || null);
    setAttr(el, 'aria-level', String(list.level));
    return { el, shape, marker, para: built, numbered };
}

/** Put every slot where the document order and the list structure want it,
 *  moving only what is not there already. `lists` holds the `<ul>`s this
 *  function owns under `container`; `endnotes` is the list the endnotes
 *  are filed in (issue #203), which only the top level has. */
function arrange(
    container: HTMLElement,
    slots: readonly Slot[],
    lists: Set<HTMLElement>,
    endnotes?: () => HTMLElement,
): void {
    const plan = planLists(slots.map((s) => s.shape));
    const listEls: HTMLElement[] = [];
    const kept = new Set<HTMLElement>();
    /* The last element put into each parent: the next one goes after it. */
    const tail = new Map<HTMLElement, Element>();
    const put = (parent: HTMLElement, el: HTMLElement): void => {
        const last = tail.get(parent);
        const at = last ? last.nextSibling : parent.firstChild;
        if (at !== el) parent.insertBefore(el, at);
        tail.set(parent, el);
    };
    const itemEl = (i: number): HTMLElement => slots[i]?.el ?? container;
    slots.forEach((slot, i) => {
        const place = plan.places[i];
        const { el, para } = slot;
        if (!place) return;
        if (place.list < 0) {
            const parent = place.host >= 0 ? itemEl(place.host) : container;
            put(endnotes && isEndnote(el) ? endnotes() : parent, el);
            return;
        }
        let list = listEls[place.list];
        if (!list) {
            /* The list the item is in already, unless an earlier one of
               this pass took it (a list cut in two). */
            const current = el.parentElement;
            list = current && lists.has(current) && !kept.has(current) ? current : newList(lists);
            listEls[place.list] = list;
            kept.add(list);
            const host = plan.lists[place.list]?.host ?? -1;
            put(host >= 0 ? itemEl(host) : container, list);
        }
        put(list, el);
        /* What goes into an item goes behind its own paragraph. */
        if (para) tail.set(el, para);
        setAttr(el, 'aria-posinset', place.size ? String(place.pos) : null);
        setAttr(el, 'aria-setsize', place.size ? String(place.size) : null);
    });
    for (const list of lists) {
        if (kept.has(list)) continue;
        list.remove();
        lists.delete(list);
    }
}

function newList(lists: Set<HTMLElement>): HTMLElement {
    const el = document.createElement('ul');
    /* Explicit: Safari drops a list's role when it shows no markers. */
    el.setAttribute('role', 'list');
    lists.add(el);
    return el;
}

/** The nodes of a cell, story, text box or note. */
function fill(container: HTMLElement, nodes: readonly A11yNode[]): void {
    arrange(
        container,
        nodes.map((n) => buildSlot(n)),
        new Set(),
    );
}

/** Issue #203 — a top-level endnote lives in the `doc-endnotes` section. */
function isEndnote(el: HTMLElement): boolean {
    return el.dataset.noteKind === 'endnote';
}

export interface A11yReconciler {
    /** Apply one delta's patches to the mirror, in order. */
    apply(patches: A11yPatch[]): void;
    /** Issue #165 / #203 — mark the region whose `data-story-id` is `id`
     *  (a text box address, or a note's `footnote-N` / `endnote-N`) as
     *  the active story (`aria-current="true"`); `null` clears it.
     *  Survives later patches (a rebuilt region is re-marked). */
    setActiveStory(id: string | null): void;
    /** Issue #454 — the interface speaks another language now. */
    relabel(): void;
}

/**
 * Create a reconciler bound to `root` — the `.a11y-mirror` container.
 */
export function createA11yReconciler(root: HTMLElement): A11yReconciler {
    let activeStory: string | null = null;
    /* The top-level nodes in engine order — what patch indices address.
       Their elements are children of `root`, except list items (inside
       their lists), the regions of a list item (inside it) and endnotes
       (inside the section's list). */
    let slots: Slot[] = [];
    let lists = new Set<HTMLElement>();
    let endnotes: { section: HTMLElement; list: HTMLOListElement } | null = null;

    const endnoteList = (): HTMLOListElement => {
        if (endnotes === null) {
            const section = document.createElement('section');
            section.setAttribute('role', 'doc-endnotes');
            say(section, 'aria-label', () => t('Endnotes'));
            const list = document.createElement('ol');
            section.appendChild(list);
            root.appendChild(section);
            endnotes = { section, list };
        }
        return endnotes.list;
    };

    /** Place every slot and stamp `data-pid` (the logical node index, for
     *  the DevTools inspector). */
    const settle = (): void => {
        arrange(root, slots, lists, endnoteList);
        slots.forEach(({ el }, i) => {
            const pid = String(i);
            if (el.dataset.pid !== pid) el.dataset.pid = pid;
        });
        if (endnotes !== null && endnotes.list.childElementCount === 0) {
            endnotes.section.remove();
            endnotes = null;
        }
    };

    const markActive = (): void => {
        for (const el of root.querySelectorAll<HTMLElement>('[aria-current]')) {
            if (el.dataset.storyId !== activeStory) el.removeAttribute('aria-current');
        }
        if (activeStory === null) return;
        for (const el of root.querySelectorAll<HTMLElement>('[data-story-id]')) {
            if (el.dataset.storyId === activeStory) el.setAttribute('aria-current', 'true');
        }
    };

    const setActiveStory = (id: string | null): void => {
        if (id === activeStory) return;
        activeStory = id;
        markActive();
    };

    const apply = (patches: A11yPatch[]): void => {
        /* Whether anything but the inside of a node changed. */
        let moved = false;
        for (const patch of patches) {
            switch (patch.type) {
                case 'REPLACE': {
                    root.replaceChildren();
                    endnotes = null;
                    lists = new Set();
                    slots = patch.tree.nodes.map((n) => buildSlot(n));
                    moved = true;
                    break;
                }
                case 'SHIFT': {
                    for (const slot of slots.slice(patch.index, patch.index + patch.count)) {
                        if (slot.numbered) shiftSlot(slot, patch.by);
                    }
                    break;
                }
                case 'UPDATE': {
                    const old = slots[patch.index];
                    if (!old) break;
                    const slot = buildSlot(patch.node, old);
                    slots[patch.index] = slot;
                    if (slot.el !== old.el) {
                        slot.el.dataset.pid = String(patch.index);
                        old.el.replaceWith(slot.el);
                    }
                    /* An item turned paragraph takes its nested list with
                       it out of the DOM; `settle` puts the items back. */
                    if (!sameShape(slot.shape, old.shape) || isEndnote(slot.el) !== isEndnote(old.el)) {
                        moved = true;
                    }
                    break;
                }
                /* Issue #216 — a note or a text box in a cell or a header. */
                case 'UPDATE_REGION': {
                    const inside = slots[patch.index]?.el.querySelectorAll<HTMLElement>('[data-story-id]');
                    const old = Array.from(inside ?? []).find((el) => el.dataset.storyId === patch.id);
                    old?.replaceWith(buildNode(patch.node));
                    break;
                }
                /* Issue #1071 — other rows in a table. */
                case 'ROWS': {
                    const table = slots[patch.index]?.el;
                    if (table) replaceRows(table, patch);
                    break;
                }
                case 'INSERT': {
                    slots.splice(Math.min(patch.index, slots.length), 0, buildSlot(patch.node));
                    moved = true;
                    break;
                }
                case 'REMOVE': {
                    const [gone] = slots.splice(patch.index, 1);
                    gone?.el.remove();
                    moved = true;
                    break;
                }
                /* Issue #758 — another number, the same item. */
                case 'RELABEL': {
                    patch.markers.forEach((marker, k) => {
                        const slot = slots[patch.index + k];
                        if (!slot?.marker || slot.shape.kind === 'region' || !slot.shape.list) return;
                        const list = { ...slot.shape.list, marker };
                        setMarker(slot.marker, list);
                        slot.shape = { ...slot.shape, list } as NodeShape;
                    });
                    moved = true;
                    break;
                }
            }
        }
        if (moved) settle();
        if (activeStory !== null) markActive();
    };

    const relabel = (): void => {
        const named = '[aria-label], [aria-description], [alt], .a11y-marker';
        for (const el of root.querySelectorAll(named)) {
            spoken.get(el)?.forEach((put) => put());
        }
    };

    return { apply, setActiveStory, relabel };
}
