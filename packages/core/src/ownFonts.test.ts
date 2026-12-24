/* Issue #1307 - font files of the user's own: what is kept, what is refused,
 * how they get to the engine and how they go. A "font" here is the text
 * `family|bold|italic`; the scripted engine takes nothing else for one. */
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createFontRegistry } from './createFontRegistry';
import { MAX_OWN_FONT_BYTES, OWN_AT_START_BYTES } from './ownFonts';
import { dropOwnFaces, keepOwnFace, listOwnFaces } from './ownFontStore';
import type { Command, Event } from './types';

const FONTS = [{ id: 'sans', label: 'Sans', url: 'sans.ttf' }];

function page() {
    const engine = new Map<string, string>();
    const sent: string[] = [];
    let emit: (e: Event) => void = () => undefined;
    const loaded = (id: string, face?: object) => ({ type: 'FONT_LOADED', id, face }) as Event;
    const registry = createFontRegistry({
        dispatch: async (cmd: Command) => {
            if (cmd.type !== 'LOAD_FONT') {
                sent.push(cmd.type);
                return { type: 'PONG' } as Event;
            }
            const text = new TextDecoder().decode(cmd.bytes);
            /* As a worker takes it. */
            structuredClone(cmd.bytes.buffer, { transfer: [cmd.bytes.buffer as ArrayBuffer] });
            if (cmd.id === 'sans') return loaded(cmd.id);
            if (text === '') {
                engine.delete(cmd.id);
                return loaded(cmd.id);
            }
            const [family, bold, italic] = text.split('|');
            if (italic === undefined) return { type: 'ERROR', message: 'no font' };
            engine.set(cmd.id, text);
            return loaded(cmd.id, { family, bold: bold === '1', italic: italic === '1' });
        },
        subscribe: (fn) => {
            emit = fn;
            return () => undefined;
        },
    });
    const names = (...families: string[]) =>
        emit({ type: 'MISSING_GLYPHS', text: '', emoji: '', families, styles: [] });
    return { registry, engine, sent, names, emit: (e: Event) => emit(e) };
}

const file = (name: string, content: string) => new File([content], name);
const families = (at: ReturnType<typeof page>) =>
    at.registry.own.faces().map((f) => `${f.family}${f.bold ? ' bold' : ''}`);

beforeEach(async () => {
    vi.stubGlobal(
        'fetch',
        vi.fn(async (url: string) =>
            url.endsWith('fonts.json')
                ? { ok: true, status: 200, json: async () => ({ defaults: ['sans'], fonts: FONTS }) }
                : { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(4) },
        ),
    );
    vi.stubGlobal('document', { baseURI: 'http://localhost/' });
    await dropOwnFaces((await listOwnFaces()).map((f) => f.id));
});
afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('own fonts (#1307)', () => {
    it('are one family by their names, listed and there at the next start', async () => {
        const first = page();
        const added = await first.registry.own.add([file('b.ttf', 'House|1|0'), file('a.ttf', 'House|0|0')]);
        expect(added).toEqual([
            { file: 'b.ttf', family: 'House' },
            { file: 'a.ttf', family: 'House' },
        ]);
        expect(families(first)).toEqual(['House', 'House bold']);
        expect(first.registry.groups()).toEqual([
            { label: 'Your fonts', fonts: [{ id: 'house', label: 'House' }] },
        ]);
        expect(first.registry.nameOf('house')).toBe('House');
        expect(first.registry.nameOf('sans')).toBe('sans');
        expect(first.registry.isLoaded('house')).toBe(true);
        expect(first.sent, 'painted with each').toContain('REQUEST_PAINT');

        const next = page();
        await next.registry.loadDefaults();
        expect([...next.engine.values()].sort()).toEqual(['House|0|0', 'House|1|0']);
        next.registry.reset();
        next.engine.clear();
        await next.registry.loadDefaults();
        expect(next.engine.size, 'and in the engine after a crash').toBe(2);
    });

    it('a file that is no font is refused by name, and nothing of it is kept', async () => {
        const at = page();
        const large = { name: 'c.ttf', size: MAX_OWN_FONT_BYTES + 1 } as File;
        const added = await at.registry.own.add([file('a.ttf', 'text'), large, file('b.ttf', 'Yard|0|0')]);
        expect(added.map((a) => a.problem)).toEqual(['unreadable', 'too-large', undefined]);
        expect(families(at)).toEqual(['Yard']);
        expect((await listOwnFaces()).map((f) => f.family)).toEqual(['Yard']);
    });

    it('the same face again takes the place of the first, and a removed one is gone', async () => {
        const at = page();
        await at.registry.own.add([file('a.ttf', 'House|0|0')]);
        await at.registry.own.add([file('a2.ttf', 'HOUSE|0|0')]);
        expect([...at.engine.values()]).toEqual(['HOUSE|0|0']);
        expect(await listOwnFaces()).toHaveLength(1);
        await at.registry.own.remove('HOUSE');
        expect(at.engine.size).toBe(0);
        expect(at.registry.groups()).toEqual([]);
        expect(await listOwnFaces()).toEqual([]);
    });

    it('works until the page is closed where the browser keeps nothing', async () => {
        const at = page();
        vi.spyOn(IDBObjectStore.prototype, 'put').mockImplementation(() => {
            throw new DOMException('full', 'QuotaExceededError');
        });
        const [added] = await at.registry.own.add([file('a.ttf', 'House|0|0')]);
        expect(added).toEqual({ file: 'a.ttf', family: 'House', problem: 'not-kept' });
        at.registry.reset();
        at.engine.clear();
        await at.registry.loadDefaults();
        expect([...at.engine.values()]).toEqual(['House|0|0']);
    });

    it('a large one waits until a document names it or somebody picks it', async () => {
        const face = { id: 'own:1', family: 'Big House', bold: false, italic: false };
        const text = new TextEncoder().encode('Big House|0|0');
        await keepOwnFace({ ...face, size: OWN_AT_START_BYTES + 1 }, text, []);
        const at = page();
        await at.registry.loadDefaults();
        expect(at.engine.size).toBe(0);
        expect(at.registry.stateOf('big-house')).toBe('idle');
        at.names('big-house');
        expect(await at.registry.settled()).toBe(true);
        expect(at.engine.size).toBe(1);

        const other = page();
        await other.registry.loadDefaults();
        await other.registry.bringFont('big-house');
        expect(other.engine.size).toBe(1);
        expect(other.sent.at(-1)).toBe('REQUEST_PAINT');

        /* Letters no other font has: it may be the one (#907). */
        const chinese = page();
        await chinese.registry.loadDefaults();
        chinese.emit({ type: 'MISSING_GLYPHS', text: '中', emoji: '', families: [], styles: [] });
        expect(await chinese.registry.settled()).toBe(true);
        expect(chinese.engine.size).toBe(1);
    });

    it('lists the fonts of the document first, and forgets them with it (#1306)', async () => {
        const at = page();
        await at.registry.own.add([file('a.ttf', 'House|0|0')]);
        const refused = [{ family: 'Yard', reason: 'Restricted' as const }];
        at.emit({ type: 'DOCUMENT_FONTS', families: ['House', 'Dar'], refused });
        expect(at.registry.groups()).toEqual([
            {
                label: 'In this document',
                fonts: [
                    { id: 'dar', label: 'Dar' },
                    { id: 'house', label: 'House' },
                ],
            },
        ]);
        expect(at.registry.documentFonts().refused).toEqual(refused);
        expect(at.registry.isLoaded('dar')).toBe(true);
        await at.registry.ensureFont('dar');
        at.registry.reset();
        expect(at.registry.documentFonts()).toEqual({ families: [], refused: [] });
        expect(at.registry.offers('dar')).toBe(false);
    });
});
