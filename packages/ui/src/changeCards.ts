/**
 * The cards of the review pane: one per change, saying what it did in words,
 * as Word for the web does ("Added hello world", "Replaced old words with new
 * words", "Formatted: Italic, Underline, Font Size").
 *
 * The engine lists records and says which change each is part of and what it
 * covers (`crates/engine/src/change_words.rs`); the words around that are here.
 */
import type { ChangedLook, ChangedObject, RevisionSnapshot } from '@nge/core';
import { t, tn } from './language';
import { kindLabel } from './revisionLocation';

export interface ChangeCard {
    /** The same for as long as it is the same change: the number of `first`. */
    readonly id: number | undefined;
    /** The record it starts with: where it is, who made it and when. */
    first: RevisionSnapshot;
    /** All of them: what one decision takes. */
    records: readonly RevisionSnapshot[];
    label: string;
    /** What it is about: the text, else what else is there, else the
     *  formatting. Empty when the label says it all. */
    words: string;
    /** `words` is text of the document (it has a direction of its own). */
    quoted: boolean;
    /** The text that came in the place of `words`. */
    by?: string;
}

/** What a card is coloured by. */
export const cardTone = (card: ChangeCard): RevisionSnapshot['kind'] | 'replace' =>
    card.by === undefined ? card.first.kind : 'replace';

/** The longest text a card shows, as in Word for the web. */
const MAX_CHARS = 300;

const ROW_DELETED = 'Table row deleted';

/** The one half of a replacement the engine says nothing about. */
const UNSEEN = 'Hidden text';

const OBJECTS: Readonly<Record<ChangedObject, string>> = {
    picture: 'Picture',
    chart: 'Chart',
    shape: 'Shape',
    'text-box': 'Text box',
    equation: 'Equation',
    'horizontal-line': 'Horizontal line',
    watermark: 'Watermark',
    'page-break': 'Page break',
    'column-break': 'Column break',
    'line-break': 'Line break',
    tab: 'Tab',
    space: 'Space',
    object: 'Object',
};

/** In the order a card lists them. */
const LOOKS: Readonly<Record<ChangedLook, string>> = {
    style: 'Style',
    list: 'List',
    bold: 'Bold',
    'not-bold': 'Not bold',
    italic: 'Italic',
    'not-italic': 'Not italic',
    underline: 'Underline',
    'not-underline': 'Not underlined',
    strikethrough: 'Strikethrough',
    'not-strikethrough': 'No strikethrough',
    'double-strikethrough': 'Double strikethrough',
    'not-double-strikethrough': 'No double strikethrough',
    superscript: 'Superscript',
    'not-superscript': 'Not superscript',
    subscript: 'Subscript',
    'not-subscript': 'Not subscript',
    'all-caps': 'All caps',
    'not-all-caps': 'Not all caps',
    'small-caps': 'Small caps',
    'not-small-caps': 'Not small caps',
    hidden: 'Hidden',
    'not-hidden': 'Not hidden',
    'font-size': 'Font size',
    'font-color': 'Font color',
    highlight: 'Highlight',
    'not-highlight': 'No highlight',
    font: 'Font',
    'character-spacing': 'Character spacing',
    'underline-color': 'Underline colour',
    'emphasis-mark': 'Emphasis mark',
    'text-border': 'Text border',
    'text-effects': 'Text effects',
    language: 'Language',
    centered: 'Centered',
    justified: 'Justified',
    distributed: 'Distributed',
    'justified-low': 'Justify Low',
    'justified-medium': 'Justify Medium',
    'justified-high': 'Justify High',
    'align-left': 'Aligned left',
    'align-right': 'Aligned right',
    indent: 'Indent',
    spacing: 'Spacing',
    'text-direction': 'Text direction',
    borders: 'Borders',
    shading: 'Shading',
    tabs: 'Tabs',
    'line-and-page-breaks': 'Line and page breaks',
    'outline-level': 'Outline level',
};

/** `rows`, in their order, one card per change. */
export function changeCards(rows: readonly RevisionSnapshot[]): ChangeCard[] {
    const changes = new Map<unknown, RevisionSnapshot[]>();
    for (const row of rows) {
        const change = row.change ?? row;
        const records = changes.get(change);
        if (records === undefined) changes.set(change, [row]);
        else records.push(row);
    }
    return [...changes.values()].flatMap((records) => {
        const [first] = records;
        return first === undefined ? [] : [card(first, records)];
    });
}

function card(first: RevisionSnapshot, records: readonly RevisionSnapshot[]): ChangeCard {
    const id = first.revision_id;
    const taken = records.filter((r) => r.kind === 'delete');
    const put = records.filter((r) => r.kind === 'insert');
    if (taken.length > 0 && put.length > 0) {
        const [was, now] = [said(taken), said(put)];
        const words = was.words || t(UNSEEN);
        const by = now.words || t(UNSEEN);
        return { id, first, records, label: t('Replaced'), ...was, words, by };
    }
    return { id, first, records, label: label(first, records), ...said(records) };
}

/** What `records`, all of one kind, say together. */
function said(records: readonly RevisionSnapshot[]): Pick<ChangeCard, 'words' | 'quoted'> {
    /* A paragraph's or a cell's end parts words as a space does. */
    const text = records
        .map((r) => (r.mark || r.row !== undefined ? ` ${r.text ?? ''} ` : (r.text ?? '')))
        .join('')
        .replace(/\s+/g, ' ')
        .trim();
    if (text !== '') return { words: cut(text), quoted: true };
    const named = <T extends string>(names: Readonly<Record<T, string>>, found: readonly T[]) =>
        (Object.keys(names) as T[]).filter((n) => found.includes(n)).map((n) => t(names[n]));
    const words = [
        ...named(OBJECTS, records.flatMap((r) => r.holds ?? [])),
        ...named(LOOKS, records.flatMap((r) => r.look ?? [])),
    ];
    return { words: words.join(t(', ')), quoted: false };
}

function cut(text: string): string {
    const chars = [...text];
    return chars.length > MAX_CHARS ? `${chars.slice(0, MAX_CHARS).join('')}…` : text;
}

function label(first: RevisionSnapshot, records: readonly RevisionSnapshot[]): string {
    /* A row that is set another way was there before: it is no new row. */
    const rows = records.filter((r) => r.row !== undefined && r.formatted === undefined);
    const text = records.filter((r) => r.row === undefined && !r.mark);
    const [row] = rows;
    if (row !== undefined && !text.some((r) => r.text || r.holds)) {
        /* A table in a deleted row goes with it. */
        const n = rows.filter((r) => r.depth === row.depth).length;
        return kindLabel(row) === t(ROW_DELETED)
            ? tn(n, ROW_DELETED, '{n} table rows deleted')
            : tn(n, 'Table row inserted', '{n} table rows inserted');
    }
    return kindLabel(text[0] ?? first);
}
