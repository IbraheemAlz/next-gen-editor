/* Phase 4 §12 — clipboard. Backlog sprint 7 — rich payloads.
 *
 * Rich clipboard round-trip over the async `navigator.clipboard` API. Copy
 * and cut push the selection as both `text/plain` and `text/html` in one
 * `ClipboardItem`; paste prefers `text/html` (parsed into styled paragraphs
 * by the engine) and falls back to `text/plain` — and, issue #613, pastes a
 * picture-only clipboard as a picture (`planPaste`, `paste-plan.ts`), read
 * from the `paste` event's own `clipboardData` when there is one. The
 * engine owns the document — these functions only move content across the
 * boundary.
 *
 * The engine also generates a `.docx` fragment (`ClipboardPayload.docx_fragment`),
 * but a ZIP blob under a custom MIME has poor cross-browser clipboard support,
 * so it is not placed on the system clipboard here — `text/html` is the
 * portable rich format every target app understands.
 *
 * Issue #48 — copy/cut await a worker round-trip (GET_SELECTION_AS_CLIPBOARD)
 * BEFORE touching `navigator.clipboard`, so the write happens outside the
 * trusted copy-event window and focus can lapse ("Document is not focused" →
 * NotAllowedError). The write is therefore a hardened ladder: rich write →
 * plain-text write → guarded refocus + one plain-text retry → typed
 * `ClipboardWriteError`. Callers must observe the rejection and surface it
 * to the user — never `void` these promises.
 *
 * Issue #579 — a picture travels by its BYTES: the engine's `text/html`
 * writes each picture as `<img src="data:…">` (so another tab's document,
 * Word or a browser editor gets the picture, and our own PASTE_HTML
 * registers it under a key of the target document), `text/plain` leaves
 * the picture out — a picture-only copy has an EMPTY plain text and is
 * still a copy (`isEmptyPayload`) — and a lone PNG picture also goes on
 * the clipboard as `image/png` (`pictureFlavour`) for applications that
 * take an image but no HTML.
 *
 * Issue #914 — hidden text is on no flavour; the paste of a cut brings it
 * back in the same page (`own-copy.ts`).
 *
 * Issue #837 — the pictures a copy has no room for are kept by this browser
 * (`outgoing`), where the paste in another tab finds them.
 *
 * Issue #806 — the pictures of a text copied in Word are in its RTF, which only
 * a `paste` event has (Ctrl+V; the button reads the clipboard without one). */
import type { EngineClient, SentWrites } from '../engine/engine-client';
import { nameCopy } from '../engine/large-copy';
import { namesFiles } from '../engine/rtf-pictures';
import {
    insertPictures,
    MAX_PICTURE_BYTES,
    readPicture,
    readPictures,
} from '@nge/core/picture-files';
import type { ClipboardMedia, Event, LogicalRange, PastedPicture } from '../engine/types';
import { keepBack, wholeCopy } from './own-copy';
import { planPaste, type PasteFlavours } from './paste-plan';

/** What `copy()` / `cut()` need from the engine client. */
type ClipboardClient = Pick<EngineClient, 'dispatch' | 'sentWrites' | 'keepPictures'>;

type PictureKeeper = Pick<EngineClient, 'keepPictures'>;

/** The flavours a clipboard payload is written from. */
export interface ClipboardFlavours {
    plain: string;
    html: string;
    /** Issue #579 — the picture blobs `html` embeds (absent: none). */
    media?: ClipboardMedia[] | undefined;
    /** Issue #914 — `html` with the hidden text no flavour has. */
    own_html?: string | undefined;
    /** Issue #1195 — what a cut takes, where that is more: the mark of the
     *  last paragraph too. */
    cut_html?: string | undefined;
}

/** Issue #1195 — the flavours of a cut: what is kept back for its paste is
 *  what the cut takes out of the document. */
export function asCut<T extends Pick<ClipboardFlavours, 'own_html' | 'cut_html'>>(copied: T): T {
    return copied.cut_html === undefined ? copied : { ...copied, own_html: copied.cut_html };
}

/** Issue #579 — nothing to copy. A selection of pictures alone has an
 *  empty `plain` (a picture has no plain-text form) but a non-empty `html`,
 *  so `plain === ''` alone no longer means "empty". */
export function isEmptyPayload(p: { plain: string; html: string }): boolean {
    return p.plain === '' && p.html === '';
}

/** Issue #579 — the `image/png` flavour of a copy that is exactly one PNG
 *  picture (no text: an image-only target must not drop the text), or
 *  `null`. The async Clipboard API writes `image/png` only. */
export function pictureFlavour(p: ClipboardFlavours): Blob | null {
    const media = p.media ?? [];
    const only = media.length === 1 ? media[0] : undefined;
    if (!only || p.plain !== '' || only.content_type !== 'image/png') return null;
    /* Copy into a plain ArrayBuffer-backed view: the wasm reply's
       `Uint8Array` may be a view on a larger (or shared) buffer. */
    return new Blob([new Uint8Array(only.data)], { type: 'image/png' });
}

/** Typed failure for a totally-blocked clipboard write (issue #48).
 *  Thrown only after every fallback tier failed: rich write → plain-text
 *  write → refocus + plain-text retry. `cut()` uses it to skip the delete
 *  (write-before-delete: no data loss on a blocked write). */
export class ClipboardWriteError extends Error {
    constructor(cause: unknown) {
        super('clipboard write blocked by the browser', { cause });
        this.name = 'ClipboardWriteError';
    }
}

/** Issue #675 — the browser did not let the page read the clipboard: no
 *  permission, no answer to its question, or no such interface. */
export class ClipboardReadError extends Error {
    constructor(cause: unknown) {
        super('clipboard read blocked by the browser', { cause });
        this.name = 'ClipboardReadError';
    }
}

/** Issue #653 — the clipboard holds more than one paste may (`paste-plan.ts`):
 *  nothing was pasted. */
export class PasteTooLargeError extends Error {
    constructor() {
        super('the clipboard holds more than one paste may');
        this.name = 'PasteTooLargeError';
    }
}

/** Issue #650 — the clipboard write succeeded, but the cut could not
 *  delete what it copied: the document changed between the copy and the
 *  delete, a story / cell-rectangle selection moved, or the engine refused
 *  the range delete (e.g. a header became the edited story meanwhile), so
 *  no command could address the copied content. Nothing was deleted; the
 *  content is on the clipboard AND still in the document. */
export class CutNotDeletedError extends Error {
    constructor() {
        super('cut copied the selection but could not remove it: the selection changed meanwhile');
        this.name = 'CutNotDeletedError';
    }
}

/** Issue #650 — how the cut deletes what it copied (`planCutDelete`). */
export type CutDelete =
    | { kind: 'live' }
    | { kind: 'range'; range: LogicalRange }
    | { kind: 'stale' };

/**
 * Issue #650 — the cut's copy (`GET_SELECTION_AS_CLIPBOARD`) and its delete
 * are two commands with the asynchronous clipboard write awaited between
 * them, and the user may click or type meanwhile. `before` / `after` are
 * `EngineClient.sentWrites` read when the copy was posted and when the
 * delete is about to be posted; `range` is the body range the copy
 * reported (`CLIPBOARD_PAYLOAD.range`).
 *
 * - Nothing that can move the selection or change the document was posted
 *   in between: the engine's live selection IS the copied one, so
 *   `DELETE_AT_CARET` deletes exactly it, whatever its shape (a story, a
 *   cell rectangle, review mode).
 * - Only the selection moved (a click, an arrow key) and the copy reported
 *   its range: the document still holds that range unchanged, so a
 *   `DELETE_RANGE` of it deletes exactly the copied content.
 * - Anything else (the document changed, the worker was respawned, or a
 *   story / cell-rectangle selection moved): nothing can address the copied
 *   content any more, so nothing is deleted (`stale`).
 */
export function planCutDelete(
    before: SentWrites,
    after: SentWrites,
    range: LogicalRange | undefined,
): CutDelete {
    if (before.generation !== after.generation) return { kind: 'stale' };
    if (before.selection === after.selection) return { kind: 'live' };
    if (before.document === after.document && range !== undefined) {
        return { kind: 'range', range };
    }
    return { kind: 'stale' };
}

/** Re-grab focus for the hidden textarea so a clipboard write regains a
 *  focused document. Queries both host shapes of the documented focus
 *  hook (`packages/ui/src/focus.ts`).
 *
 *  CRITICAL GUARD (issues #35/#49, mirroring `HiddenInput.onWindowFocus`):
 *  only refocus when nothing else legitimately holds focus — the active
 *  element is `<body>`, `null`, or already the hidden textarea. Never
 *  steal focus from a dialog or form control. */
function refocusHiddenInput(): void {
    const input = document.querySelector<HTMLElement>(
        '#nge-hidden-input, textarea[data-nge-hidden-input]',
    );
    if (!input) return;
    const a = document.activeElement;
    if (a && a !== document.body && a !== input) return;
    /* Issue #510 — the textarea sits at the caret; never scroll to it. */
    input.focus({ preventScroll: true });
}

/** The HTML a copy puts on the clipboard, under a name of its own. Call `keep`
 *  once it is there: this browser then keeps the pictures it only names, in
 *  place of those of the copy before (issue #837). */
function outgoing(
    client: PictureKeeper,
    p: Pick<ClipboardFlavours, 'html' | 'own_html'>,
): { html: string; keep: () => void } {
    const copy = crypto.randomUUID();
    const html = nameCopy(p.html, copy);
    const own = p.own_html === undefined ? undefined : nameCopy(p.own_html, copy);
    return { html: keepBack(html, own), keep: () => client.keepPictures(copy, own ?? html) };
}

/** Write the selection to the clipboard as `text/plain` + `text/html`
 *  (+ `image/png` for a lone PNG picture, issue #579). Resolves on rich OR
 *  plain-text-only success (acceptable degradation); rejects with
 *  `ClipboardWriteError` only when every tier failed. */
export async function writeRich(client: PictureKeeper, p: ClipboardFlavours): Promise<void> {
    const { html, keep } = outgoing(client, p);
    await writeFlavours({ ...p, html });
    keep();
}

async function writeFlavours(p: ClipboardFlavours): Promise<void> {
    const { plain, html } = p;
    const text = (): Record<string, Blob> => ({
        'text/plain': new Blob([plain], { type: 'text/plain' }),
        'text/html': new Blob([html], { type: 'text/html' }),
    });
    /* Tier 1 — one `ClipboardItem` carries every MIME at once; the target
       app reads whichever it understands. `write` can reject (permissions,
       lost focus, no `ClipboardItem` support, a picture the browser will
       not re-encode). A picture flavour that is refused is retried without
       it before the plain-text tiers, so the HTML (which carries the
       picture too) still lands. */
    const picture = pictureFlavour(p);
    const items = picture ? [{ ...text(), 'image/png': picture }, text()] : [text()];
    for (const flavours of items) {
        try {
            await navigator.clipboard.write([new ClipboardItem(flavours)]);
            return;
        } catch {
            /* fall through to the next tier */
        }
    }
    /* Issue #579 — a copy of pictures alone has NO plain text to fall back
       to: an empty `writeText` would "succeed" with nothing on the
       clipboard, and a cut would then delete the pictures
       (write-before-delete). Refocus and retry the rich write once, else
       fail. */
    if (plain === '') {
        refocusHiddenInput();
        try {
            await navigator.clipboard.write([new ClipboardItem(text())]);
            return;
        } catch (e: unknown) {
            throw new ClipboardWriteError(e);
        }
    }
    /* Tier 2 — plain-text-only write. */
    try {
        await navigator.clipboard.writeText(plain);
        return;
    } catch {
        /* likely NotAllowedError "Document is not focused" — refocus and
           retry once below */
    }
    /* Tier 3 — guarded refocus, then one final plain-text retry. */
    refocusHiddenInput();
    try {
        await navigator.clipboard.writeText(plain);
    } catch (e: unknown) {
        throw new ClipboardWriteError(e);
    }
}

/** Issue #57 — synchronous write inside the trusted copy/cut event, from
 *  the prefetch cache (`clipboard-cache.ts`). The caller must already have
 *  called `e.preventDefault()` (otherwise the browser copies the hidden
 *  textarea's own empty selection over `setData`). Returns `false` when
 *  the event carries no `clipboardData` — the caller then takes the async
 *  path. Never awaits. */
export function writeSync(
    client: PictureKeeper,
    e: Pick<ClipboardEvent, 'clipboardData'>,
    payload: Pick<ClipboardFlavours, 'plain' | 'html' | 'own_html'>,
): boolean {
    const data = e.clipboardData;
    if (!data) return false;
    const { html, keep } = outgoing(client, payload);
    data.setData('text/plain', payload.plain);
    data.setData('text/html', html);
    keep();
    return true;
}

/** Copy the current selection to the system clipboard (plain + HTML).
 *  Rejects with `ClipboardWriteError` when the browser blocked every
 *  write tier — callers surface the failure to the user. */
export async function copy(client: ClipboardClient): Promise<void> {
    /* `include_docx: false`: the fragment is never put on the clipboard
       (above), so the engine need not build it (#57). */
    const evt = await client.dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: false });
    if (evt.type !== 'CLIPBOARD_PAYLOAD' || isEmptyPayload(evt)) return;
    /* The worker round-trip above left the trusted copy-event window;
       re-establish focus (guarded) before the first write attempt. */
    if (!document.hasFocus()) refocusHiddenInput();
    await writeRich(client, evt);
}

/** Copy the selection to the clipboard, then delete it from the document.
 *
 *  WRITE-BEFORE-DELETE INVARIANT: the delete dispatches ONLY after the
 *  clipboard write succeeded. On a totally-blocked write, `writeRich`
 *  throws, the delete is skipped, and the error propagates — the user's
 *  selection is never destroyed without a copy landing somewhere.
 *
 *  Issue #650 — and the delete removes what was COPIED, never whatever is
 *  selected once the write resolves (`planCutDelete`). When nothing can
 *  address the copied content any more it deletes nothing and rejects with
 *  `CutNotDeletedError` (the copy did land). Issue #579 — a copy of
 *  pictures alone (empty `plain`) is still a copy (`isEmptyPayload`). */
export async function cut(client: ClipboardClient): Promise<void> {
    const copied = client.dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: false });
    /* Read in the task that posted the copy: commands posted before it ran
       first, so they are part of what it copied. */
    const before = client.sentWrites;
    const evt = await copied;
    if (evt.type !== 'CLIPBOARD_PAYLOAD' || isEmptyPayload(evt)) return;
    if (!document.hasFocus()) refocusHiddenInput();
    await writeRich(client, asCut(evt));
    /* The plan and the delete's post share one task: nothing can be posted
       between them. */
    const plan = planCutDelete(before, client.sentWrites, evt.range);
    if (plan.kind === 'stale') throw new CutNotDeletedError();
    if (plan.kind === 'live') {
        await client.dispatch({ type: 'DELETE_AT_CARET', forward: false, by_word: false });
        return;
    }
    const deleted = await client.dispatch({ type: 'DELETE_RANGE', range: plan.range });
    if (deleted.type === 'ERROR') throw new CutNotDeletedError();
}

/** What `paste()` needs from the engine client: the dispatch, and, if it has
 *  them, the report of pictures a shell-handled paste could not bring in
 *  (issue #616 — `EngineClient.reportPasteNotes`) and the reader of an RTF. */
export type PasteClient = Pick<EngineClient, 'dispatch'> &
    Partial<Pick<EngineClient, 'reportPasteNotes' | 'rtfPictures'>>;

export interface PasteOptions {
    /** Ctrl/Cmd+Shift+V — Paste Special: Unformatted Text. */
    forcePlain?: boolean;
    /** The `paste` event's `clipboardData` (issue #613): read synchronously
     *  inside the event, every flavour — the raw HTML (Word's `<style>`
     *  list definitions included, #749, which the async API's sanitizer
     *  drops) and the picture files a screenshot puts there. `null` /
     *  absent (or empty): the async `navigator.clipboard` read. */
    data?: DataTransfer | null;
    /** Issue #653 — called when only the text goes in, because its HTML is too
     *  much for one paste. */
    onUnformatted?: () => void;
    /** Issue #789 — called right before a picture file is inserted, in the
     *  same task: `INSERT_IMAGE` replaces selected text, not a picture. */
    beforePicture?: () => void;
    /** Issue #675 — called once nobody has to be asked (any more) and the data
     *  is only being read: what is typed meanwhile can wait for it. */
    onComing?: () => void;
}

/** What a paste has read: the files behind `images`, and the RTF, if the HTML
 *  needs it (issue #806). */
type ReadFlavours = PasteFlavours & { files: Blob[]; rtf?: string };

/** The flavours of a `paste` event's `DataTransfer`, read synchronously
 *  (the items are only readable inside the event); `null` when it holds
 *  nothing. */
export function readTransferFlavours(
    data: DataTransfer | null | undefined,
): ReadFlavours | null {
    if (!data || data.types.length === 0) return null;
    const files: File[] = [];
    for (const item of Array.from(data.items)) {
        if (item.kind !== 'file' || !item.type.startsWith('image/')) continue;
        const file = item.getAsFile();
        if (file) files.push(file);
    }
    const html = data.types.includes('text/html') ? data.getData('text/html') : '';
    return {
        html,
        plain: data.types.includes('text/plain') ? data.getData('text/plain') : '',
        images: files.map(({ type, size, name }) => ({ type, size, name })),
        files,
        ...(namesFiles(html) ? { rtf: data.getData('text/rtf') } : {}),
    };
}

/** Whether the browser lets this page read the clipboard without asking the
 *  user. One that does not know the permission may always ask. */
async function readsUnasked(): Promise<boolean> {
    try {
        const name = 'clipboard-read' as PermissionName;
        return (await navigator.permissions.query({ name })).state === 'granted';
    } catch {
        return false;
    }
}

/** The flavours of the async clipboard (`navigator.clipboard.read()`). */
async function readAsyncFlavours(onComing: () => void): Promise<ReadFlavours> {
    const out: ReadFlavours = { html: '', plain: '', images: [], files: [] };
    /* The read first, in the task of the click: some browsers want that. */
    const reading = navigator.clipboard.read();
    void readsUnasked().then((unasked) => {
        if (unasked) onComing();
    });
    const items = await reading;
    onComing();
    for (const item of items) {
        for (const type of item.types) {
            if (type === 'text/html' && out.html === '') {
                out.html = await (await item.getType(type)).text();
            } else if (type === 'text/plain' && out.plain === '') {
                out.plain = await (await item.getType(type)).text();
            } else if (type.startsWith('image/')) {
                const blob = await item.getType(type);
                out.files.push(blob);
            }
        }
    }
    out.images = out.files.map((f) => ({ type: f.type, size: f.size }));
    return out;
}

/** The plain text alone, where `read()` is refused or missing. */
async function readAsyncText(): Promise<string> {
    try {
        return await navigator.clipboard.readText();
    } catch (e: unknown) {
        throw new ClipboardReadError(e);
    }
}

/** Issue #613 — insert a clipboard picture at the caret, through the
 *  insert-image path (`INSERT_IMAGE`, as large as the toolbar puts one in:
 *  `PICTURE_FIT`). One that does not decode is reported, never inserted as a
 *  placeholder. */
async function pastePicture(
    client: PasteClient,
    blob: Blob,
    opts: PasteOptions,
): Promise<Event | undefined> {
    const picture = await readPicture(blob);
    const insert = typeof picture === 'object' ? insertPictures([picture]) : undefined;
    if (!insert) {
        client.reportPasteNotes?.([{ reason: 'UNSUPPORTED_FORMAT', count: 1 }]);
        return undefined;
    }
    opts.beforePicture?.();
    return client.dispatch(insert.command, insert.transfer);
}

/** Issue #1179 - picture files copied in the file manager: together, in one undo
 *  step, as when they are dropped. */
async function pastePictureFiles(
    client: PasteClient,
    files: readonly File[],
    opts: PasteOptions,
): Promise<Event | undefined> {
    const { pictures, leftOut } = await readPictures(files);
    client.reportPasteNotes?.(leftOut);
    const insert = insertPictures(pictures);
    if (!insert) return undefined;
    opts.beforePicture?.();
    return client.dispatch(insert.command, insert.transfer);
}

/** Issue #806 — what the RTF of a copy has of the pictures its `html` only
 *  names. Those that are missing the engine counts. */
async function picturesOf(
    client: PasteClient,
    { rtf }: ReadFlavours,
    html: string,
): Promise<PastedPicture[]> {
    if (!rtf || !client.rtfPictures) return [];
    try {
        return await client.rtfPictures(rtf, html);
    } catch (e: unknown) {
        console.warn('[clipboard] the pictures of the copy cannot be read', e);
        return [];
    }
}

/** Issue #806 — the button reads a clipboard without the RTF: say what brings
 *  those pictures along, in place of what the engine says of them. */
function tellTheKey(client: PasteClient, reply: Event): Event {
    const notes = reply.type === 'SELECTION_CHANGED' ? (reply.pictures_not_pasted ?? []) : [];
    if (notes.some((n) => n.reason === 'LINKED_FILE')) {
        client.reportPasteNotes?.(
            notes.map((n) => (n.reason === 'LINKED_FILE' ? { ...n, reason: 'BY_KEY' } : n)),
        );
    }
    return reply;
}

/** Paste the system clipboard at the caret: a picture-only clipboard as a
 *  picture (issue #613), else HTML when present, else plain
 *  (`planPaste`). When `forcePlain` is true (Ctrl/Cmd+Shift+V,
 *  UX_BEHAVIOR_SPEC §V.2), the HTML path is bypassed entirely so the
 *  engine never sees any rich markup — Word's "Paste Special →
 *  Unformatted Text". Answers the reply to the command that inserted,
 *  `undefined` when none did; throws `ClipboardReadError` when the browser let
 *  nothing be read, `PasteTooLargeError` when it is too much. One command at
 *  most, and for text on `data` in the caller's own task, unless its pictures
 *  have to be read first. */
export async function paste(
    client: PasteClient,
    opts: PasteOptions = {},
): Promise<Event | undefined> {
    /* The `paste` event's own data first (synchronous, every flavour);
       else the typed async `read()`, which exposes every MIME too but is
       unavailable or permission-blocked in some browsers — fall back to
       plain-text `readText()`. */
    let flavours = readTransferFlavours(opts.data);
    /* The event of a plain paste names the text alone: there is none. */
    if (!flavours && opts.data && opts.forcePlain) return undefined;
    const onComing = (): void => opts.onComing?.();
    if (flavours) {
        onComing();
    } else {
        try {
            flavours = await readAsyncFlavours(onComing);
        } catch {
            flavours = { html: '', plain: await readAsyncText(), images: [], files: [] };
        }
    }
    const plan = planPaste(flavours, opts.forcePlain === true);
    switch (plan.kind) {
        case 'html': {
            const html = wholeCopy(plan.html);
            const media = flavours.rtf ? await picturesOf(client, flavours, html) : [];
            const pasted = client.dispatch({
                type: 'PASTE_HTML',
                html,
                ...(media.length > 0 && { media }),
            });
            return opts.data ? pasted : tellTheKey(client, await pasted);
        }
        case 'plain':
            if (plan.unformatted) opts.onUnformatted?.();
            return client.dispatch({ type: 'PASTE_PLAIN', text: plan.text });
        case 'too-much':
            throw new PasteTooLargeError();
        case 'image': {
            /* Issue #806 — of a picture copied in Word the clipboard has what
               the screen showed; the RTF has the picture, the HTML its size. */
            const { html } = flavours;
            const media = await picturesOf(client, flavours, html);
            if (media.length > 0) return client.dispatch({ type: 'PASTE_HTML', html, media });
            const blob = flavours.files[plan.index];
            return blob ? pastePicture(client, blob, opts) : undefined;
        }
        case 'image-files':
            return pastePictureFiles(
                client,
                flavours.files.filter((file) => file instanceof File),
                opts,
            );
        case 'refuse-image': {
            /* Issue #616 — said, never silently nothing. What is too large is
               named: its bound is that of a file, not that of a picture in a
               text. */
            const large = flavours.files.find((file) => file.size > MAX_PICTURE_BYTES);
            const name = large instanceof File ? large.name : 'image.png';
            const files = plan.reason === 'TOO_LARGE' ? { files: [name] } : {};
            client.reportPasteNotes?.([{ reason: plan.reason, count: 1, ...files }]);
            return undefined;
        }
        case 'none':
            return undefined;
    }
}
