/**
 * keyList — every key the editor answers to, by group (issue #1187): what F1
 * shows. The formatting keys come from the table that runs them; the others are
 * written down here, once. Two tests keep the list true, both ways:
 * `ts/src/key-list.test.ts` asks the handlers about every press there is, and
 * `ts/e2e/key-list.spec.ts` presses in the page what no table answers (arrows,
 * Tab, F9). A new key without a row fails one of them.
 */
import {
    DIRECTION_KEYS,
    FORMAT_SHORTCUT_IDS,
    chordLabel,
    formatShortcutKeys,
    onApple,
    writesFromTheRight,
    type FormatShortcutId,
    type KeyChord,
} from '@nge/core';
import { CARET_READING_KEY } from './caretReading';

export interface KeyRow {
    /** What the key does, in English: `t(row.label)`. */
    readonly label: string;
    readonly keys: readonly KeyChord[];
}

export interface KeyGroup {
    readonly title: string;
    readonly note?: string;
    readonly rows: readonly KeyRow[];
}

type FormatGroup = 'text' | 'paragraph' | 'insert' | 'window';

/** Where a formatting key stands in the list, and its words. */
const FORMAT: Readonly<Record<FormatShortcutId, readonly [FormatGroup, string]>> = {
    bold: ['text', 'Bold'],
    italic: ['text', 'Italic'],
    underline: ['text', 'Underline'],
    strike: ['text', 'Strikethrough'],
    subscript: ['text', 'Subscript'],
    superscript: ['text', 'Superscript'],
    caps: ['text', 'All caps'],
    'small-caps': ['text', 'Small caps'],
    'font-larger': ['text', 'Increase font size'],
    'font-smaller': ['text', 'Decrease font size'],
    'font-point-up': ['text', 'One point larger'],
    'font-point-down': ['text', 'One point smaller'],
    'font-dialog': ['text', 'Font…'],
    'change-case': ['text', 'Change case'],
    'align-left': ['paragraph', 'Align left'],
    'align-center': ['paragraph', 'Center'],
    'align-right': ['paragraph', 'Align right'],
    'align-justify': ['paragraph', 'Justify'],
    'indent-more': ['paragraph', 'Increase indent'],
    'indent-less': ['paragraph', 'Decrease indent'],
    'spacing-single': ['paragraph', 'Single spacing'],
    'spacing-double': ['paragraph', 'Double spacing'],
    'spacing-one-and-half': ['paragraph', '1.5 line spacing'],
    'bullet-list': ['paragraph', 'Bulleted list'],
    'numbered-list': ['paragraph', 'Numbered list'],
    'normal-style': ['paragraph', 'Normal'],
    'move-up': ['paragraph', 'Move the paragraph up, in a table the row'],
    'move-down': ['paragraph', 'Move the paragraph down, in a table the row'],
    'clear-character': ['text', 'Clear the formatting of the text'],
    'clear-paragraph': ['paragraph', 'Clear the formatting of the paragraph'],
    'copy-formatting': ['text', 'Copy the formatting'],
    'paste-formatting': ['text', 'Paste the formatting'],
    'no-break-space': ['insert', 'Non-breaking space'],
    'no-break-hyphen': ['insert', 'Non-breaking hyphen'],
    'optional-hyphen': ['insert', 'Optional hyphen'],
    'page-break': ['insert', 'Page break'],
    'column-break': ['insert', 'Column break'],
    equation: ['insert', 'Equation'],
    'new-comment': ['insert', 'New comment'],
    footnote: ['insert', 'Footnote'],
    endnote: ['insert', 'Endnote'],
    'formatting-marks': ['window', 'Show or hide the formatting marks'],
};

const row = (label: string, ...keys: KeyChord[]): KeyRow => ({ label, keys });

const STYLES: readonly KeyRow[] = [
    row('Heading 1', ['ctrl-alt', 'Digit1']),
    row('Heading 2', ['ctrl-alt', 'Digit2']),
    row('Heading 3', ['ctrl-alt', 'Digit3']),
];

/** Issue #1267 — as on the two buttons: for those who have right-to-left text. */
const DIRECTIONS: readonly KeyRow[] = [
    row('Right to left', DIRECTION_KEYS.Rtl),
    row('Left to right', DIRECTION_KEYS.Ltr),
];

/** The key of the list itself. */
export const KEY_LIST_KEY: KeyChord = ['none', 'F1'];

export function keyGroups(
    apple = onApple(),
    fromTheRight = writesFromTheRight(),
): readonly KeyGroup[] {
    const formatting = (group: FormatGroup): readonly KeyRow[] =>
        FORMAT_SHORTCUT_IDS.filter((id) => FORMAT[id][0] === group).map((id) =>
            /* A browser opens a private window on Ctrl+Shift+N, before the page
               hears of it. Ctrl+Alt+0 is the same style. */
            id === 'normal-style'
                ? row(FORMAT[id][1], ['ctrl-alt', 'Digit0'])
                : row(FORMAT[id][1], ...formatShortcutKeys(id, apple)),
        ).filter((shown) => shown.keys.length > 0);
    const word = apple ? 'alt' : 'ctrl';
    return [
        {
            title: 'Document',
            rows: [
                row('Save', ['ctrl', 'KeyS']),
                row('Save as…', ['ctrl-shift', 'KeyS'], ['none', 'F12']),
                row('Print…', ['ctrl', 'KeyP']),
            ],
        },
        {
            title: 'Edit',
            rows: [
                row('Undo', ['ctrl', 'KeyZ']),
                row('Redo', ['ctrl', 'KeyY'], ['ctrl-shift', 'KeyZ']),
                row('Cut', ['ctrl', 'KeyX']),
                row('Copy', ['ctrl', 'KeyC']),
                row('Paste', ['ctrl', 'KeyV']),
                row(
                    'Paste as text only',
                    ['ctrl-shift', 'KeyV'],
                    ...(apple ? [['cmd-alt-shift', 'KeyV'] as const] : []),
                ),
                row('Select all', ['ctrl', 'KeyA']),
                row('Select the nearest picture or shape', ['ctrl-alt', 'Digit5']),
                row('Delete the word before the caret', [word, 'Backspace']),
                row('Delete the word after the caret', [word, 'Delete']),
                row('Find', ['ctrl', 'KeyF']),
                row('Next result', ['none', 'F3']),
                row('Replace', ['ctrl', 'KeyH']),
                row('Link…', ['ctrl', 'KeyK']),
                row('Open the link at the caret', ['alt', 'Enter']),
                row('To a note and back', ['ctrl', 'F8']),
                row(
                    'Menu of the page',
                    ['shift', 'F10'],
                    ...(apple ? [] : [['none', 'ContextMenu'] as const]),
                ),
            ],
        },
        {
            title: 'Move the caret',
            note: 'With Shift the same keys select.',
            rows: [
                row('By a letter', ['none', 'ArrowLeft'], ['none', 'ArrowRight']),
                row('By a line', ['none', 'ArrowUp'], ['none', 'ArrowDown']),
                row('By a word', ['ctrl', 'ArrowLeft'], ['ctrl', 'ArrowRight']),
                row('By a paragraph', ['ctrl', 'ArrowUp'], ['ctrl', 'ArrowDown']),
                row('By a screen', ['none', 'PageUp'], ['none', 'PageDown']),
                row('To the ends of the line', ['none', 'Home'], ['none', 'End']),
                row('To the ends of the document', ['ctrl', 'Home'], ['ctrl', 'End']),
            ],
        },
        { title: 'Text', rows: formatting('text') },
        {
            title: 'Paragraph',
            rows: [
                ...formatting('paragraph'),
                ...(fromTheRight && !apple ? DIRECTIONS : []),
                ...STYLES,
            ],
        },
        {
            title: 'Insert',
            rows: [...formatting('insert'), row('Line break', ['shift', 'Enter'])],
        },
        {
            title: 'Lists and tables',
            rows: [
                row('List item one level down, from its start', ['none', 'Tab']),
                row('List item one level up, from its start', ['shift', 'Tab']),
                row('Next cell of the table', ['none', 'Tab']),
                row('Previous cell of the table', ['shift', 'Tab']),
                row('Split the table above this row', ['ctrl-shift', 'Enter']),
            ],
        },
        {
            title: 'A selected picture or shape',
            rows: [
                row(
                    'Select the one beside the caret',
                    ['shift', 'ArrowLeft'],
                    ['shift', 'ArrowRight'],
                ),
                row(
                    'Move it, when text flows around it',
                    ['none', 'ArrowLeft'],
                    ['none', 'ArrowRight'],
                    ['none', 'ArrowUp'],
                    ['none', 'ArrowDown'],
                ),
                row(
                    'Move it by one pixel',
                    ['ctrl', 'ArrowLeft'],
                    ['ctrl', 'ArrowRight'],
                    ['ctrl', 'ArrowUp'],
                    ['ctrl', 'ArrowDown'],
                ),
                row('Next and previous picture', ['none', 'Tab'], ['shift', 'Tab']),
                row('Back to the text', ['none', 'Escape']),
            ],
        },
        {
            title: 'Fields',
            rows: [
                row('Update the fields', ['none', 'F9']),
                row('Show or hide the field codes', ['alt', 'F9']),
                row('Open the list of a content control', ['alt', 'ArrowDown']),
            ],
        },
        {
            title: 'Window',
            rows: [
                row('This list', KEY_LIST_KEY),
                row('Screen reader support', CARET_READING_KEY),
                row('To the ribbon and back', ['ctrl', 'F6']),
                row('Show only the tabs of the ribbon, or all of it', ['ctrl', 'F1']),
                ...formatting('window'),
                row('Close a box, or leave a header, note or text box', ['none', 'Escape']),
            ],
        },
    ];
}

/** The chords of a row as they are written, each once: the number pad's Enter
 *  is an Enter. */
export const keyLabels = (keys: readonly KeyChord[], apple = onApple()): readonly string[] => [
    ...new Set(keys.map((chord) => chordLabel(chord, apple))),
];
