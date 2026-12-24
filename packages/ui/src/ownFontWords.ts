/** Issue #1307 — what the "Your fonts" box says. Pure. */
import { tList, type AddedFont, type FontProblem, type OwnFace } from '@nge/core';
import { t } from './language';

const PROBLEMS: Record<FontProblem, (file: string) => string> = {
    'too-large': (file) => t('“{file}” is larger than 64 MB, so it was not added.', { file }),
    unreadable: (file) =>
        t(
            '“{file}” is not a font file the editor can read (.ttf or .otf), or it is damaged.',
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
    return added.flatMap(({ file, problem }) => (problem ? PROBLEMS[problem](file) : []));
}

/** `Added House and Cairo.`; `''` for none. */
export function addedLine(added: readonly AddedFont[]): string {
    const names = added.flatMap(({ family, problem }) => (family && !problem ? family : []));
    if (names.length === 0) return '';
    return t('Added {names}.', { names: tList(new Set(names), 'en') });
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
