/* Issue #675 — a clipboard the browser keeps to itself is an error with a name,
 * so that the user can be told, and never an unhandled rejection. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import { ClipboardReadError, paste } from './clipboard';

const denied = () => Promise.reject(new DOMException('denied', 'NotAllowedError'));
const clipboard = (read: () => Promise<unknown>, readText: () => Promise<string>): void =>
    vi.stubGlobal('navigator', { clipboard: { read, readText } });
const client = (sent: Command[] = []) => ({
    dispatch: async (cmd: Command): Promise<Event> => {
        sent.push(cmd);
        return { type: 'SELECTION_CHANGED' } as unknown as Event;
    },
});

afterEach(() => vi.unstubAllGlobals());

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

it('a plain paste whose event has no text asks the browser for nothing', async () => {
    const read = vi.fn(denied);
    clipboard(read, read);
    const nothing = { types: [], items: [], getData: () => '' } as unknown as DataTransfer;
    expect(await paste(client(), { data: nothing, forcePlain: true })).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
});
