import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { isWritten, selectorNames, withoutSelectors, writtenNames } from './spec-selectors.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

/** Every text file under `dir` whose name matches. */
function sources(dir, name) {
    return readdirSync(join(ROOT, dir), { recursive: true, withFileTypes: true })
        .filter((e) => e.isFile() && name.test(e.name) && !e.name.includes('.test.'))
        .map((e) => join(e.parentPath, e.name));
}

describe('the browser specs look for what the product writes', () => {
    const product = ['packages/core/src', 'packages/ui/src', 'ts/src']
        .flatMap((dir) => sources(dir, /\.(tsx?|css)$/))
        .concat(join(ROOT, 'ts/index.html'));
    const written = writtenNames(product.map((f) => readFileSync(f, 'utf8')).join('\n'));
    /* `openTab` works in a shell without a ribbon too. */
    const notYet = new Set(['nge-ribbon']);

    it('names no class or attribute that is written nowhere', () => {
        const specs = sources('ts/e2e', /\.ts$/);
        expect(specs.length).toBeGreaterThan(100);
        const dead = [];
        let seen = 0;
        for (const file of specs) {
            const text = readFileSync(file, 'utf8');
            const own = writtenNames(withoutSelectors(text));
            for (const n of selectorNames(text)) {
                seen += 1;
                if (notYet.has(n.name) || isWritten(n, written) || isWritten(n, own)) continue;
                const line = text.slice(0, n.at).split('\n').length;
                dead.push(`${file.slice(ROOT.length + 1)}:${line} ${n.kind} ${n.name}`);
            }
        }
        expect(seen).toBeGreaterThan(500);
        expect(dead, 'a check that this is gone can never fail').toEqual([]);
    });
});

describe('selectorNames', () => {
    const names = (text) => selectorNames(text).map((n) => n.name);

    it('reads classes and attributes where a string is a selector', () => {
        expect(names(`page.locator('.nge-toast .nge-toast__text')`)).toEqual([
            'nge-toast',
            'nge-toast__text',
        ]);
        expect(names('document.querySelector<HTMLElement>(".editor-viewport")!')).toEqual([
            'editor-viewport',
        ]);
        expect(names(`const INPUT = 'textarea[data-nge-hidden-input]';`)).toEqual([
            'data-nge-hidden-input',
        ]);
        expect(names(`burst(page, [{ click: '[data-nge-style="Quote"]' }])`)).toEqual([
            'data-nge-style',
        ]);
        expect(names(`openFile(page, 'a.docx'); expect(text).toBe('.txt')`)).toEqual([]);
        expect(names(`page.locator('text=report.old')`)).toEqual([]);
    });

    it('takes no value for a name and leaves half-literal names out', () => {
        expect(names(`page.locator('[data-kinds~="a.b"] > p')`)).toEqual(['data-kinds']);
        expect(names('page.locator(`.nge-tc__row--${kind} .nge-x[data-row="${n}"]`)')).toEqual([
            'nge-x',
            'data-row',
        ]);
    });
});

describe('isWritten', () => {
    const written = writtenNames(
        'class="nge-toast" class={`nge-tc__row nge-tc__row--${kind}`} td.dataset.pageIndex = i;',
    );
    const cls = (name) => isWritten({ kind: 'class', name }, written);

    it('knows whole names, composed names and dataset keys', () => {
        expect(cls('nge-toast')).toBe(true);
        expect(cls('nge-toast__item')).toBe(false);
        expect(cls('nge-tc__row--move-to')).toBe(true);
        expect(cls('nge-tc__col')).toBe(false);
        expect(isWritten({ kind: 'attribute', name: 'data-page-index' }, written)).toBe(true);
        expect(isWritten({ kind: 'attribute', name: 'data-page' }, written)).toBe(false);
    });

    it('counts what a spec puts into the page itself, not what it says about it', () => {
        const own = writtenNames(
            withoutSelectors(`el.className = 'probe'; /* .gone */ page.locator('.gone')`),
        );
        expect(isWritten({ kind: 'class', name: 'probe' }, own)).toBe(true);
        expect(isWritten({ kind: 'class', name: 'gone' }, own)).toBe(false);
    });
});
