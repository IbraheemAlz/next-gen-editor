/* Issues #1406 / #1408 - a drawing or a chart has more in it than is drawn of
 * one: whoever opened the file is told that the page shows only a part. */
import { afterEach, describe, expect, it } from 'vitest';
import { setInterfaceLanguage } from './i18n';
import { describeReadWarning, fileRead, openWarningCount, openWarningSummary } from './openWarnings';
import type { ReadWarning } from './types';

const drawing: ReadWarning = { kind: 'CutShort', detail: 'a drawing', count: 2 };
const chart: ReadWarning = { kind: 'CutShort', detail: 'a chart', count: 1 };

describe('what the page shows only a part of', () => {
    afterEach(() => setInterfaceLanguage('en'));

    it('is counted, and said to be all in the file', () => {
        expect(openWarningCount([drawing, chart])).toBe(3);
        expect(openWarningSummary([drawing, chart])).toContain('the file keeps all of them');
        expect(describeReadWarning(drawing)).toBe(
            'Only a part of this is shown, there is too much in it; the file keeps all of it (a drawing) \u00d72',
        );
    });

    it('is no reason to keep a save from the file', () => {
        const evt = { type: 'DOCUMENT_LOADED', paragraph_count: 1, warnings: [drawing] } as const;
        expect(fileRead(evt as never)).toBe('whole');
    });

    it('says so in Arabic', () => {
        setInterfaceLanguage('ar');
        expect(openWarningSummary([chart])).not.toMatch(/[A-Za-z]/);
        expect(describeReadWarning(chart)).not.toMatch(/[A-Za-z]/);
    });
});
