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
import { onApple } from './formatShortcuts';
import { t, tList, tn } from './i18n';
import type { RecoveryNotice } from './recovery';
import type { PictureSkipReason } from './types';

/** The clipboard's picture budget (`engine::media::MAX_CLIPBOARD_MEDIA_BYTES`,
 *  pinned to it by the engine test `clipboard_budget_matches_the_shell`). */
export const MAX_CLIPBOARD_MEDIA_BYTES = 16 * 1024 * 1024;

/** Why a picture stayed out: what the engine says of a rich paste, what only
 *  files can be, what became of a picture the clipboard had no room for
 *  (issue #837: this browser keeps it beside the clipboard for a while), and
 *  that a button cannot read all that the key can (issue #806). */
export type LeftOutReason = PictureSkipReason | 'TOO_MANY' | 'NOT_KEPT' | 'BY_KEY';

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

/** How many stayed out, and why, per reason. A `Record`, so a new bridge
 *  reason fails `tsc` until it is worded here. */
const LINES: Record<LeftOutReason, (n: number) => string> = {
    TOO_LARGE: (n) =>
        tn(
            n,
            '1 picture is larger than 16 MiB, too large to paste.',
            '{n} pictures are larger than 16 MiB, too large to paste.',
        ),
    UNSUPPORTED_FORMAT: (n) =>
        tn(
            n,
            '1 picture is in a format the editor cannot paste ' +
                '(only PNG, JPEG, GIF and WebP pictures can be pasted).',
            '{n} pictures are in a format the editor cannot paste ' +
                '(only PNG, JPEG, GIF and WebP pictures can be pasted).',
        ),
    WEB_ADDRESS: (n) =>
        tn(
            n,
            '1 picture was only linked to a web address; ' +
                'the editor does not download pictures from the web.',
            '{n} pictures were only linked to a web address; ' +
                'the editor does not download pictures from the web.',
        ),
    LINKED_FILE: (n) =>
        tn(
            n,
            '1 picture was only linked to a file the editor cannot open ' +
                '(the copy carried no picture data).',
            '{n} pictures were only linked to a file the editor cannot open ' +
                '(the copy carried no picture data).',
        ),
    BY_KEY: (n) =>
        tn(
            n,
            'The browser gives a button no access to 1 picture of this copy. ' +
                'Undo, then press {keys} in the document: it brings the picture along.',
            'The browser gives a button no access to {n} pictures of this copy. ' +
                'Undo, then press {keys} in the document: it brings the pictures along.',
            { keys: onApple() ? '⌘V' : 'Ctrl+V' },
        ),
    NO_DATA: (n) =>
        tn(n, '1 picture carried no picture data.', '{n} pictures carried no picture data.'),
    TOO_MANY: (n) =>
        tn(
            n,
            '1 picture is too much for one paste.',
            '{n} pictures are too much for one paste.',
        ),
    NOT_KEPT: (n) =>
        tn(
            n,
            '1 picture is too large for the clipboard, and this browser has no copy of it ' +
                '(it keeps none from a document with a password). ' +
                'Copy it again in this browser, then paste.',
            '{n} pictures are too large for the clipboard, and this browser has no copy of them ' +
                '(it keeps none from a document with a password). ' +
                'Copy them again in this browser, then paste.',
        ),
    NO_ROOM: (n) =>
        tn(
            n,
            '1 picture would make the document too large to be opened again ' +
                '(all its pictures together may have 112 MiB).',
            '{n} pictures would make the document too large to be opened again ' +
                '(all its pictures together may have 112 MiB).',
        ),
    DRAWING: (n) =>
        tn(
            n,
            '1 drawing is of a kind that cannot be copied yet ' +
                '(SmartArt, an embedded object); only the text was pasted.',
            '{n} drawings are of a kind that cannot be copied yet ' +
                '(SmartArt, an embedded object); only the text was pasted.',
        ),
    TEXT_BOX: (n) =>
        tn(
            n,
            '1 text box cannot stand in a footnote, an endnote or another text box; ' +
                'only the text was pasted.',
            '{n} text boxes cannot stand in a footnote, an endnote or another text box; ' +
                'only the text was pasted.',
        ),
    TEXT_ONLY: (n) =>
        tn(
            n,
            '1 picture cannot stand in a form field that holds only text.',
            '{n} pictures cannot stand in a form field that holds only text.',
        ),
};

/** What can be said of files, with their names. */
const FILE_LINES: Partial<Record<LeftOutReason, (n: number, files: string) => string>> = {
    TOO_LARGE: (n, files) =>
        tn(
            n,
            '{files} is larger than 64 MiB. Make it smaller first.',
            '{files} are larger than 64 MiB. Make them smaller first.',
            { files },
        ),
    UNSUPPORTED_FORMAT: (n, files) =>
        tn(
            n,
            '{files} is not a picture the editor can insert. Save it as PNG or JPEG first.',
            '{files} are not pictures the editor can insert. Save them as PNG or JPEG first.',
            { files },
        ),
    NO_DATA: (n, files) =>
        tn(n, '{files} is empty or damaged.', '{files} are empty or damaged.', { files }),
    TOO_MANY: (_, files) =>
        t(
            '{files} are too many at once. Up to 200 pictures, 112 MiB together, go in at a time.',
            { files },
        ),
};

/** Names in a sentence, each in its own direction. */
function fileNames(names: readonly string[]): string {
    const shown = names.slice(0, 3).map((name) => `\u2068${name}\u2069`);
    const more = names.length - shown.length;
    if (more === 0) return tList(shown);
    return t('{names} and {n} more', { names: shown.join(t(', ')), n: more });
}

/** What was left behind, by the reason: one, several, and how to bring it
 *  along after all. The order is that of the notice. */
const NOUNS = {
    picture: {
        many: 'pictures',
        title: (n: number) =>
            tn(n, '1 picture was not pasted', '{n} pictures were not pasted'),
        way: 'Save a missing picture to your computer, then add it with Insert \u2192 Image.',
    },
    drawing: {
        many: 'drawings',
        title: (n: number) =>
            tn(n, '1 drawing was not pasted', '{n} drawings were not pasted'),
        way: 'To move a drawing inside its document, cut it and paste it.',
    },
    box: {
        many: 'text boxes',
        title: (n: number) =>
            tn(n, '1 text box was not pasted', '{n} text boxes were not pasted'),
        way: 'Paste a text box into the text of the document, a header or a footer.',
    },
} as const;

type Noun = keyof typeof NOUNS;

function noun(n: PictureLeftOut): Noun {
    if (n.reason === 'TEXT_BOX') return 'box';
    return n.reason === 'DRAWING' ? 'drawing' : 'picture';
}

/** One line for one reason: how many pictures, and why they are missing. */
export function describePictureNotPasted(n: PictureLeftOut): string {
    const line = n.files && FILE_LINES[n.reason];
    return line ? line(n.count, fileNames(n.files ?? [])) : LINES[n.reason](n.count);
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
                title: tn(total, '1 file was not inserted', '{n} files were not inserted'),
                detail: t('What stayed out, and why:'),
                lines,
            },
        ];
    }
    const all = Object.keys(NOUNS) as Noun[];
    const kinds = all.filter((k) => left.some((n) => noun(n) === k));
    const [only] = kinds;
    return [
        {
            kind: 'paste-notes',
            title:
                only && kinds.length === 1
                    ? NOUNS[only].title(total)
                    : t('{n} {things} were not pasted', {
                          n: total,
                          things: tList(kinds.map((k) => t(NOUNS[k].many))),
                      }),
            detail: t('What was left behind, and why:'),
            lines,
            action: kinds.map((k) => t(NOUNS[k].way)).join(' '),
        },
    ];
}
