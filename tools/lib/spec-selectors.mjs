/**
 * The selectors of the browser specs against the product's source.
 *
 * `expect(page.locator('.nge-toast__item')).toHaveCount(0)` was green for as
 * long as the toast had no such class: a check that something is gone proves
 * nothing when its selector never named anything. This module lists the
 * classes and attributes the specs look for and says which of them the product
 * writes nowhere. Pure; `spec-selectors.test.mjs` reads the files.
 */

/** Where a string is a CSS selector: the argument of these calls, the `click`
 *  step of `burst`, and a constant that starts like one. */
const SELECTOR =
    /(?:\b(?:locator|querySelector|querySelectorAll|closest|matches|waitForSelector)\s*(?:<[^>()]*>)?\(\s*|\bclick:\s*|\bconst\s+\w+\s*=\s*(?=['"`](?:[.[]|[a-z]+\[)))(['"`])((?:\\.|(?!\1)[^\\])*)\1/g;

/** `${…}` is some value the spec puts in. */
const HOLE = /\$\{[^}]*\}/g;

/** The classes and attributes `text` looks for: `{ name, kind, at }`, `at` the
 *  offset of its string. A name that is only partly literal
 *  (`.nge-tc__row--${kind}`) is left out. */
export function selectorNames(text) {
    const found = [];
    for (const m of text.matchAll(SELECTOR)) {
        if (/^(?:text=|xpath=|\/\/)/.test(m[2])) continue;
        const css = m[2].replace(HOLE, '\0');
        const bare = css.replace(/\[[^\]]*\]/g, ' ').replace(/(["']).*?\1/g, ' ');
        for (const c of bare.matchAll(/\.(-?[A-Za-z_][\w-]*)(?![\w-]*\0)/g)) {
            found.push({ kind: 'class', name: c[1], at: m.index });
        }
        for (const a of css.matchAll(/\[\s*([A-Za-z][\w-]*)\s*(?:[*^$~|]?=|\])/g)) {
            found.push({ kind: 'attribute', name: a[1], at: m.index });
        }
    }
    return found;
}

/** What `source` writes: every word, and the literal beginnings of composed
 *  names (`nge-tc__row--${kind}`). */
export function writtenNames(source) {
    return {
        words: new Set(source.match(/[\w-]+/g) ?? []),
        beginnings: new Set([...source.matchAll(/([A-Za-z][\w-]*[-_])\$\{/g)].map((m) => m[1])),
    };
}

/** What a spec puts into the page itself: its text without selectors and
 *  comments. */
export function withoutSelectors(text) {
    return text.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(SELECTOR, ' ');
}

/** Whether the product writes this class or attribute. An attribute may be
 *  written through `dataset` (`data-page-index` is `pageIndex` there). */
export function isWritten({ kind, name }, written) {
    if (written.words.has(name)) return true;
    if (kind === 'attribute' && name.startsWith('data-')) {
        const key = name.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        if (written.words.has(key)) return true;
    }
    for (const b of written.beginnings) if (name.startsWith(b)) return true;
    return false;
}
