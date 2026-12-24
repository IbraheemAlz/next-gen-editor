/**
 * What the watermark dialog decides without the page: whether a file that was
 * being read still counts, and whether OK changes anything.
 */
import type { BridgeWatermark } from '@nge/core';

/** Only the reading begun last counts, and none once the dialog has closed: a
 *  photo takes a moment to read, and Cancel is quicker. */
export function latestReading<T>() {
    let now = 0;
    let reading: T | undefined;
    return {
        /** Begins that of `file`; what comes back says whether it still counts. */
        begin: (file: T): (() => boolean) => {
            const mine = ++now;
            reading = file;
            return () => mine === now;
        },
        /** The file that is being read: OK is quicker too, and means this one. */
        file: () => reading,
        /** It is done, or none that was begun counts any more. */
        drop: () => {
            now++;
            reading = undefined;
        },
    };
}

/** Whether `a` and `b` are the same text watermark. One that came with a file
 *  has a size of its own, which only a real change may take away. */
export function sameWatermark(a: BridgeWatermark, b: BridgeWatermark): boolean {
    return (
        a.text === b.text &&
        a.font === b.font &&
        a.color.r === b.color.r &&
        a.color.g === b.color.g &&
        a.color.b === b.color.b &&
        a.semitransparent === b.semitransparent &&
        a.diagonal === b.diagonal
    );
}
