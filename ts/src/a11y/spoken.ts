/**
 * What the caret meets, ready for the live region (issue #1322). The engine
 * makes the message; its words are translated here, the text of the document
 * stays and names its language.
 */
import { tEngine } from '@nge/core';
import type { SpokenPart } from '../engine/types';
import { byLanguage, type LanguageRun } from './text-language';

export const spokenRuns = (part: SpokenPart): readonly LanguageRun[] =>
    part.type === 'TEXT'
        ? byLanguage(part.text)
        : [{ text: tEngine(part.text), lang: undefined }];
