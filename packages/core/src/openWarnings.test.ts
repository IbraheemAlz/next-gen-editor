/* Issue #406 - wording of the reader's warning report for the open
 * document (`openWarnings()`). Pure functions: no engine, no DOM. */
import { describe, expect, it } from 'vitest';
import {
    describeReadWarning,
    openFacts,
    openIssues,
    openWarningCount,
    openWarningSummary,
    READ_WARNING_LABELS,
    fileRead,
} from './openWarnings';
import type { Event, ReadWarning, ReadWarningKind } from './types';

const clamped: ReadWarning = {
    kind: 'MeasureClamped',
    detail: 'w:pgMar/@w:top = "99999" → 31680 twips',
    count: 1,
};

describe('openWarningCount (#406)', () => {
    it('counts every occurrence of a coalesced entry, a missing count as 1', () => {
        expect(openWarningCount([])).toBe(0);
        expect(openWarningCount([clamped])).toBe(1);
        expect(
            openWarningCount([
                { ...clamped, count: 3 },
                { kind: 'InvalidMeasure', detail: 'x' } as ReadWarning,
            ]),
        ).toBe(4);
    });
});

describe('describeReadWarning (#406)', () => {
    it('leads with the class label and carries the detail', () => {
        expect(describeReadWarning(clamped)).toBe(
            `${READ_WARNING_LABELS.MeasureClamped} (w:pgMar/@w:top = "99999" → 31680 twips)`,
        );
    });

    it('names the part and the repeat count when there are any', () => {
        const ns: ReadWarning = {
            kind: 'NonCanonicalNamespaces',
            part: 'word/styles.xml',
            detail: 'WordprocessingML bound to `x:`',
            count: 2,
        };
        const line = describeReadWarning(ns);
        expect(line.startsWith(READ_WARNING_LABELS.NonCanonicalNamespaces)).toBe(true);
        expect(line).toContain('[word/styles.xml]');
        expect(line.endsWith('×2')).toBe(true);
    });

    it('has a label for every kind', () => {
        for (const label of Object.values(READ_WARNING_LABELS)) {
            expect(label.length).toBeGreaterThan(10);
        }
        /* Issues #439 / #434 / #435 added `MalformedPart`, #567
         * `LegacyContentNotImported`, #1193 / #1197 the two
         * facts, #496 the five of a damaged file, #1408 what is cut
         * short. */
        expect(Object.keys(READ_WARNING_LABELS)).toHaveLength(21);
    });
});

describe('what a file is (#1193, #1197)', () => {
    const report = (...kinds: ReadWarningKind[]) =>
        kinds.map((kind): ReadWarning => ({ kind, detail: '', count: 1 }));

    it('is a fact with its meaning, and no issue', () => {
        const signed = report('DigitallySigned', 'MeasureClamped', 'MacrosNotRun');
        expect(openFacts(signed).map((f) => `${f.title}. ${f.detail}`)).toEqual([
            'This document is digitally signed. Saving a change removes the signature.',
            'This document has macros. They stay in the file. They do not run here.',
        ]);
        expect(openWarningCount(signed)).toBe(1);
        expect(openIssues(signed)).toEqual(report('MeasureClamped'));
        expect(openWarningCount(report('DigitallySigned'))).toBe(0);
    });

    it('a file that is not all in the document must not be saved over', () => {
        const opened = (...kinds: ReadWarningKind[]) =>
            ({ type: 'DOCUMENT_LOADED', paragraph_count: 1, warnings: report(...kinds) }) as Event;
        expect(fileRead(opened('NotWordprocessingMl'))).toBe('nothing');
        expect(fileRead(opened('MalformedPart', 'NotWordprocessingMl'))).toBe('nothing');
        expect(fileRead(opened('MeasureClamped', 'MalformedPart'))).toBe('in-part');
        expect(fileRead(opened('DamagedPicture'))).toBe('in-part');
        expect(fileRead(opened('MeasureClamped', 'DigitallySigned'))).toBe('whole');
        expect(fileRead({ type: 'DOCUMENT_LOADED', paragraph_count: 1 } as Event)).toBe('whole');
    });

    it('and says so from the start (#1209)', () => {
        const nothing = openWarningSummary(report('NotWordprocessingMl', 'MeasureClamped'));
        expect(nothing).toContain('Nothing in this file could be read');
        expect(nothing).toContain('the file itself was not changed');
        const some = openWarningSummary(report('MalformedPart'));
        expect(some).toContain('Some of this file could not be read as it was written');
        expect(some).toContain('a save makes a new one');
        expect(openWarningSummary(report('MeasureClamped'))).not.toContain('was not changed');
    });
});

describe('what could be read of a damaged file (#496)', () => {
    const text: ReadWarning = { kind: 'DamagedText', detail: 'word/document.xml', count: 1 };

    it('says that the file is damaged and stays as it was, whatever else was found', () => {
        for (const warnings of [[text], [clamped, text]]) {
            expect(openWarningSummary(warnings)).toContain('This file is damaged.');
            expect(openWarningSummary(warnings)).toContain('was not changed');
        }
        expect(describeReadWarning(text)).toBe(
            'Some of the text is missing or has changed (word/document.xml)',
        );
    });
});

describe('the pictures of an opened page (#805)', () => {
    const linked: ReadWarning = {
        kind: 'PictureNotLoaded',
        detail: 'only linked to another file',
        count: 2,
    };

    it('counts them and says the text is complete', () => {
        expect(openWarningCount([linked])).toBe(2);
        expect(openWarningSummary([linked])).toContain('2 pictures were not loaded');
        expect(openWarningSummary([{ ...linked, count: 1 }])).toContain('1 picture was not');
        expect(openWarningSummary([linked, clamped])).toContain('corrected or ignored');
        expect(describeReadWarning(linked)).toBe(
            'A picture was not loaded (only linked to another file) \u00d72',
        );
    });
});

describe('a legacy .doc import report (#567)', () => {
    const tables: ReadWarning = {
        kind: 'LegacyContentNotImported',
        detail:
            "tables nested too deeply: the innermost tables' cell text was imported as plain paragraphs",
        count: 47,
    };
    const styles: ReadWarning = {
        kind: 'LegacyContentNotImported',
        detail: 'paragraph and character styles and fonts: only direct formatting was imported',
        count: 1,
    };

    it('counts one issue per class, not per table cell', () => {
        expect(openWarningCount([tables, styles])).toBe(2);
        expect(openWarningCount([tables, clamped])).toBe(2);
    });

    it('says the document came from a .doc and that a save writes .docx', () => {
        const summary = openWarningSummary([tables]);
        expect(summary).toContain('Word 97-2003 (.doc)');
        expect(summary).toContain('.docx');
        expect(openWarningSummary([clamped])).toContain('corrected or ignored');
    });

    it('names the class and how many occurrences', () => {
        expect(describeReadWarning(tables)).toBe(
            `${READ_WARNING_LABELS.LegacyContentNotImported} (${tables.detail}) ×47`,
        );
    });
});
