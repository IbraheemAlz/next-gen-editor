/**
 * navigationModel — what the Navigation pane says and lists, and its keys
 * (issue #845; the Headings tab is the first half of #850). Pure.
 */
import {
    shortcutChord,
    shortcutCode,
    type BlockPath,
    type ChordKeyEvent,
    type HeaderFooterArea,
    type OutlineHeading,
} from '@nge/core';
import type { FindOptions, FindResults, NavigationTab, ReplaceOutcome } from './findSession';
import { t, tn } from './language';

export type PaneKey = Extract<NavigationTab, 'find' | 'replace'> | 'NEXT' | 'PREVIOUS';

/** What a key pressed anywhere in the window asks of the pane: a tab to open
 *  or a match to go to. `inPane`: the focus is in it. */
export function paneKey(
    e: ChordKeyEvent & { readonly shiftKey: boolean },
    inPane: boolean,
): PaneKey | undefined {
    const chord = shortcutChord(e);
    if (chord === 'ctrl' && !e.shiftKey) {
        const code = shortcutCode(e);
        if (code === 'KeyF') return 'find';
        if (code === 'KeyH') return 'replace';
    }
    if (e.key === 'F3' && chord === 'none' && !e.altKey) {
        if (!e.shiftKey) return 'NEXT';
        /* In the document it is Word's Change Case (issue #848). */
        if (inPane) return 'PREVIOUS';
    }
    return undefined;
}

/** Every language of the interface writes the digits as English does. */
const grouped = (n: number): string => n.toLocaleString('en');

/** "Result 2 of 5". */
export function countLine(results: FindResults | undefined): string {
    if (results === undefined) return '';
    const { count, current } = results;
    if (count === 0) return t('No results');
    if (current !== undefined) {
        return t('Result {n} of {count}', { n: grouped(current + 1), count: grouped(count) });
    }
    return tn(count, '1 result', '{n} results', { n: grouped(count) });
}

export const OPTION_LABELS: readonly (readonly [keyof FindOptions, string])[] = [
    ['matchCase', 'Match case'],
    ['wholeWords', 'Whole words only'],
    ['matchHarakat', 'Match Arabic harakat'],
    ['sameLetters', 'Treat أ إ آ ا, ي ى and ة ه as the same'],
];

/** "(Match case, Whole words only)": the options that are on. */
export function optionsLine(options: FindOptions): string {
    const on = OPTION_LABELS.filter(([name]) => options[name]).map(([, label]) => t(label));
    return on.length === 0 ? '' : `(${on.join(t(', '))})`;
}

/** What "Replace All" did. */
export function outcomeLines(o: ReplaceOutcome): { title: string; lines: string[] } {
    const lines: string[] = [];
    if (o.replaced > 0) {
        const { from, to } = o;
        const said = { from, to, n: grouped(o.replaced) };
        lines.push(
            to === ''
                ? tn(
                      o.replaced,
                      "'{from}' was removed in 1 place.",
                      "'{from}' was removed in {n} places.",
                      said,
                  )
                : tn(
                      o.replaced,
                      "'{from}' was replaced with '{to}' in 1 place.",
                      "'{from}' was replaced with '{to}' in {n} places.",
                      said,
                  ),
        );
    }
    if (o.skipped > 0) {
        lines.push(
            tn(
                o.skipped,
                '1 place in a protected part of the document stayed as before.',
                '{n} places in a protected part of the document stayed as before.',
                { n: grouped(o.skipped) },
            ),
        );
    }
    if (o.replaced > 0) return { title: t('All done!'), lines };
    return { title: t('Nothing was replaced'), lines };
}

const AREA_NAMES: Record<HeaderFooterArea, string> = {
    Header: 'Header',
    Footer: 'Footer',
    Footnote: 'Footnote',
    Endnote: 'Endnote',
    TextBox: 'Text box',
};

export function areaName(area: HeaderFooterArea | undefined): string | undefined {
    return area === undefined ? undefined : t(AREA_NAMES[area]);
}

/** Capitals, the kashida and Arabic vowel marks make no difference to the
 *  filter, as they make none to a search. */
function fold(text: string): string {
    return text
        .normalize('NFC')
        .toLocaleLowerCase()
        .replace(/[\u0640\u0610-\u061A\u064B-\u065F\u0670\u06D6-\u06ED]/g, '');
}

/** The headings the pane lists: the ones outside tables, as in Word, that
 *  hold `filter`. */
export function listedHeadings(
    headings: readonly OutlineHeading[],
    filter: string,
): OutlineHeading[] {
    const wanted = fold(filter.trim());
    return headings.filter(
        (h) =>
            h.path.steps.length === 1 &&
            (wanted === '' || fold(`${h.number ?? ''} ${h.text}`).includes(wanted)),
    );
}

const topBlock = (path: BlockPath): number => {
    const step = path.steps[0];
    return step?.kind === 'BLOCK' ? step.idx : 0;
};

/** The heading whose part of the document `caret` is in. */
export function currentHeading(
    headings: readonly OutlineHeading[],
    caret: BlockPath | undefined,
): OutlineHeading | undefined {
    if (caret === undefined) return undefined;
    const at = topBlock(caret);
    let current: OutlineHeading | undefined;
    for (const h of headings) {
        if (h.path.steps.length !== 1) continue;
        if (topBlock(h.path) > at) break;
        current = h;
    }
    return current;
}
