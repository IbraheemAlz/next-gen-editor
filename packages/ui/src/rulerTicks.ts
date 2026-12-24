/**
 * rulerTicks — issue #1313: the marks of the ruler. They are counted from the
 * edge of the text the paragraph begins at, to both sides, as in Word: a number
 * stands that many inches from where the lines begin, whatever the paper and
 * its margins are. The edge itself has no number.
 */

const PT_PER_INCH = 72;
/** One mark every 0.125 inch. */
const MARKS_PER_INCH = 8;

/** A mark: px from the page's left edge, and its number when it has one. */
export interface Tick {
    x: number;
    major: boolean;
    label: string;
}

/** What the ruler stands over, in points from the page's left edge. */
export interface RulerArea {
    pageWidth: number;
    textLeft: number;
    textWidth: number;
    /** The paragraph begins at the right end of the text. */
    rtl: boolean;
}

/** The marks from the left edge of the page to its right one. */
export function rulerTicks(area: RulerArea, pxPerPt: number): Tick[] {
    const step = PT_PER_INCH / MARKS_PER_INCH;
    const edge = area.rtl ? area.textLeft + area.textWidth : area.textLeft;
    const out: Tick[] = [];
    for (let i = Math.ceil(-edge / step); edge + i * step <= area.pageWidth; i++) {
        /* Marks into the text; in front of it they are negative. */
        const into = area.rtl ? -i : i;
        const major = i % MARKS_PER_INCH === 0;
        const inText = into > 0 && into * step <= area.textWidth + 0.1;
        out.push({
            x: (edge + i * step) * pxPerPt,
            major,
            label: major && inText ? String(into / MARKS_PER_INCH) : '',
        });
    }
    return out;
}
