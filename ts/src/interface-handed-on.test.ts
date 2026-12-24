/* Issue #454 — two ways past `interface-words.ts` for a text that has its Arabic:
 * the reason a save hands on as `why`, and the words in the `when` of a <Show>
 * that draws what it is given. */
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { ARABIC } from '../../packages/core/src/arabic';

const DIR = fileURLToPath(new URL('../../packages/ui/src/', import.meta.url));

/** `why: '…'` and a string in `when={…}`, not as the argument of a call. */
const WAYS = [/\bwhy:\s*'((?:[^'\\]|\\.)*)'/g, /\bwhen=\{[^{}]*?[?|&:]\s*'((?:[^'\\]|\\.)*)'/g];

it('hands no English on that has its Arabic', () => {
    const files = readdirSync(DIR).filter((file) => /(?<!\.test)\.tsx?$/.test(file));
    expect(files.length).toBeGreaterThan(100);
    const bare = files.flatMap((file) => {
        const source = readFileSync(`${DIR}${file}`, 'utf8');
        return WAYS.flatMap((way) => [...source.matchAll(way)])
            .filter(([, text]) => text !== undefined && text in ARABIC)
            .map(([, text]) => `${file}: ${text}`);
    });
    expect(bare).toEqual([]);
});
