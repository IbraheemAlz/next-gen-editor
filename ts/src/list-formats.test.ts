/* Issue #1221 - what the list menus offer, held against the two files they
 * have no import of: the engine's spelling and the manifest of the faces. */
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { planOnDemand } from '../../packages/core/src/onDemandFonts';
import { ARABIC_DIGITS, BULLETS } from '../../packages/ui/src/listFormats';

const source = (path: string): string =>
    readFileSync(fileURLToPath(new URL(`../../${path}`, import.meta.url)), 'utf8');

it('the Arabic digits are spelled as the engine spells them', () => {
    expect(source('crates/engine/src/list_format.rs')).toContain(
        `pub const ARABIC_DIGITS: &str = "${ARABIC_DIGITS}";`,
    );
});

it('no bullet would be a box on the page', () => {
    const { on_demand } = JSON.parse(source('ts/public/fonts.json'));
    const text = BULLETS.map((b) => b.text).join('');
    expect(planOnDemand({ text, emoji: '' }, on_demand, new Set()).unavailable).toBe('');
});
