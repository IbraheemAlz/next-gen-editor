/* Issue #675 — a clipboard the browser keeps to itself is an error with a name,
 * so that the user can be told, and never an unhandled rejection. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import { ClipboardReadError, paste } from './clipboard';

const denied = () => Promise.reject(new DOMException('denied', 'NotAllowedError'));
const clipboard = (read: () => Promise<unknown>, readText: () => Promise<string>) =>
    vi.stubGlobal('navigator', { clipboard: { read, readText } });
const client = (sent: Command[] = []) => ({
    dispatch: async (cmd: Command): Promise<Event> => {
        sent.push(cmd);
        return { type: 'SELECTION_CHANGED' } as unknown as Event;
    },
});

afterEach(() => void vi.unstubAllGlobals());

describe('paste() without a `paste` event', () => {
    it('denied: ClipboardReadError, and no command', async () => {
        clipboard(denied, denied);
        const sent: Command[] = [];
        await expect(paste(client(sent), { forcePlain: true })).rejects.toBeInstanceOf(
            ClipboardReadError,
        );
        expect(sent).toEqual([]);
    });

    it('only the text may be read: the text goes in', async () => {
        clipboard(denied, async () => 'abc');
        const sent: Command[] = [];
        await paste(client(sent));
        expect(sent).toEqual([{ type: 'PASTE_PLAIN', text: 'abc' }]);
    });

    it('an engine that fails is not the browser’s fault', async () => {
        clipboard(denied, async () => 'abc');
        const failing = { dispatch: () => Promise.reject(new Error('trapped')) };
        await expect(paste(failing)).rejects.toThrow('trapped');
    });
});

/* The keys typed meanwhile wait for data that is on its way, not for somebody
 * who does not answer (`post-order.ts`). */
describe('paste() says when what is pasted is on its way', () => {
    const items = [{ types: ['text/plain'], getType: async () => new Blob(['abc']) }];
    const browser = (state: PermissionState | undefined) => {
        let answer = (): void => {};
        const read = () => new Promise((done) => (answer = () => done(items)));
        const query =
            state === undefined
                ? () => Promise.reject(new TypeError('no such permission'))
                : async () => ({ state });
        vi.stubGlobal('navigator', { clipboard: { read }, permissions: { query } });
        return () => answer();
    };
    const turns = () => new Promise((done) => setTimeout(done, 0));

    it.each(['prompt', undefined] as const)(
        'permission %s: only when the browser has answered',
        async (state) => {
            const answer = browser(state);
            const onComing = vi.fn();
            const sent: Command[] = [];
            const pasted = paste(client(sent), { onComing });
            await turns();
            expect(onComing).not.toHaveBeenCalled();
            answer();
            await pasted;
            expect(onComing).toHaveBeenCalled();
            expect(sent).toEqual([{ type: 'PASTE_PLAIN', text: 'abc' }]);
        },
    );

    it('permission granted: while the browser still reads', async () => {
        const answer = browser('granted');
        const onComing = vi.fn();
        const pasted = paste(client(), { onComing });
        await turns();
        expect(onComing).toHaveBeenCalled();
        answer();
        await pasted;
    });

    it('a `paste` event: at once, its data is here', () => {
        const onComing = vi.fn();
        const data = {
            types: ['text/plain'],
            items: [],
            getData: () => 'abc',
        } as unknown as DataTransfer;
        void paste(client(), { data, onComing });
        expect(onComing).toHaveBeenCalledOnce();
    });
});

it('a plain paste whose event has no text asks the browser for nothing', async () => {
    const read = vi.fn(denied);
    clipboard(read, read);
    const nothing = { types: [], items: [], getData: () => '' } as unknown as DataTransfer;
    expect(await paste(client(), { data: nothing, forcePlain: true })).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
});
