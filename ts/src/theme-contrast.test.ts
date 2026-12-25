/* Issue #684 - WCAG contrast of the colour tokens in `theme.css`, computed
 * from the hex values (no browser). `--nge-color-warning` (#d97706, 3.2 : 1)
 * and `--nge-color-success` (#16a34a, 3.3 : 1) fail AA as text, and the
 * "Engine pending" badge - the Honest-UX reason a control is disabled - was
 * set in the first. They are FILL / BORDER colours now; text and
 * white-on-colour take the text-grade tokens, and this test pins:
 *
 *   1. every text / background pair the shelf uses is >= 4.5 : 1 (or 3 : 1
 *      for the non-text boundaries), computed from the live token values;
 *   2. every colour token has a declared role, and a role that carries text
 *      appears in a checked pair - a new token cannot skip the audit;
 *   3. no stylesheet sets `color` / `background` from a decor-only token.
 *
 * Source scan on purpose: the vitest harness has no DOM. */
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

/* The shelf's stylesheets live in `packages/ui/src` (this test sits in `ts/`
   beside `protection-coverage.test.ts`, which scans the same directory: the
   `ts` project carries the node typings, `@nge/ui` has none). */
const DIR = fileURLToPath(new URL('../../packages/ui/src/', import.meta.url));

const stripComments = (css: string): string => css.replace(/\/\*[\s\S]*?\*\//g, '');

type Tokens = ReadonlyMap<string, string>;

/** Token name (`--nge-color-bg`) -> its declared value, of the rule in
 *  theme.css whose selector starts with `selector`. */
function readTokens(selector: string): Tokens {
    const css = stripComments(readFileSync(`${DIR}theme.css`, 'utf8')).replace(/@import[^;]*;/g, '');
    const block = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find((m) =>
        m[1]!.trim().startsWith(selector),
    );
    const tokens = new Map<string, string>();
    for (const m of (block?.[2] ?? '').matchAll(/(--nge-color-[a-z0-9-]+)\s*:\s*([^;]+);/g)) {
        tokens.set(m[1]!, m[2]!.trim());
    }
    return tokens;
}

interface Rgba {
    r: number;
    g: number;
    b: number;
    a: number;
}

function parseColor(value: string): Rgba {
    const hex = /^#([0-9a-f]{6})$/i.exec(value);
    if (hex) {
        const v = parseInt(hex[1]!, 16);
        return { r: (v >> 16) & 255, g: (v >> 8) & 255, b: v & 255, a: 1 };
    }
    const rgba = /^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*(?:,\s*([\d.]+)\s*)?\)$/i.exec(value);
    if (rgba) {
        return { r: +rgba[1]!, g: +rgba[2]!, b: +rgba[3]!, a: rgba[4] === undefined ? 1 : +rgba[4] };
    }
    throw new Error(`unsupported colour value: ${value}`);
}

/** `fg` composited over the opaque `bg`. */
function over(fg: Rgba, bg: Rgba): Rgba {
    const mix = (f: number, b: number) => f * fg.a + b * (1 - fg.a);
    return { r: mix(fg.r, bg.r), g: mix(fg.g, bg.g), b: mix(fg.b, bg.b), a: 1 };
}

/** WCAG relative luminance. */
function luminance(c: Rgba): number {
    const lin = (v: number) => {
        const s = v / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

function contrast(a: Rgba, b: Rgba): number {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
    return (hi + 0.05) / (lo + 0.05);
}

const LIGHT = readTokens(':root,');
/** What the dark set names itself (issue #863). */
const DARK_OWN = readTokens(":root[data-nge-theme='dark']");
const DARK: Tokens = new Map([...LIGHT, ...DARK_OWN]);

/** A colour operand: a token (`bg`), or a literal hex / rgba. */
function resolve(tokens: Tokens, operand: string): Rgba {
    const value = tokens.get(`--nge-color-${operand}`);
    if (value !== undefined) return parseColor(value);
    return parseColor(operand);
}

/* Roles. `ground` = a background text sits on; `text` = a colour set as text
   (so it must clear 4.5 : 1 on the grounds it is used on); `fill` = a solid
   background under text (`on-primary` / `bg` text must clear 4.5 : 1 on it);
   `tint` = a translucent badge background; `decor` = borders and strokes
   only (3 : 1 against the ground, NEVER `color` / `background`); `overlay` =
   translucent canvas overlays that carry no text. */
type Role = 'ground' | 'text' | 'fill' | 'tint' | 'decor' | 'overlay' | 'page';
const ROLES: Record<string, Role> = {
    bg: 'ground',
    surface: 'ground',
    'surface-alt': 'ground',
    border: 'decor',
    'border-strong': 'decor',
    text: 'text',
    'text-muted': 'text',
    primary: 'text',
    'primary-hover': 'fill',
    'on-primary': 'text',
    'primary-tint': 'tint',
    pressed: 'ground',
    'pressed-edge': 'decor',
    danger: 'text',
    'danger-tint': 'tint',
    success: 'decor',
    'success-text': 'text',
    'success-tint': 'tint',
    warning: 'decor',
    'warning-text': 'text',
    'warning-solid': 'fill',
    'warning-tint': 'tint',
    'accent-ins': 'decor',
    'accent-del': 'text',
    'accent-move': 'text',
    'comment-bg': 'ground',
    'comment-card-active': 'ground',
    'comment-edge': 'overlay',
    'comment-highlight': 'page',
    'comment-highlight-edge': 'page',
    'comment-highlight-active': 'page',
    'comment-highlight-resolved': 'page',
    'find-highlight': 'page',
    'find-current': 'page',
    'find-current-edge': 'page',
    backdrop: 'overlay',
    desk: 'overlay',
};

const GROUNDS = ['bg', 'surface', 'surface-alt'];
interface Pair {
    fg: string;
    /** The backgrounds `fg` is read on; a translucent one is composited over
     *  each of `GROUNDS`. */
    on: string[];
    min: number;
    where: string;
    /** The opaque grounds a translucent `on` is composited over; default:
     *  all of `GROUNDS`. A pair names the narrower set only where the
     *  stylesheet fixes it (the Accept hover tint sits on the sidebar's
     *  white). */
    over?: string[];
}

const PAIRS: Pair[] = [
    { fg: 'text', on: [...GROUNDS, 'pressed', 'comment-bg', 'comment-card-active'], min: 4.5, where: 'body text' },
    { fg: 'text-muted', on: GROUNDS, min: 4.5, where: 'hints, shortcuts, headings' },
    { fg: 'primary', on: GROUNDS, min: 4.5, where: 'primary-coloured icons / links' },
    { fg: 'primary', on: ['primary-tint'], over: ['bg'], min: 4.5, where: 'the chosen one of a radio group' },
    { fg: 'danger', on: ['bg'], min: 4.5, where: 'error banners and messages' },
    { fg: 'danger', on: ['danger-tint'], over: ['bg'], min: 4, where: 'the hover of a delete / reject button' },
    { fg: 'accent-del', on: ['bg'], min: 4.5, where: 'tracked-deletion label' },
    { fg: 'accent-move', on: ['bg'], min: 4.5, where: 'tracked-move label' },
    { fg: 'success-text', on: GROUNDS, min: 4.5, where: 'insertion label' },
    { fg: 'success-text', on: ['success-tint'], over: ['bg'], min: 4.5, where: 'Accept hover in the review sidebar' },
    { fg: 'warning-text', on: [...GROUNDS, 'warning-tint'], min: 4.5, where: '"Engine pending" badge, HUD / hint text' },
    { fg: 'on-primary', on: ['primary', 'primary-hover', 'danger', 'warning-solid'], min: 4.5, where: 'text on a solid fill (active buttons, trap header)' },
    { fg: 'bg', on: ['warning-solid'], min: 4.5, where: 'banner / toast icon glyph' },
    /* Non-text boundaries (WCAG 1.4.11). */
    { fg: 'warning', on: ['bg'], min: 3, where: 'badge border' },
    { fg: 'success', on: ['bg'], min: 3, where: 'success border' },
    { fg: 'accent-ins', on: ['bg'], min: 3, where: 'insertion stripe' },
    { fg: 'pressed-edge', on: ['bg'], min: 3, where: 'the edge of a switch that is on' },
];

describe('theme.css colour tokens (issue #684)', () => {
    it('reads the tokens it audits', () => {
        for (const name of ['bg', 'warning', 'warning-text', 'success-text']) {
            expect(LIGHT.has(`--nge-color-${name}`), name).toBe(true);
            expect(DARK_OWN.has(`--nge-color-${name}`), `dark ${name}`).toBe(true);
        }
    });

    for (const [theme, tokens] of [
        ['light', LIGHT],
        ['dark', DARK],
    ] as const) {
        for (const pair of PAIRS) {
            for (const bg of pair.on) {
                it(`${theme}: ${pair.fg} on ${bg} is >= ${pair.min} : 1 (${pair.where})`, () => {
                    const fg = resolve(tokens, pair.fg);
                    const back = resolve(tokens, bg);
                    const grounds = back.a < 1 ? (pair.over ?? GROUNDS) : [undefined];
                    for (const g of grounds) {
                        const ground = g === undefined ? undefined : resolve(tokens, g);
                        const solid = ground === undefined ? back : over(back, ground);
                        const ratio = contrast(over(fg, solid), solid);
                        expect(
                            ratio,
                            `${pair.fg} on ${bg}${g === undefined ? '' : ` over ${g}`} = ${ratio.toFixed(2)}`,
                        ).toBeGreaterThanOrEqual(pair.min);
                    }
                });
            }
        }
    }

    it('the failing originals stay failing: the fix is the new tokens, not a relaxed bar', () => {
        const white = resolve(LIGHT, '#ffffff');
        expect(contrast(resolve(LIGHT, 'warning'), white)).toBeLessThan(4.5);
        expect(contrast(resolve(LIGHT, 'success'), white)).toBeLessThan(4.5);
    });

    it('the dark set leaves out only what lies on the page (issue #863)', () => {
        const missing = [...LIGHT.keys()]
            .filter((name) => !DARK_OWN.has(name))
            .map((name) => name.replace('--nge-color-', ''));
        expect(missing.filter((name) => ROLES[name] !== 'page')).toEqual([]);
        expect([...DARK_OWN.keys()].filter((name) => !LIGHT.has(name))).toEqual([]);
    });

    it('every colour token declares a role', () => {
        const declared = [...LIGHT.keys()].map((k) => k.replace('--nge-color-', '')).sort();
        expect(declared).toEqual(Object.keys(ROLES).sort());
    });

    it('a text / fill / ground token appears in a checked pair', () => {
        const inPairs = new Set<string>();
        for (const p of PAIRS) {
            inPairs.add(p.fg);
            for (const bg of p.on) inPairs.add(bg);
        }
        for (const [name, role] of Object.entries(ROLES)) {
            if (role === 'text' || role === 'fill' || role === 'ground' || role === 'tint') {
                expect(inPairs.has(name), `${name} (${role}) has no contrast pair`).toBe(true);
            }
        }
    });
});

describe('stylesheets never set text or fill from a decor-only token (issue #684)', () => {
    const decor = Object.entries(ROLES)
        .filter(([, role]) => role === 'decor')
        .map(([name]) => name)
        .filter((name) => !['border', 'border-strong'].includes(name));

    const files = readdirSync(DIR).filter((f) => f.endsWith('.css') && f !== 'theme.css');

    it('finds the shelf stylesheets', () => {
        expect(files.length).toBeGreaterThan(20);
    });

    for (const file of files) {
        it(`${file}`, () => {
            const css = stripComments(readFileSync(`${DIR}${file}`, 'utf8'));
            const offenders: string[] = [];
            for (const m of css.matchAll(/([a-z-]+)\s*:\s*([^;{}]+);/g)) {
                const prop = m[1]!;
                const value = m[2]!;
                for (const name of decor) {
                    if (!new RegExp(`var\\(--nge-color-${name}\\s*[,)]`).test(value)) continue;
                    /* Borders and outlines are the decor tokens' job. */
                    if (!/^(border|outline)/.test(prop)) {
                        offenders.push(`${prop}: ${value.trim()}`);
                    }
                }
            }
            expect(offenders, `${file} sets text / fill from a decor-only token`).toEqual([]);
        });

        /* Issue #863 — in the other look one of the two would change and the
           other stay. */
        it(`${file}: text and what it stands on are both the theme's, or neither`, () => {
            const css = stripComments(readFileSync(`${DIR}${file}`, 'utf8'));
            const fixed = /#[0-9a-f]{3,8}\b|\brgba?\(/i;
            const offenders = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(([, , body]) => {
                const of = (prop: string) =>
                    new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+)`).exec(body!)?.[1] ?? '';
                const [text, ground] = [of('color'), of('background(?:-color)?')];
                const themed = (value: string) => value.includes('var(--nge-color-');
                return (
                    (themed(ground) && !themed(text) && fixed.test(text)) ||
                    (themed(text) && !themed(ground) && fixed.test(ground))
                );
            });
            expect(offenders.map(([, selector]) => selector!.trim())).toEqual([]);
        });
    }
});
