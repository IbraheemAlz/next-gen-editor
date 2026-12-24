import { describe, expect, it } from 'vitest';
import type { BridgeTabStop } from '@nge/core';
import { MAX_TAB_PT, stopsChange, withNewStop } from './tabStopForm';

const stop = (
    position_pt: number,
    kind: BridgeTabStop['kind'] = 'Left',
    leader: BridgeTabStop['leader'] = 'None',
): BridgeTabStop => ({ position_pt, kind, leader });

describe('the tab stops of a style (issue #1375)', () => {
    const opened = [stop(234, 'Center'), stop(468, 'Right', 'Dot')];

    it('says nothing when they are what they were, in whatever order', () => {
        expect(stopsChange(opened, opened)).toEqual({ stops: undefined });
        expect(stopsChange(opened, [...opened].reverse())).toEqual({ stops: undefined });
        expect(stopsChange([], [])).toEqual({ stops: undefined });
    });

    it('says all there are to be, from the start of the line on', () => {
        const [center, right] = opened as [BridgeTabStop, BridgeTabStop];
        expect(stopsChange(opened, [right, stop(72)])).toEqual({ stops: [stop(72), right] });
        expect(stopsChange(opened, [])).toEqual({ stops: [] });
        const dotted = { ...center, leader: 'Dot' } as const;
        expect(stopsChange(opened, [dotted, right])).toEqual({ stops: [dotted, right] });
    });

    it('refuses two at one position, and names the second', () => {
        expect(stopsChange(opened, [...opened, stop(234.02)])).toMatchObject({ row: 2 });
    });

    it('puts a new one half an inch behind the last, never off the page', () => {
        expect(withNewStop([]).at(-1)).toEqual(stop(36));
        expect(withNewStop(opened).at(-1)).toEqual(stop(504));
        expect(withNewStop([stop(MAX_TAB_PT)]).at(-1)?.position_pt).toBe(MAX_TAB_PT);
    });
});
