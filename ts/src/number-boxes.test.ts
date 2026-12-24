/* Issues #979 / #1346 - what somebody types into a number box is what the
 * editor reads. The browser drops a comma from such a box without a word
 * ("1,5" was 15) unless its owner reads the text itself (`data-nge-typed`,
 * `numberKeys.ts`), and it calls half a number ("-") an empty text: a box
 * whose text is written back while one types lost the sign, and -5 was 5.
 * Six dialogs had that, one after the other; the next one fails here. */
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));

/** Every `<input type="number">` of the interface, as it stands in the source. */
const boxes = ['packages/ui/src/', 'packages/core/src/', 'ts/src/'].flatMap((dir) =>
    readdirSync(`${ROOT}${dir}`, { recursive: true, encoding: 'utf8' })
        .filter((file) => file.endsWith('.tsx'))
        .flatMap((file) => {
            const source = readFileSync(`${ROOT}${dir}${file}`, 'utf8');
            return [...source.matchAll(/<input\b[\s\S]*?\n?\s*\/>/g)]
                .map(([tag]) => ({ file, tag }))
                .filter(({ tag }) => tag.includes('type="number"'));
        }),
);

describe('the number boxes of the interface', () => {
    it('are found', () => {
        expect(boxes.length).toBeGreaterThan(8);
    });

    it('keep a comma and a unit as they are typed', () => {
        const drop = boxes.filter(({ tag }) => !tag.includes('data-nge-typed'));
        expect(drop.map(({ file }) => file)).toEqual([]);
    });

    it('are not written back while one types: `NumberField`, `CountField`', () => {
        const wiped = boxes.filter(({ tag }) => /\bvalue=/.test(tag) && /\bonInput=/.test(tag));
        expect(wiped.map(({ file }) => file)).toEqual([]);
    });
});
