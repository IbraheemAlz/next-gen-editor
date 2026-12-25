import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { caseFaces, LISTED_CASES, type FaceManifest } from './case-faces';

const served = (path: string) => fileURLToPath(new URL(`../../public/${path}`, import.meta.url));
const manifest = JSON.parse(readFileSync(served('fonts.json'), 'utf8')) as FaceManifest;

describe('the faces of a picture case (issue #490)', () => {
    it('are files the shell serves', () => {
        for (const name of [...LISTED_CASES, 'hello-latin']) {
            const faces = caseFaces(name, manifest);
            expect(faces.length, name).toBeGreaterThan(0);
            for (const { url } of faces) expect(existsSync(served(url)), url).toBe(true);
        }
    });

    it('are the Latin face alone for a case nobody lists', () => {
        expect(caseFaces('glyph-a', manifest).map((f) => f.id)).toEqual(['liberation']);
    });

    it('hold every part of the emoji face where emoji are painted', () => {
        const parts = manifest.on_demand.filter((f) => f.color).map((f) => f.id);
        expect(parts.length).toBeGreaterThan(1);
        const ids = caseFaces('visible-text', manifest).map((f) => f.id);
        expect(ids.slice(-parts.length)).toEqual(parts);
    });

    it('fail loudly when the list has lost one', () => {
        expect(() => caseFaces('formulas', { fonts: [], on_demand: [] })).toThrow(/liberation/);
    });
});
