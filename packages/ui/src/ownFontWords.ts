/** Issue #1307 — what the "Your fonts" box says, and the bar about a font file
 *  chosen there (issue #907). Pure. */
import {
    tList,
    type AddedFont,
    type FontProblem,
    type OwnFace,
    type RecoveryNotice,
} from '@nge/core';
import { t, tn } from './language';

const PROBLEMS: Record<FontProblem, (file: string) => string> = {
    'too-large': (file) => t('“{file}” is larger than 64 MB, so it was not added.', { file }),
    unreadable: (file) =>
        t(
            '“{file}” is not a font file the editor can read (.ttf, .otf or .ttc), or it is damaged.',
            { file },
        ),
    'not-kept': (file) =>
        t(
            '“{file}” can be used until this page is closed. This browser does not keep it: its ' +
                'storage is blocked or full.',
            { file },
        ),
};

/** One line per file that was not simply added. */
export function problemLines(added: readonly AddedFont[]): string[] {
    const lines = added.flatMap(({ file, problem }) => (problem ? PROBLEMS[problem](file) : []));
    return [...new Set(lines)];
}

/** `Added House and Cairo.`; `''` for none. */
export function addedLine(added: readonly AddedFont[]): string {
    const names = added.flatMap(({ family, problem }) => (family && !problem ? family : []));
    if (names.length === 0) return '';
    return t('Added {names}.', { names: tList(new Set(names), 'en') });
}

/** What the chosen files did not bring: the letters shown as boxes, or a font the
 *  document names. */
export type StillLacking = 'letters' | 'name';

const NO_HELP: Record<StillLacking, (n: number) => string> = {
    letters: (n) =>
        tn(
            n,
            'It does not have the letters that are shown as boxes. Choose another font file.',
            'They do not have the letters that are shown as boxes. Choose another font file.',
        ),
    name: (n) =>
        tn(
            n,
            'This document does not use it. Choose the file of a font the document uses.',
            'This document does not use them. Choose the file of a font the document uses.',
        ),
};

/** What became of the files chosen in the bar; none where they helped and the
 *  fonts stay. */
export function fontFilesNotice(
    added: readonly AddedFont[],
    lacking?: StillLacking,
): RecoveryNotice | undefined {
    const lines = problemLines(added);
    const names = [...new Set(added.flatMap(({ family }) => family ?? []))];
    const n = names.length;
    if (lacking && n > 0) lines.unshift(NO_HELP[lacking](n));
    const [detail, ...rest] = lines;
    if (detail === undefined) return undefined;
    const quoted = tList(
        names.map((name) => `“${name}”`),
        'en',
    );
    return {
        kind: 'font-files',
        title:
            n === 0
                ? t('No font was added')
                : tn(n, 'The font {names} was added', 'The fonts {names} were added', {
                      names: quoted,
                  }),
        detail,
        ...(rest.length > 0 ? { lines: rest } : {}),
    };
}

export interface OwnFamily {
    family: string;
    /** `Regular, Bold`. */
    styles: string;
}

const STYLES = ['Regular', 'Italic', 'Bold', 'Bold Italic'];

/** The faces, already in order, by family. */
export function ownFamilies(faces: readonly OwnFace[]): OwnFamily[] {
    const found = new Map<string, string[]>();
    for (const { family, bold, italic } of faces) {
        const style = STYLES[(bold ? 2 : 0) + (italic ? 1 : 0)]!;
        found.set(family, [...(found.get(family) ?? []), t(style)]);
    }
    return [...found].map(([family, styles]) => ({ family, styles: styles.join(t(', ')) }));
}
