/**
 * Issue #848 — Word's formatting shortcuts, the breaks (issues #871 / #1041),
 * the new comment (issue #1280), the notes (issue #1380) and the keys that
 * move a paragraph (issue #1240), as ONE table. The host's key
 * handler asks {@link formatShortcut} what a press does; a toolbar button
 * writes its key into its tooltip with {@link withShortcut}, so the two
 * never disagree. The table with its sources is UX_BEHAVIOR_SPEC §IX.
 *
 * Rows are matched on `shortcutCode` (the Latin letter the press types, else
 * the physical key: an Arabic layout types another letter) and
 * `shortcutChord` (AltGr types a character, it is never a shortcut). Two
 * presses stay the browser's even though their physical key is in the
 * table: a layout's own `+` and `-` keys (German has them where US has `]`
 * and `/`) zoom the page.
 *
 * A row's `run` is the engine command to post as it is: none carries a
 * position, so the engine acts on its LIVE selection and a key pressed
 * right after typing needs no state of the shell's.
 */
import { t } from './i18n';
import { shortcutChord, shortcutCode, typesAltGrCharacter, type ChordKeyEvent } from './keyChord';
import type { Command, FormattingToggle, SelectionFormat } from './types';

/** The subset of `KeyboardEvent` the table reads. */
export interface FormatKeyEvent extends ChordKeyEvent {
    readonly shiftKey: boolean;
}

/** `ctrl` is Cmd on a Mac too (`shortcutChord`). `cmd-shift` and `cmd-alt`
 *  are Mac bindings only; `alt` and `alt-shift` are none there (Option types
 *  a character). */
type Mods =
    | 'ctrl'
    | 'ctrl-shift'
    | 'ctrl-alt'
    | 'cmd-shift'
    | 'cmd-alt'
    | 'alt'
    | 'alt-shift'
    | 'shift';

interface Row {
    /** The first chord a platform has is the one the tooltip shows. */
    readonly keys: readonly (readonly [Mods, string])[];
    readonly run: Command | 'font-dialog' | 'formatting-marks' | 'new-comment';
}

const op = (what: SelectionFormat): Command => ({ type: 'FORMAT_SELECTION', op: what });
const toggle = (attr: FormattingToggle): Command => ({ type: 'TOGGLE_FORMATTING', attr });
const type = (text: string): Command => ({ type: 'INSERT_TEXT', at: undefined, text });

const TABLE = {
    bold: { keys: [['ctrl', 'KeyB']], run: toggle('Bold') },
    italic: { keys: [['ctrl', 'KeyI']], run: toggle('Italic') },
    underline: { keys: [['ctrl', 'KeyU']], run: toggle('Underline') },
    strike: {
        keys: [
            ['alt-shift', 'Digit5'],
            ['cmd-shift', 'KeyX'],
        ],
        run: toggle('Strike'),
    },
    subscript: { keys: [['ctrl', 'Equal']], run: toggle('Subscript') },
    superscript: { keys: [['ctrl-shift', 'Equal']], run: toggle('Superscript') },
    caps: { keys: [['ctrl-shift', 'KeyA']], run: toggle('Caps') },
    'small-caps': { keys: [['ctrl-shift', 'KeyK']], run: toggle('SmallCaps') },
    'font-larger': { keys: [['ctrl-shift', 'Period']], run: op('FontLarger') },
    'font-smaller': { keys: [['ctrl-shift', 'Comma']], run: op('FontSmaller') },
    'font-point-up': { keys: [['ctrl', 'BracketRight']], run: op('FontPointUp') },
    'font-point-down': { keys: [['ctrl', 'BracketLeft']], run: op('FontPointDown') },
    'font-dialog': { keys: [['ctrl', 'KeyD']], run: 'font-dialog' },
    'change-case': { keys: [['shift', 'F3']], run: { type: 'CHANGE_CASE', to: 'Cycle' } },
    'align-left': { keys: [['ctrl', 'KeyL']], run: op('AlignLeft') },
    'align-center': { keys: [['ctrl', 'KeyE']], run: op('AlignCenter') },
    'align-right': { keys: [['ctrl', 'KeyR']], run: op('AlignRight') },
    'align-justify': { keys: [['ctrl', 'KeyJ']], run: op('AlignJustify') },
    'indent-more': { keys: [['ctrl', 'KeyM']], run: op('IndentMore') },
    'indent-less': { keys: [['ctrl-shift', 'KeyM']], run: op('IndentLess') },
    'spacing-single': { keys: [['ctrl', 'Digit1']], run: op('SpacingSingle') },
    'spacing-double': { keys: [['ctrl', 'Digit2']], run: op('SpacingDouble') },
    'spacing-one-and-half': { keys: [['ctrl', 'Digit5']], run: op('SpacingOneAndHalf') },
    'bullet-list': {
        keys: [
            ['ctrl', 'Period'],
            ['ctrl-shift', 'KeyL'],
        ],
        run: op('BulletList'),
    },
    'numbered-list': { keys: [['ctrl', 'Slash']], run: op('NumberedList') },
    'normal-style': {
        keys: [['ctrl-shift', 'KeyN']],
        run: { type: 'APPLY_STYLE', range: undefined, style_id: 'Normal' },
    },
    'clear-character': {
        keys: [['ctrl', 'Space']],
        run: { type: 'CLEAR_FORMATTING', scope: 'Character' },
    },
    'clear-paragraph': {
        keys: [['ctrl', 'KeyQ']],
        run: { type: 'CLEAR_FORMATTING', scope: 'Paragraph' },
    },
    'copy-formatting': { keys: [['ctrl-alt', 'KeyC']], run: { type: 'COPY_FORMATTING' } },
    'paste-formatting': { keys: [['ctrl-alt', 'KeyV']], run: { type: 'PASTE_FORMATTING' } },
    'no-break-space': { keys: [['ctrl-shift', 'Space']], run: type('\u00a0') },
    'no-break-hyphen': {
        keys: [
            ['ctrl-shift', 'Minus'],
            ['alt-shift', 'Minus'],
        ],
        run: type('\u2011'),
    },
    'optional-hyphen': { keys: [['ctrl-alt', 'Minus']], run: type('\u00ad') },
    'new-comment': { keys: [['ctrl-alt', 'KeyM']], run: 'new-comment' },
    footnote: { keys: [['ctrl-alt', 'KeyF']], run: { type: 'INSERT_FOOTNOTE' } },
    /* Cmd+Option+D hides the Dock of a Mac: Word for Mac has E. */
    endnote: {
        keys: [
            ['ctrl-alt', 'KeyD'],
            ['cmd-alt', 'KeyE'],
        ],
        run: { type: 'INSERT_ENDNOTE' },
    },
    'page-break': {
        keys: [
            ['ctrl', 'Enter'],
            ['ctrl', 'NumpadEnter'],
        ],
        run: { type: 'INSERT_PAGE_BREAK' },
    },
    'column-break': {
        keys: [
            ['ctrl-shift', 'Enter'],
            ['ctrl-shift', 'NumpadEnter'],
        ],
        run: { type: 'INSERT_COLUMN_BREAK' },
    },
    equation: { keys: [['alt', 'Equal']], run: { type: 'INSERT_EQUATION' } },
    'move-up': { keys: [['alt-shift', 'ArrowUp']], run: { type: 'MOVE_PARAGRAPHS', up: true } },
    'move-down': {
        keys: [['alt-shift', 'ArrowDown']],
        run: { type: 'MOVE_PARAGRAPHS', up: false },
    },
    'formatting-marks': { keys: [['ctrl-shift', 'KeyP']], run: 'formatting-marks' },
} as const satisfies Readonly<Record<string, Row>>;

export type FormatShortcutId = keyof typeof TABLE;
/** What a key does: post this command, or ask the control that owns it
 *  (`requestUi`). */
export type FormatShortcutAction = Row['run'];

const ROWS: Readonly<Record<FormatShortcutId, Row>> = TABLE;
export const FORMAT_SHORTCUT_IDS = Object.keys(TABLE) as FormatShortcutId[];

/** Whether the page runs on an Apple system: Cmd is the shortcut key, and
 *  Option + a key types a character. */
export function onApple(): boolean {
    return typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
}

function holds(mods: Mods, e: FormatKeyEvent, apple: boolean): boolean {
    const chord = shortcutChord(e);
    switch (mods) {
        case 'ctrl':
            return chord === 'ctrl' && !e.shiftKey;
        case 'ctrl-shift':
            return chord === 'ctrl' && e.shiftKey;
        case 'ctrl-alt':
            return chord === 'ctrl-alt' && !e.shiftKey;
        case 'cmd-shift':
            return chord === 'ctrl' && e.metaKey && e.shiftKey;
        case 'cmd-alt':
            return chord === 'ctrl-alt' && e.metaKey && !e.shiftKey;
        case 'alt':
            if (e.ctrlKey || e.metaKey || apple || typesAltGrCharacter(e)) return false;
            return e.altKey && (!e.shiftKey || e.key === '=');
        default: {
            if (e.ctrlKey || e.metaKey || !e.shiftKey || typesAltGrCharacter(e)) return false;
            return mods === 'shift' ? !e.altKey : e.altKey && !apple;
        }
    }
}

/** The physical key's row is not meant: the layout has `+` / `-` there. */
const isLayoutZoomKey = (e: FormatKeyEvent): boolean =>
    (e.key === '+' && e.code !== 'Equal') || (e.key === '-' && e.code !== 'Minus');

/** What the press does, or `undefined` (type it / leave it to the
 *  browser). */
export function formatShortcut(
    e: FormatKeyEvent,
    apple = onApple(),
): FormatShortcutAction | undefined {
    if (isLayoutZoomKey(e)) return undefined;
    /* Alt+= is where the layout types `=` (German: Shift+0). */
    const pressed = e.altKey && e.key === '=' ? 'Equal' : shortcutCode(e);
    for (const id of FORMAT_SHORTCUT_IDS) {
        const keys = formatShortcutKeys(id, apple);
        if (keys.some(([mods, code]) => code === pressed && holds(mods, e, apple))) {
            return ROWS[id].run;
        }
    }
    return undefined;
}

/** A key and what is held with it: also those outside this table, for the
 *  list of all keys (`@nge/ui` `keyList.ts`). */
export type KeyChord = readonly [Mods | 'none' | 'alt' | 'cmd-alt-shift', string];

const KEY_NAMES: Readonly<Record<string, string>> = {
    Equal: '=',
    Minus: '-',
    Slash: '/',
    BracketLeft: '[',
    BracketRight: ']',
    ArrowLeft: '←',
    ArrowRight: '→',
    ArrowUp: '↑',
    ArrowDown: '↓',
    PageUp: 'Page Up',
    PageDown: 'Page Down',
    Escape: 'Esc',
    ContextMenu: 'Menu',
    ShiftLeft: 'Left Shift',
    ShiftRight: 'Right Shift',
};
/** macOS keeps these with Cmd (Spotlight, Quit, Minimise, Hide): there the key
 *  is Control. */
const CONTROL_ON_APPLE = new Set(['Space', 'KeyQ', 'KeyM', 'KeyH']);

/** What stands on the key. Of the two Shift keys it takes a word to say which. */
const keyName = (code: string): string =>
    code.startsWith('Shift')
        ? t(KEY_NAMES[code] ?? code)
        : (KEY_NAMES[code] ?? code.replace(/^(Key|Digit|Numpad)/, ''));

/** `Ctrl+Shift+>`, on a Mac `⇧⌘>`. */
export function chordLabel([mods, code]: KeyChord, apple = onApple()): string {
    const shifted = mods.includes('shift');
    const name =
        code === 'Period'
            ? shifted
                ? '>'
                : '.'
            : code === 'Comma'
              ? shifted
                  ? '<'
                  : ','
              : keyName(code);
    const held = mods === 'none' ? [] : mods.split('-');
    if (!apple) return [...held.map((m) => m[0]!.toUpperCase() + m.slice(1)), name].join('+');
    const ctrl = CONTROL_ON_APPLE.has(code) ? '⌃' : '';
    const cmd = /ctrl|cmd/.test(mods) && !ctrl ? '⌘' : '';
    return `${ctrl}${mods.includes('alt') ? '⌥' : ''}${shifted ? '⇧' : ''}${cmd}${name}`;
}

/** The chords of a row that this platform has. On a Mac that is the row's own
 *  Mac binding, if it has one. */
export function formatShortcutKeys(id: FormatShortcutId, apple = onApple()): Row['keys'] {
    const { keys } = ROWS[id];
    const forMac = keys.filter(([mods]) => mods.startsWith('cmd'));
    if (!apple) return keys.filter((chord) => !forMac.includes(chord));
    return forMac.length > 0 ? forMac : keys.filter(([mods]) => !mods.startsWith('alt'));
}

/** The key as a tooltip or a menu row shows it (`Ctrl+Shift+>`, `⌥⌘C`), if
 *  this platform has one. */
export function formatShortcutLabel(id: FormatShortcutId, apple = onApple()): string | undefined {
    const [first] = formatShortcutKeys(id, apple);
    return first && chordLabel(first, apple);
}

/** `title` with the shortcut behind it: `Bold (Ctrl+B)`. */
export function withShortcut(title: string, id: FormatShortcutId, apple = onApple()): string {
    const label = formatShortcutLabel(id, apple);
    return label ? t('{what} ({keys})', { what: title, keys: label }) : title;
}
