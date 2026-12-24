/* Issue #616 - wording of a paste's left-behind pictures
 * (`lastPasteNotes()`), and the reactive signal itself (fed by the
 * `SELECTION_CHANGED.pictures_not_pasted` of a paste reply and by the
 * client's own picture paste, #613). The signal half drives
 * `createEditorState` against a scripted engine handle (`useEngine`
 * mocked: `EngineProvider.tsx` is JSX the node-side vitest does not
 * compile). */
import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import type { Event, PictureNotPasted, PictureSkipReason } from './types';
import { describePictureNotPasted, pasteNotices, pictureNotPastedCount } from './pasteNotes';

const note = (reason: PictureSkipReason, count: number): PictureNotPasted => ({ reason, count });

describe('describePictureNotPasted (#616)', () => {
    it('words every reason, singular and plural', () => {
        expect(describePictureNotPasted(note('TOO_LARGE', 1))).toBe(
            '1 picture is larger than 16 MiB, too large to paste.',
        );
        expect(describePictureNotPasted(note('TOO_LARGE', 2))).toContain('2 pictures are larger');
        expect(describePictureNotPasted(note('UNSUPPORTED_FORMAT', 1))).toContain(
            'only PNG, JPEG, GIF and WebP',
        );
        expect(describePictureNotPasted(note('WEB_ADDRESS', 3))).toBe(
            '3 pictures were only linked to a web address; the editor does not download pictures from the web.',
        );
        expect(describePictureNotPasted(note('LINKED_FILE', 1))).toContain(
            '1 picture was only linked to a file',
        );
        expect(describePictureNotPasted(note('NO_DATA', 1))).toBe(
            '1 picture carried no picture data.',
        );
        expect(describePictureNotPasted(note('DRAWING', 2))).toBe(
            '2 drawings are of a kind that cannot be copied yet (SmartArt, an embedded object); only the text was pasted.',
        );
        expect(describePictureNotPasted(note('TEXT_ONLY', 1))).toBe(
            '1 picture cannot stand in a form field that holds only text.',
        );
    });
});

describe('pictureNotPastedCount / pasteNotices (#616)', () => {
    it('a paste that brought every picture warrants no notice', () => {
        expect(pasteNotices([])).toEqual([]);
        expect(pictureNotPastedCount([])).toBe(0);
    });

    it('is ONE paste-notes notice with one line per reason', () => {
        const notes = [note('TOO_LARGE', 1), note('WEB_ADDRESS', 2)];
        expect(pictureNotPastedCount(notes)).toBe(3);
        const [n, ...rest] = pasteNotices(notes);
        expect(rest).toEqual([]);
        expect(n?.kind).toBe('paste-notes');
        expect(n?.title).toBe('3 pictures were not pasted');
        expect(n?.lines).toEqual(notes.map(describePictureNotPasted));
        expect(pasteNotices([note('NO_DATA', 1)])[0]?.title).toBe('1 picture was not pasted');
        expect(n?.action).toContain('Insert \u2192 Image');
    });

    it('calls a drawing a drawing (#968)', () => {
        const [one] = pasteNotices([note('DRAWING', 1)]);
        expect(one?.title).toBe('1 drawing was not pasted');
        expect(one?.action).toBe('To move a drawing inside its document, cut it and paste it.');
        const [both] = pasteNotices([note('NO_DATA', 1), note('DRAWING', 1)]);
        expect(both?.title).toBe('2 pictures and drawings were not pasted');
        expect(both?.action).toContain('Insert \u2192 Image.');
        expect(both?.action).toContain('cut it and paste it.');
    });
});

describe('a text box where none can stand (#1084)', () => {
    it('is a text box, and says where it can go', () => {
        const [one] = pasteNotices([note('TEXT_BOX', 1)]);
        expect(one?.title).toBe('1 text box was not pasted');
        expect(one?.lines).toEqual([
            '1 text box cannot stand in a footnote, an endnote or another text box; only the text was pasted.',
        ]);
        expect(one?.action).toContain('a header or a footer');
        const [all] = pasteNotices([note('TEXT_BOX', 2), note('DRAWING', 1), note('NO_DATA', 1)]);
        expect(all?.title).toBe('4 pictures, drawings and text boxes were not pasted');
    });
});

/* ---- createEditorState().lastPasteNotes() ------------------------------ */

const listeners: Array<(e: Event) => void> = [];
const pasteListeners: Array<(n: PictureNotPasted[]) => void> = [];
const fakeEngine = {
    renderer: 'canvas2d',
    subscribe(fn: (e: Event) => void): () => void {
        listeners.push(fn);
        return () => {};
    },
    onPasteNotes(fn: (n: PictureNotPasted[]) => void): () => void {
        pasteListeners.push(fn);
        return () => {};
    },
};
vi.mock('./EngineProvider', () => ({ useEngine: () => fakeEngine }));

const emit = (e: unknown): void => {
    for (const l of listeners) l(e as Event);
};
const selection = (extra: Record<string, unknown> = {}): unknown => ({
    type: 'SELECTION_CHANGED',
    range: { start: {}, end: {} },
    caret: { x: 0, y: 0, w: 1, h: 10 },
    rects: [],
    ...extra,
});

describe('createEditorState().lastPasteNotes (#616)', () => {
    it('follows paste replies and the client report; other replies keep it; a new document clears it', async () => {
        const { createEditorState } = await import('./createEditorState');
        const dispose = createRoot((d) => {
            const state = createEditorState();
            expect(state.lastPasteNotes()).toEqual([]);

            emit(selection({ pictures_not_pasted: [note('WEB_ADDRESS', 2)] }));
            expect(state.lastPasteNotes()).toEqual([note('WEB_ADDRESS', 2)]);
            const first = state.lastPasteNotes();

            /* A caret move (no field) keeps the notice. */
            emit(selection());
            expect(state.lastPasteNotes()).toBe(first);

            /* The same report again is a NEW array (a dismissed notice
               keyed on identity shows again). */
            emit(selection({ pictures_not_pasted: [note('WEB_ADDRESS', 2)] }));
            expect(state.lastPasteNotes()).toEqual([note('WEB_ADDRESS', 2)]);
            expect(state.lastPasteNotes()).not.toBe(first);

            /* The client's own picture paste (#613) reports through the
               same signal. */
            for (const l of pasteListeners) l([note('TOO_LARGE', 1)]);
            expect(state.lastPasteNotes()).toEqual([note('TOO_LARGE', 1)]);

            emit({ type: 'DOCUMENT_LOADED', paragraph_count: 1 });
            expect(state.lastPasteNotes()).toEqual([]);
            emit(selection({ pictures_not_pasted: [note('LINKED_FILE', 1)] }));
            emit({ type: 'DOCUMENT_CLOSED' });
            expect(state.lastPasteNotes()).toEqual([]);
            return d;
        });
        dispose();
    });
});

/* Issue #837 - this browser keeps such a picture beside the clipboard. */
describe('a picture the clipboard had no room for', () => {
    it('says that it is not here, and what brings it back', () => {
        expect(describePictureNotPasted({ reason: 'NOT_KEPT', count: 1 })).toBe(
            '1 picture is too large for the clipboard, and this browser has no copy of it (it ' +
                'keeps none from a document with a password). Copy it again in this browser, then paste.',
        );
        expect(describePictureNotPasted({ reason: 'NOT_KEPT', count: 2 })).toBe(
            '2 pictures are too large for the clipboard, and this browser has no copy of them (it ' +
                'keeps none from a document with a password). Copy them again in this browser, then paste.',
        );
    });

    it('says when the document has no room for it', () => {
        expect(describePictureNotPasted({ reason: 'NO_ROOM', count: 3 })).toBe(
            '3 pictures would make the document too large to be opened again ' +
                '(all its pictures together may have 112 MiB).',
        );
    });
});
