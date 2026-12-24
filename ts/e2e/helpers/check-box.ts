import type { Page } from '@playwright/test';
import { block } from './tables';

/** What the page itself paints for the check box at `[at, at + len)` of the
 *  paragraph `idx` (on page 1), read back from the page's surface: a square
 *  with nothing in it, or with a mark that crosses its middle. */
export async function drawnBox(
    page: Page,
    idx: number,
    at: number,
    len = 3,
): Promise<'nothing' | 'empty' | 'crossed'> {
    return page.evaluate(
        async ({ steps, at, len }) => {
            const w = window as any;
            const pos = (offset: number) => ({ path: { steps }, offset });
            const sel = await w.__dispatch({
                type: 'SET_SELECTION',
                range: { start: pos(at), end: pos(at + len) },
                caret: pos(at + len),
            });
            const r = sel.rects[0] as { x: number; y: number; w: number; h: number };
            const points: Array<{ x: number; y: number }> = [];
            for (let y = Math.floor(r.y); y < r.y + r.h; y++) {
                for (let x = Math.floor(r.x); x < r.x + r.w; x++) points.push({ x, y });
            }
            const px = await w.__engineClient.probePagePixels(0, points);
            const dark = points.filter((_, i) => px[i] && px[i][3] === 255 && px[i][0] < 200);
            if (dark.length === 0) return 'nothing';
            const middle = (v: number[]): number => (Math.min(...v) + Math.max(...v)) / 2;
            const cx = middle(dark.map((p) => p.x));
            const cy = middle(dark.map((p) => p.y));
            const crossed = dark.some((p) => Math.abs(p.x - cx) <= 1 && Math.abs(p.y - cy) <= 1);
            return crossed ? 'crossed' : 'empty';
        },
        { steps: block(idx), at, len },
    );
}
