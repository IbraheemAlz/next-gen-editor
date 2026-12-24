import type { RibbonTab } from './editor';

/* The toolbar's inserts, for the specs that ask in which place one lands
 * (`insert-at-live-caret.spec.ts`, `picture-selected-commands.spec.ts`). */

export const labelled = (label: string) => `button[aria-label="${label}"]`;
/** Entry `n` of the open menu. */
export const menuItem = (n: number) => `.nge-menu > li:nth-child(${n}) button`;
const FIELD = 'button[title^="Insert a dynamic field"]';

/** One control: its name, its tab, the clicks that make the insert, and what
 *  becomes of the paragraph the place is in, with `a` in front of the place and
 *  `b` behind it (`outline`). */
export type Insert = [string, RibbonTab, string[], (a: string, b: string) => string[]];

export const INSERTS: ReadonlyArray<Insert> = [
    ['a page break', 'Layout', [labelled('Insert break'), menuItem(1)], (a, b) => [a, '[page break]', b]],
    ['a section break', 'Layout', [labelled('Insert break'), menuItem(5)], (a, b) => [`[section]${a}`, b]],
    ['a page number', 'Insert', [FIELD, menuItem(1)], (a, b) => [`${a}[field]1${b}`]],
    [
        'a table of contents',
        'Insert',
        /* The first row behind the fields, however many there are. */
        [FIELD, '.nge-menu__separator + li button'],
        (a, b) => [a, '[field]No table of contents entries found.', b],
    ],
    ['a footnote', 'References', [labelled('Insert footnote')], (a, b) => [`${a}[footnote]${b}`]],
    ['an endnote', 'References', [labelled('Insert endnote')], (a, b) => [`${a}[endnote]${b}`]],
    ['a text box', 'Insert', [labelled('Insert text box')], (a, b) => [`${a}[text box]${b}`]],
    [
        'a shape',
        'Insert',
        ['button[title="Insert a shape at the caret"]', menuItem(5)],
        (a, b) => [`${a}[shape]${b}`],
    ],
    [
        'a table',
        'Insert',
        [labelled('Insert table'), labelled('3 × 3 table')],
        (a, b) => [a, '[table]', b],
    ],
    ['a horizontal line', 'Insert', [labelled('Horizontal line')], (a, b) => [`${a}[line]${b}`]],
    [
        'a symbol',
        'Insert',
        [labelled('Insert symbol'), '.nge-symbols__box [aria-label="Em dash"]'],
        (a, b) => [`${a}\u2014${b}`],
    ],
    ['an equation', 'Insert', [labelled('Equation')], (a, b) => [`${a}[equation]${b}`]],
    [
        'a chart',
        'Insert',
        [
            'button[title="Insert a chart at the caret"]',
            menuItem(1),
            '[role="dialog"] button[data-nge-command="INSERT_CHART"]',
        ],
        (a, b) => [`${a}[chart]${b}`],
    ],
];
