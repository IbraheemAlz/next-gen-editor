/* Issue #399 - File > New is `closeDocument()`: the new document starts from
 * the host's page setup (`<EngineProvider documentDefaults>`), an explicit
 * `defaults` wins, and without either the key stays off the wire (the
 * engine's own A4). Same precedence as `openDocument`. */
import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import type { EngineHandle } from './EngineProvider';
import { formatPainterFor } from './formatPainter';
import type { Command, DocumentDefaults, Event } from './types';

const host: { defaults: DocumentDefaults | undefined } = { defaults: undefined };
const sent: Command[] = [];
const engine = {
    renderer: 'canvas2d',
    subscribe: () => () => {},
    dispatch: async (cmd: Command): Promise<Event> => {
        sent.push(cmd);
        return { type: 'PONG' };
    },
};
vi.mock('./EngineProvider', () => ({
    useEngine: () => engine,
    useDocumentDefaults: () => host.defaults,
}));

async function close(
    hostDefaults: DocumentDefaults | undefined,
    opts?: { defaults?: DocumentDefaults },
): Promise<Command | undefined> {
    const { createEditorCommands } = await import('./createEditorCommands');
    host.defaults = hostDefaults;
    sent.length = 0;
    await createRoot(async (dispose) => {
        await createEditorCommands().closeDocument(opts);
        dispose();
    });
    return sent[0];
}

const letter: DocumentDefaults = { page_size: 'Letter', widow_control: undefined };
const a4: DocumentDefaults = { page_size: 'A4', widow_control: undefined };

describe('closeDocument defaults (#399)', () => {
    it('starts the new document from the host`s page setup', async () => {
        expect(await close(letter)).toEqual({ type: 'CLOSE_DOCUMENT', defaults: letter });
    });

    it('an explicit default wins over the host`s', async () => {
        expect(await close(letter, { defaults: a4 })).toEqual({
            type: 'CLOSE_DOCUMENT',
            defaults: a4,
        });
    });

    it('leaves the key off the wire when nobody set one', async () => {
        const cmd = await close(undefined);
        expect(cmd).toEqual({ type: 'CLOSE_DOCUMENT' });
        expect(Object.keys(cmd ?? {})).toEqual(['type']);
    });
});

describe('closeDocument and the Format Painter (#995)', () => {
    it('puts a locked brush down: what it copied went with the document', async () => {
        const painter = formatPainterFor(engine as unknown as EngineHandle);
        painter.lock();
        await close(undefined);
        expect(painter.mode()).toBe('off');
    });
});
