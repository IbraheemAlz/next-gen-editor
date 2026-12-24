/**
 * surfaceMap — where the caret and the pages of an `EditorSurface` stand in the
 * scroll content of the element around it (issues #387, #622). The surface is
 * one canvas: the whole document is one page to the zoom's anchor.
 */
import { deviceRatioFor, type ViewBox } from './caretReveal';
import type { Rect } from './types';
import type { PageSpan } from './zoomAnchor';

/** The surface's own corner in the scroll content, CSS px. */
export interface SurfaceOrigin {
    readonly top: number;
    readonly left: number;
}

/** The caret, which the engine tells in device px from the canvas's corner. */
export function surfaceCaretBox(
    origin: SurfaceOrigin,
    caret: Rect,
    zoom: number,
    dpr: number,
): ViewBox {
    const ratio = deviceRatioFor(zoom, dpr);
    return {
        top: origin.top + caret.y / ratio,
        left: origin.left + caret.x / ratio,
        width: Math.max(1, caret.w / ratio),
        height: caret.h / ratio,
    };
}

export const surfacePages = (origin: SurfaceOrigin, height: number): PageSpan[] => [
    { index: 0, top: origin.top, height },
];
