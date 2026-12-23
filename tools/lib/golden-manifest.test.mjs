import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
    compareCases,
    listGoldens,
    manifestProblems,
    parseManifest,
    readManifest,
} from './golden-manifest.mjs';

const dirs = [];
function tmp() {
    const d = mkdtempSync(join(tmpdir(), 'golden-manifest-'));
    dirs.push(d);
    return d;
}
afterEach(() => {
    while (dirs.length) rmSync(dirs.pop(), { recursive: true, force: true });
});

describe('parseManifest (issue #698)', () => {
    const ok = { canvas2d: ['a', 'b-c'], vello: ['a'] };

    it('accepts a well-formed manifest', () => {
        expect(parseManifest(ok)).toEqual(ok);
    });

    it('refuses a manifest that cannot be trusted', () => {
        expect(() => parseManifest(null)).toThrow(/object/);
        expect(() => parseManifest([])).toThrow(/object/);
        expect(() => parseManifest({ canvas2d: ['a'] })).toThrow(/"vello" must be an array/);
        expect(() => parseManifest({ ...ok, vello: 'a' })).toThrow(/"vello" must be an array/);
        expect(() => parseManifest({ ...ok, canvas2d: ['A_b'] })).toThrow(/invalid case name/);
        expect(() => parseManifest({ ...ok, canvas2d: ['a', 'a'] })).toThrow(/twice/);
        expect(() => parseManifest({ canvas2d: [], vello: [] })).toThrow(/empty farm/);
    });
});

describe('compareCases / manifestProblems', () => {
    it('an exact match has no problems', () => {
        const r = compareCases(['a', 'b'], ['b', 'a']);
        expect(r).toEqual({ missing: [], unlisted: [], present: ['a', 'b'] });
        expect(manifestProblems('canvas2d', 'golden', r)).toEqual([]);
    });

    it('a deleted or renamed golden is MISSING and its new name UNLISTED', () => {
        const r = compareCases(['a', 'b', 'c'], ['a', 'c2', 'b']);
        expect(r.missing).toEqual(['c']);
        expect(r.unlisted).toEqual(['c2']);
        const p = manifestProblems('canvas2d', 'golden', r);
        expect(p).toHaveLength(2);
        expect(p[0]).toContain('golden missing for expected case "c"');
        expect(p[1]).toContain('"c2"');
    });

    it('an empty directory is never a pass', () => {
        const r = compareCases(['a', 'b'], []);
        const p = manifestProblems('vello', 'golden/vello', r);
        expect(p.some((l) => l.includes('empty run is not a pass'))).toBe(true);
        expect(p.filter((l) => l.includes('golden missing'))).toHaveLength(2);
    });
});

describe('listGoldens / readManifest', () => {
    it('lists only .png files directly in the directory, sorted; a missing dir is empty', () => {
        const d = tmp();
        writeFileSync(join(d, 'b.png'), '');
        writeFileSync(join(d, 'a.png'), '');
        writeFileSync(join(d, 'notes.txt'), '');
        mkdirSync(join(d, 'vello'));
        writeFileSync(join(d, 'vello', 'z.png'), '');
        expect(listGoldens(d)).toEqual(['a', 'b']);
        expect(listGoldens(join(d, 'nope'))).toEqual([]);
    });

    it('reads a manifest file and refuses a missing one', () => {
        const d = tmp();
        const f = join(d, 'm.json');
        writeFileSync(f, JSON.stringify({ canvas2d: ['a'], vello: [] }));
        expect(readManifest(f)).toEqual({ canvas2d: ['a'], vello: [] });
        expect(() => readManifest(join(d, 'absent.json'))).toThrow(/manifest missing/);
    });
});

describe('the committed tools/visual-diff manifest matches the goldens on disk', () => {
    it('every expected case has a golden and every golden is expected, per renderer', () => {
        const root = join(import.meta.dirname, '..', 'visual-diff');
        const manifest = readManifest(join(root, 'expected-cases.json'));
        for (const [renderer, dir] of [
            ['canvas2d', join(root, 'golden')],
            ['vello', join(root, 'golden', 'vello')],
        ]) {
            const r = compareCases(manifest[renderer], listGoldens(dir));
            expect(manifestProblems(renderer, dir, r)).toEqual([]);
        }
    });
});
