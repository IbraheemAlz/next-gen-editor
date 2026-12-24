/**
 * Issue #616 — turn a paste's left-behind pictures (kept by
 * `createEditorState().lastPasteNotes()`) into user-facing text.
 *
 * A rich paste can carry pictures that cannot come across: one over the
 * clipboard's 16 MiB budget or in a format the paste does not take (copied
 * by key only), one whose `<img src>` is only a web address or a file the
 * page cannot read (issue #614: Word's `file:///…/clip_image001.png`, an
 * e-mail's `cid:`; the editor does not download web pictures), and — the
 * shell's own door, issue #613 — a clipboard picture that is too large or
 * not a picture the editor can insert. Issue #968: a drawing whose data only
 * its own document has (SmartArt, an embedded object) is one of them. The text
 * arrives either way; before #616 the pictures vanished without a word. Honest
 * UX: say what was left behind and why. Files the user chose or dropped (issue
 * #897) are told by their names.
 *
 * Headless and pure (no DOM, no engine): `@nge/ui`'s `RecoveryBanner`
 * renders the notice, a host with its own chrome can word it differently.
 */
import type { RecoveryNotice } from './recovery';
import type { PictureSkipReason } from './types';

/** The clipboard's picture budget (`engine::media::MAX_CLIPBOARD_MEDIA_BYTES`,
 *  pinned to it by the engine test `clipboard_budget_matches_the_shell`). */
export const MAX_CLIPBOARD_MEDIA_BYTES = 16 * 1024 * 1024;

/** Why a picture stayed out: what the engine says of a rich paste, what only
 *  files can be, and what became of a picture the clipboard had no room for
 *  (issue #837: this browser keeps it beside the clipboard for a while). */
export type LeftOutReason = PictureSkipReason | 'TOO_MANY' | 'NOT_KEPT' | 'NO_ROOM';

/** Pictures that did not come in, for one reason: the engine's
 *  `PictureNotPasted`, or files, then with their names (`pictureFiles.ts`). */
export interface PictureLeftOut {
    reason: LeftOutReason;
    count: number;
    files?: readonly string[];
}

/** How many pictures the report stands for (all reasons). */
export function pictureNotPastedCount(notes: readonly PictureLeftOut[]): number {
    let total = 0;
    for (const n of notes) total += n.count;
    return total;
}

function plural(n: number, one: string, many: string): string {
    return n === 1 ? one : many;
}

/** Why, per reason. A `Record`, so a new bridge reason fails `tsc` until
 *  it is worded here. */
const WHY: Record<LeftOutReason, (n: number) => string> = {
    TOO_LARGE: (n) => `${plural(n, 'is', 'are')} larger than 16 MiB, too large to paste.`,
    UNSUPPORTED_FORMAT: (n) =>
        `${plural(n, 'is', 'are')} in a format the editor cannot paste ` +
        '(only PNG, JPEG, GIF and WebP pictures can be pasted).',
    WEB_ADDRESS: (n) =>
        `${plural(n, 'was', 'were')} only linked to a web address; ` +
        'the editor does not download pictures from the web.',
    LINKED_FILE: (n) =>
        `${plural(n, 'was', 'were')} only linked to a file the editor cannot open ` +
        '(the copy carried no picture data).',
    NO_DATA: () => 'carried no picture data.',
    TOO_MANY: (n) => `${plural(n, 'is', 'are')} too much for one paste.`,
    NOT_KEPT: (n) =>
        `${plural(n, 'is', 'are')} too large for the clipboard, and this browser has no copy of ` +
        `${plural(n, 'it', 'them')} (it keeps none from a document with a password). ` +
        `Copy ${plural(n, 'it', 'them')} again in this browser, then paste.`,
    NO_ROOM: () =>
        'would make the document too large to be opened again ' +
        '(all its pictures together may have 112 MiB).',
    DRAWING: (n) =>
        `${plural(n, 'is', 'are')} of a kind that cannot be copied yet ` +
        '(SmartArt, an embedded object); only the text was pasted.',
    TEXT_BOX: () =>
        'cannot stand in a footnote, an endnote or another text box; only the text was pasted.',
    TEXT_ONLY: () => 'cannot stand in a form field that holds only text.',
};

/** The same for files. The last two cannot be said of a file. */
const WHY_FILE: Record<LeftOutReason, (n: number) => string> = {
    ...WHY,
    TOO_LARGE: (n) =>
        `${plural(n, 'is', 'are')} larger than 64 MiB. Make ${plural(n, 'it', 'them')} smaller first.`,
    UNSUPPORTED_FORMAT: (n) =>
        `${plural(n, 'is not a picture', 'are not pictures')} the editor can insert. ` +
        `Save ${plural(n, 'it', 'them')} as PNG or JPEG first.`,
    NO_DATA: (n) => `${plural(n, 'is', 'are')} empty or damaged.`,
    TOO_MANY: () =>
        'are too many at once. Up to 200 pictures, 112 MiB together, go in at a time.',
};

/** Names in a sentence, each in its own direction. */
function fileNames(names: readonly string[]): string {
    const shown = names.slice(0, 3).map((name) => `\u2068${name}\u2069`);
    const more = names.length - shown.length;
    if (more > 0) return `${shown.join(', ')} and ${more} more`;
    const last = shown.pop() ?? '';
    return shown.length > 0 ? `${shown.join(', ')} and ${last}` : last;
}

/** What was left behind, by the reason: one, several, and how to bring it
 *  along after all. The order is that of the notice. */
const NOUNS = {
    picture: {
        many: 'pictures',
        way: 'Save a missing picture to your computer, then add it with Insert \u2192 Image.',
    },
    drawing: {
        many: 'drawings',
        way: 'To move a drawing inside its document, cut it and paste it.',
    },
    'text box': {
        many: 'text boxes',
        way: 'Paste a text box into the text of the document, a header or a footer.',
    },
} as const;

type Noun = keyof typeof NOUNS;

function noun(n: PictureLeftOut): Noun {
    if (n.reason === 'TEXT_BOX') return 'text box';
    return n.reason === 'DRAWING' ? 'drawing' : 'picture';
}

/** One line for one reason: how many pictures, and why they are missing. */
export function describePictureNotPasted(n: PictureLeftOut): string {
    if (n.files) return `${fileNames(n.files)} ${WHY_FILE[n.reason](n.count)}`;
    return `${n.count} ${plural(n.count, noun(n), NOUNS[noun(n)].many)} ${WHY[n.reason](n.count)}`;
}

/** `a`, `a and b`, `a, b and c`. */
function listed(words: readonly string[]): string {
    const last = words.at(-1) ?? '';
    return words.length < 2 ? last : `${words.slice(0, -1).join(', ')} and ${last}`;
}

/**
 * The notice a paste report warrants; `[]` for a paste that brought every
 * picture (and for an empty report). One line per reason, in the order the
 * engine sent.
 */
export function pasteNotices(notes: readonly PictureLeftOut[]): RecoveryNotice[] {
    const total = pictureNotPastedCount(notes);
    if (total === 0) return [];
    const left = notes.filter((n) => n.count > 0);
    const lines = left.map(describePictureNotPasted);
    if (notes.some((n) => n.files)) {
        return [
            {
                kind: 'paste-notes',
                title: `${total} ${plural(total, 'file was', 'files were')} not inserted`,
                detail: 'What stayed out, and why:',
                lines,
            },
        ];
    }
    const all = Object.keys(NOUNS) as Noun[];
    const kinds = all.filter((k) => left.some((n) => noun(n) === k));
    const what = total === 1 ? `${kinds[0]} was` : `${listed(kinds.map((k) => NOUNS[k].many))} were`;
    return [
        {
            kind: 'paste-notes',
            title: `${total} ${what} not pasted`,
            detail: 'What was left behind, and why:',
            lines,
            action: kinds.map((k) => NOUNS[k].way).join(' '),
        },
    ];
}
