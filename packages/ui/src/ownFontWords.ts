/** Issue #1307 — what the "Your fonts" box says. Pure. */
import type { AddedFont, FontProblem, OwnFace } from '@nge/core';

const PROBLEMS: Record<FontProblem, string> = {
    'too-large': 'is larger than 64 MB, so it was not added.',
    unreadable: 'is not a font file the editor can read (.ttf or .otf), or it is damaged.',
    'not-kept':
        'can be used until this page is closed. This browser does not keep it: its storage is ' +
        'blocked or full.',
};

/** One line per file that was not simply added. */
export function problemLines(added: readonly AddedFont[]): string[] {
    return added.flatMap(({ file, problem }) => (problem ? `“${file}” ${PROBLEMS[problem]}` : []));
}

/** `Added House and Cairo.`; `''` for none. */
export function addedLine(added: readonly AddedFont[]): string {
    const names = added.flatMap(({ family, problem }) => (family && !problem ? family : []));
    if (names.length === 0) return '';
    return `Added ${new Intl.ListFormat('en').format([...new Set(names)])}.`;
}

export interface OwnFamily {
    family: string;
    /** `Regular, Bold`. */
    styles: string;
}

/** The faces, already in order, by family. */
export function ownFamilies(faces: readonly OwnFace[]): OwnFamily[] {
    const found = new Map<string, string[]>();
    for (const { family, bold, italic } of faces) {
        const style = [bold ? 'Bold' : '', italic ? 'Italic' : ''].filter(Boolean).join(' ');
        found.set(family, [...(found.get(family) ?? []), style || 'Regular']);
    }
    return [...found].map(([family, styles]) => ({ family, styles: styles.join(', ') }));
}
