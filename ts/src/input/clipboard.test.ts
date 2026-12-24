/* Issue #650 - the asynchronous cut deletes what it COPIED.
 *
 * `cut()` posts GET_SELECTION_AS_CLIPBOARD, awaits the system clipboard
 * write, then deletes. It used to send DELETE_AT_CARET, which acts on the
 * engine's LIVE selection: a click (or a keystroke) that reached the worker
 * while the write was pending moved that selection, so the cut deleted the
 * character before the click and left the copied text in place. Now the
 * delete is planned from what was posted in between (`sentWrites`) and the
 * range the copy reported. A fake client stands in for the worker; the
 * clipboard is stubbed, and "the user clicks during the write" is a
 * selection-moving command counted while the write is pending. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event, LogicalRange } from '../engine/types';
import type { SentWrites } from '../engine/engine-client';
import { ClipboardWriteError, CutNotDeletedError, cut, paste, planCutDelete } from './clipboard';

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});
const RANGE = { start: pos(0, 6), end: pos(0, 11) } as unknown as LogicalRange;

class FakeClient {
    sent: Command[] = [];
    writes: SentWrites = { selection: 0, document: 0, generation: 1 };
    payload: Record<string, unknown> = {
        type: 'CLIPBOARD_PAYLOAD',
        plain: 'bravo',
        html: '<p>bravo</p>',
        docx_fragment: new Uint8Array(0),
        range: RANGE,
    };
    get sentWrites(): SentWrites {
        return { ...this.writes };
    }
    /** The reply to the delete (`ERROR` = the engine refused it). */
    deleteReply: Record<string, unknown> = { type: 'SELECTION_CHANGED' };
    async dispatch(cmd: Command): Promise<Event> {
        this.sent.push(cmd);
        if (cmd.type === 'GET_SELECTION_AS_CLIPBOARD') return this.payload as unknown as Event;
        return this.deleteReply as unknown as Event;
    }
    /** What the shell posts while the clipboard write is pending. */
    userClicks(): void {
        this.writes.selection += 1;
    }
    userTypes(): void {
        this.writes.selection += 1;
        this.writes.document += 1;
    }
    deletes(): Command[] {
        return this.sent.filter((c) => c.type !== 'GET_SELECTION_AS_CLIPBOARD');
    }
}

let client: FakeClient;
let written: string[];
/** Runs while the (stubbed) clipboard write is pending. */
let duringWrite: () => void;
let blockWrites: boolean;

beforeEach(() => {
    client = new FakeClient();
    written = [];
    duringWrite = () => undefined;
    blockWrites = false;
    vi.stubGlobal('document', {
        hasFocus: () => true,
        querySelector: () => null,
        activeElement: null,
        body: {},
    });
    vi.stubGlobal(
        'ClipboardItem',
        class {
            constructor(readonly items: Record<string, Blob>) {}
        },
    );
    const write = async (text: string): Promise<void> => {
        await Promise.resolve();
        duringWrite();
        if (blockWrites) throw new DOMException('Document is not focused.', 'NotAllowedError');
        written.push(text);
    };
    vi.stubGlobal('navigator', {
        clipboard: {
            write: async (items: Array<{ items: Record<string, Blob> }>) =>
                write(await items[0]!.items['text/plain']!.text()),
            writeText: write,
        },
    });
});

describe('planCutDelete', () => {
    const at = (selection: number, document: number, generation = 1): SentWrites => ({
        selection,
        document,
        generation,
    });

    it('nothing posted in between: the live selection is the copied one', () => {
        expect(planCutDelete(at(3, 1), at(3, 1), RANGE)).toEqual({ kind: 'live' });
        expect(planCutDelete(at(3, 1), at(3, 1), undefined)).toEqual({ kind: 'live' });
    });

    it('only the selection moved: delete the copied range', () => {
        expect(planCutDelete(at(3, 1), at(5, 1), RANGE)).toEqual({ kind: 'range', range: RANGE });
    });

    it('the document changed, the copy has no explicit range, or the worker respawned: stale', () => {
        expect(planCutDelete(at(3, 1), at(4, 2), RANGE)).toEqual({ kind: 'stale' });
        expect(planCutDelete(at(3, 1), at(4, 1), undefined)).toEqual({ kind: 'stale' });
        expect(planCutDelete(at(3, 1), at(3, 1, 2), RANGE)).toEqual({ kind: 'stale' });
    });
});

describe('cut()', () => {
    it('with nothing in between, writes the clipboard then deletes the live selection', async () => {
        await cut(client);
        expect(written).toEqual(['bravo']);
        expect(client.deletes()).toEqual([
            { type: 'DELETE_AT_CARET', forward: false, by_word: false },
        ]);
    });

    it('a click during the clipboard write: deletes exactly the copied range, not the clicked text', async () => {
        duringWrite = () => client.userClicks();
        await cut(client);
        expect(written).toEqual(['bravo']);
        expect(client.deletes()).toEqual([{ type: 'DELETE_RANGE', range: RANGE }]);
    });

    it('a range delete the engine refuses (a header became the edited story meanwhile) is reported', async () => {
        duringWrite = () => client.userClicks();
        client.deleteReply = { type: 'ERROR', message: 'DeleteRange: body only' };
        await expect(cut(client)).rejects.toBeInstanceOf(CutNotDeletedError);
        expect(client.deletes()).toEqual([{ type: 'DELETE_RANGE', range: RANGE }]);
    });

    it('typing during the clipboard write: deletes nothing and says so (the copy landed)', async () => {
        duringWrite = () => client.userTypes();
        await expect(cut(client)).rejects.toBeInstanceOf(CutNotDeletedError);
        expect(written).toEqual(['bravo']);
        expect(client.deletes()).toEqual([]);
    });

    it('a story / cell-rectangle copy (no explicit range) whose selection moved deletes nothing', async () => {
        delete client.payload.range;
        duringWrite = () => client.userClicks();
        await expect(cut(client)).rejects.toBeInstanceOf(CutNotDeletedError);
        expect(client.deletes()).toEqual([]);
    });

    it('write-before-delete still holds: a blocked write deletes nothing', async () => {
        blockWrites = true;
        await expect(cut(client)).rejects.toBeInstanceOf(ClipboardWriteError);
        expect(client.deletes()).toEqual([]);
    });

    it('an empty selection copies and deletes nothing', async () => {
        /* An empty selection answers an empty plain text AND HTML (a
           picture-only copy has an empty plain text but is a copy, #579). */
        client.payload.plain = '';
        client.payload.html = '';
        await cut(client);
        expect(written).toEqual([]);
        expect(client.deletes()).toEqual([]);
    });
});

/* Issue #789 - a paste over a selected picture: what it replaces is selected
 * right before the command that inserts, in the same task. */
describe('paste() with `replacing` (#789)', () => {
    const transfer = (flavours: Record<string, string>): DataTransfer =>
        ({
            types: Object.keys(flavours),
            items: [],
            getData: (t: string) => flavours[t] ?? '',
        }) as unknown as DataTransfer;
    const run = (flavours: Record<string, string>, forcePlain = false) => {
        const order: string[] = [];
        const done = paste(
            {
                dispatch: async (cmd: Command) => {
                    order.push(cmd.type);
                    return { type: 'SELECTION_CHANGED' } as unknown as Event;
                },
            },
            {
                data: transfer(flavours),
                forcePlain,
                replacing: () => {
                    order.push('replacing');
                    return undefined;
                },
            },
        );
        return { order, done };
    };

    it('runs in the same task as the insert, just ahead of it', async () => {
        for (const [flavours, plain, command] of [
            [{ 'text/plain': 'x' }, false, 'PASTE_PLAIN'],
            [{ 'text/plain': 'x', 'text/html': '<p>x</p>' }, false, 'PASTE_HTML'],
            [{ 'text/plain': 'x', 'text/html': '<p>x</p>' }, true, 'PASTE_PLAIN'],
        ] as const) {
            const { order, done } = run(flavours, plain);
            expect(order, 'before anything was awaited').toEqual(['replacing', command]);
            await done;
            expect(order).toHaveLength(2);
        }
    });

    it('is not called when there is nothing to paste: the picture stays', async () => {
        const { order, done } = run({ 'text/plain': '' });
        await done;
        expect(order).toEqual([]);
    });
});
