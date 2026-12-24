/* Issue #1221 - what the list menus offer, held against the two files they
 * have no import of: the engine's spelling and the manifest of the faces. */
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { planOnDemand } from '../../packages/core/src/onDemandFonts';
import { ARABIC_DIGITS, BULLETS, levelCells } from '../../packages/ui/src/listFormats';

const source = (path: string): string =>
    readFileSync(fileURLToPath(new URL(`../../${path}`, import.meta.url)), 'utf8');

it('the Arabic digits are spelled as the engine spells them', () => {
    expect(source('crates/engine/src/list_format.rs')).toContain(
        `pub const ARABIC_DIGITS: &str = "${ARABIC_DIGITS}";`,
    );
});

it('no bullet would be a box on the page', () => {
    const { on_demand } = JSON.parse(source('ts/public/fonts.json'));
    const cells = [...BULLETS, ...levelCells(true)];
    /* Letters, digits and ASCII are in the faces every document starts with. */
    const signs = cells.flatMap((cell) => cell.markers).join('');
    const text = signs.replace(/[\p{L}\p{N}\p{ASCII}]/gu, '');
    expect(text).toContain('☹');
    expect(planOnDemand({ text, emoji: '' }, on_demand, new Set()).unavailable).toBe('');
});
