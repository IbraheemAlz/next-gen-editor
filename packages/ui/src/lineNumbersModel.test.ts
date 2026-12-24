/* Issue #865 - the draft behind the "Line Numbers" dialog. */
import { describe, expect, it } from 'vitest';
import {
    COUNT_BY,
    lineNumbersDraft,
    lineNumbersPatch,
    readCount,
    START_AT,
} from './lineNumbersModel';

describe('the Line Numbers dialog (#865)', () => {
    it('opens off, on Word’s defaults, where no line is numbered', () => {
        const draft = lineNumbersDraft({});
        expect(draft).toEqual({
            on: false,
            startAt: 1,
            fromText: 0,
            countBy: 1,
            restart: 'EachPage',
        });
        expect(lineNumbersPatch(draft, draft)).toBeUndefined();
        /* A section without numbers gets these defaults, another keeps its own. */
        expect(lineNumbersPatch({ ...draft, on: true }, draft)).toEqual({});
    });

    it('sends what was changed and leaves the rest to each section', () => {
        const opened = { ...lineNumbersDraft({}), on: true, countBy: 5 };
        expect(lineNumbersPatch({ ...opened, countBy: 10 }, opened)).toEqual({ count_by: 10 });
        expect(
            lineNumbersPatch({ on: true, startAt: 3, fromText: 9, countBy: 5, restart: 'Continuous' }, opened),
        ).toEqual({ start_at: 3, distance_pt: 9, restart: 'Continuous' });
        expect(lineNumbersPatch({ ...opened, on: false }, opened)).toBeUndefined();
    });

    it('opens on what the section has', () => {
        const draft = lineNumbersDraft({
            line_numbering: {
                restart: 'Continuous',
                count_by: 5,
                start_at: 10,
                distance_pt: 12.5,
            },
        });
        expect(draft).toEqual({
            on: true,
            startAt: 10,
            fromText: 12.5,
            countBy: 5,
            restart: 'Continuous',
        });
    });

    it('takes whole numbers inside Word’s limits only', () => {
        expect(readCount('32767', START_AT)).toBe(32_767);
        for (const text of ['0', '32768', '', '1.5', 'x']) {
            expect(readCount(text, START_AT), text).toBeUndefined();
        }
        expect(readCount(' 100 ', COUNT_BY)).toBe(100);
        expect(readCount('101', COUNT_BY)).toBeUndefined();
    });
});
