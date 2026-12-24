/**
 * What the caret meets, ready for the live region (issue #1322). The engine
 * makes the message; its words are translated here, the text of the document
 * stays and names its language.
 */
import { tEngine } from '@nge/core';
import type { SpokenPart } from '../engine/types';
import { byLanguage, type LanguageRun } from './text-language';

/** The pieces of a message with a pause between them, each cut where its
 *  language changes. */
export function spokenPieces(parts: readonly SpokenPart[]): readonly (readonly LanguageRun[])[] {
    const pieces: LanguageRun[][] = [];
    for (const part of parts) {
        if (part.type === 'WORDS') {
            pieces.push([{ text: tEngine(part.text), lang: undefined }]);
            continue;
        }
        const runs = byLanguage(part.text, part.languages);
        const before = part.goes_on ? pieces.at(-1) : undefined;
        if (before) before.push(...runs);
        else pieces.push([...runs]);
    }
    return pieces;
}
