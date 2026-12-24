import { describe, expect, it } from 'vitest';
import type { DocFormat, Event } from '@nge/core';
import { createDocumentSaves } from './documentSaves';

/* Issue #976 - a save and an export under way at once: each answer becomes its
 * own file. */

const WORD = 'the Word file';
const HTML = '<!DOCTYPE html><p>text</p>';

interface SavedFile {
    name: string;
    mime: string;
    text: string;
}

/** An engine that answers in order when told to: first the request, then every
 *  listener, as the client does. */
function rig() {
    const files: SavedFile[] = [];
    const waiting: { resolve(evt: Event): void; reject(e: Error): void }[] = [];
    const save = () =>
        new Promise<Event>((resolve, reject) => waiting.push({ resolve, reject }));
    let name = 'report';
    const saves = createDocumentSaves({
        save,
        download: (bytes, mime, filename) =>
            files.push({ name: filename, mime, text: new TextDecoder().decode(bytes) }),
        stem: () => name,
    });
    return {
        saves,
        files,
        /** Ctrl+S: the answer is only heard by the listener. */
        ctrlS: () => void save().catch(() => {}),
        rename: (to: string) => (name = to),
        answer: async (text: string, format: DocFormat = 'docx') => {
            const bytes = new TextEncoder().encode(text);
            const evt = { type: 'DOCUMENT_SAVED', bytes, size: bytes.length, format } as const;
            waiting.shift()!.resolve(evt);
            const taken = saves.onSaved(evt);
            await Promise.resolve();
            return taken;
        },
        restart: () => waiting.shift()!.reject(new Error('the worker restarted')),
        refuse: () => waiting.shift()!.resolve({ type: 'ERROR', message: 'no' } as Event),
    };
}

describe('createDocumentSaves', () => {
    it('keeps a slow save and the export asked for behind it apart', async () => {
        const r = rig();
        r.ctrlS();
        const exported = r.saves.exportAs('html');
        expect(await r.answer(WORD)).toBe(true);
        expect(await r.answer(HTML, 'html'), 'its own request takes it').toBe(false);
        await exported;
        expect(r.files.map((f) => [f.name, f.text])).toEqual([
            ['report.docx', WORD],
            ['report.html', HTML],
        ]);
        expect(r.files[0]?.mime).toContain('wordprocessingml');
        expect(r.files[1]?.mime).toBe('text/html;charset=utf-8');
    });

    it('does not remember an export the editor restarted under', async () => {
        const r = rig();
        const exported = r.saves.exportAs('html');
        r.restart();
        await expect(exported).rejects.toThrow('restarted');
        r.ctrlS();
        await r.answer(WORD);
        expect(r.files.map((f) => f.name)).toEqual(['report.docx']);
    });

    it('saves nothing for a refused export, and names a file as it was when asked for', async () => {
        const r = rig();
        const refused = r.saves.exportAs('plain_text');
        r.refuse();
        expect(await refused, 'the caller says why').toMatchObject({ type: 'ERROR' });
        expect(r.files).toEqual([]);

        const exported = r.saves.exportAs('plain_text');
        r.rename('another');
        await r.answer('plain text', 'plain_text');
        await exported;
        expect(r.files).toEqual([
            { name: 'report.txt', mime: 'text/plain;charset=utf-8', text: 'plain text' },
        ]);
    });

    it('a Word file has the ending of what it is (#1193)', async () => {
        const r = rig();
        for (const format of ['docx', 'dotx', 'docm', 'dotm'] as const) {
            r.ctrlS();
            await r.answer(WORD, format);
        }
        expect(r.files.map((f) => f.name)).toEqual([
            'report.docx',
            'report.dotx',
            'report.docm',
            'report.dotm',
        ]);
        expect(r.files[1]?.mime).toContain('wordprocessingml.template');
        expect(new Set(r.files.map((f) => f.mime)).size).toBe(4);
    });
});
