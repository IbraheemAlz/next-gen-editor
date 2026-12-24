/* What the picture overlays share: a box of the page as CSS. */
import type { FrameRect } from '../input/picture-frame';
import type { EngineStore } from '../state/engine-store';

export const boxStyle = (
    r: FrameRect,
): Record<'left' | 'top' | 'width' | 'height', string> => ({
    left: `${r.x}px`,
    top: `${r.y}px`,
    width: `${r.w}px`,
    height: `${r.h}px`,
});

/** Whether a box in document CSS px shows on the page. */
export const onPage = (store: EngineStore, pageIdx: number, r: FrameRect): boolean => {
    const top = store.pageTopCss(pageIdx);
    return r.y + r.h > top && r.y < top + store.pageHeightCss(pageIdx);
};
