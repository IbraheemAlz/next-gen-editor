/**
 * Issue #1193 - Word's own files. The ending says what a file is, and a save
 * keeps it that: a template stays one, macros stay in the file they came in.
 *
 * Without a DOM, Solid or the engine: the worker asks it too
 * (`@nge/core/word-files`).
 */
import type { DocFormat } from './types';

/** In Word's words and Word's order. */
export const WORD_FILES = {
    docx: {
        label: 'Word document',
        mime: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    },
    docm: {
        label: 'Word macro-enabled document',
        mime: 'application/vnd.ms-word.document.macroEnabled.12',
    },
    dotx: {
        label: 'Word template',
        mime: 'application/vnd.openxmlformats-officedocument.wordprocessingml.template',
    },
    dotm: {
        label: 'Word macro-enabled template',
        mime: 'application/vnd.ms-word.template.macroEnabled.12',
    },
} as const satisfies Partial<Record<DocFormat, { label: string; mime: string }>>;

export type WordFormat = keyof typeof WORD_FILES;

/** Whether a save in this format is the document, not an export of it. */
export function isWordFormat(format: string): format is WordFormat {
    return Object.hasOwn(WORD_FILES, format);
}

/** What a file of this name is; `undefined`: none a save writes. */
export function wordFormatOf(name: string | undefined): WordFormat | undefined {
    const ending = name?.toLowerCase().split('.').slice(1).at(-1) ?? '';
    return isWordFormat(ending) ? ending : undefined;
}
