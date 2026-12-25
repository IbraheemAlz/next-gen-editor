/* What the overlays of a page share: a box of the page as CSS. */
import type { FrameRect } from '../input/picture-frame';
import type { EngineStore } from '../state/engine-store';

export { boxStyle } from '@nge/core';

/** Whether a box in document CSS px shows on the page. */
export const onPage = (store: EngineStore, pageIdx: number, r: FrameRect): boolean => {
    const top = store.pageTopCss(pageIdx);
    return r.y + r.h > top && r.y < top + store.pageHeightCss(pageIdx);
};
