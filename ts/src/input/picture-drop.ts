/* Issue #897 — picture files dropped on the page go in where they are dropped.
 *
 * The files are read first: no caret moves for one that turns out to be no
 * picture. Then the caret's way there and the insert are posted in one task, so
 * that nothing typed or clicked meanwhile comes between them. */
import type { Command } from '../engine/types';
import type { EngineClient } from '../engine/engine-client';
import { insertPictures, readPictures } from '@nge/core/picture-files';
import {
    clearSelectedImage,
    deviceRatio,
    editingStoryForPointer,
    headerFooterZoneAt,
} from '../state/engine-store';

/** A point of a page, in the page's own device pixels. */
export interface PagePoint {
    page: number;
    at: { x: number; y: number };
    /** The margin band it is in (`headerFooterZoneAt`). */
    band: 'Header' | 'Footer' | null;
}

/** What puts the caret at `to` while `story` is being edited. Text, cells,
 *  notes and text boxes the engine finds itself. A header or footer that is
 *  being edited gives way to the band, or the text, that was dropped on. */
export function wayTo(to: PagePoint, story?: { area: string; page: number }): Command[] {
    const way: Command[] = [];
    if (story?.area === 'Header' || story?.area === 'Footer') {
        if (to.band === null) way.push({ type: 'EXIT_HEADER_FOOTER' });
        else if (to.band !== story.area || to.page !== story.page) {
            way.push({ type: 'ENTER_HEADER_FOOTER', page: to.page, area: to.band });
        }
    }
    way.push({ type: 'PLACE_CARET_AT_POINT', page: to.page, at: to.at });
    return way;
}

const between = (low: number, v: number, high: number): number => Math.min(Math.max(v, low), high);

/** The page under a point of the window, or the nearest one when it is beside
 *  or between the pages; none outside the document's window. */
function pageUnder(x: number, y: number): PagePoint | undefined {
    const inside = (r: DOMRect): boolean =>
        x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
    const view = document.querySelector('.editor-viewport');
    if (!view || !inside(view.getBoundingClientRect())) return undefined;
    let nearest: { card: HTMLElement; rect: DOMRect; far: number } | undefined;
    for (const card of view.querySelectorAll<HTMLElement>('.editor-page[data-page-index]')) {
        const rect = card.getBoundingClientRect();
        const far = Math.abs(y - between(rect.top, y, rect.bottom));
        if (!nearest || far < nearest.far) nearest = { card, rect, far };
    }
    if (!nearest) return undefined;
    const { card, rect } = nearest;
    const page = Number(card.dataset.pageIndex);
    const dpr = deviceRatio();
    const at = {
        x: (between(rect.left, x, rect.right) - rect.left) * dpr,
        y: (between(rect.top, y, rect.bottom) - rect.top) * dpr,
    };
    return { page, at, band: headerFooterZoneAt(page, at.y) };
}

/** Put `files` in where `drop` let go of them; dropped outside the document's
 *  window (on a toolbar), at the caret. */
export async function dropPictures(
    client: EngineClient,
    files: readonly File[],
    drop: { clientX: number; clientY: number },
): Promise<void> {
    const to = pageUnder(drop.clientX, drop.clientY);
    const { pictures, leftOut } = await readPictures(files);
    client.reportPasteNotes(leftOut);
    const insert = insertPictures(pictures);
    if (!insert) return;
    if (to) {
        clearSelectedImage();
        for (const step of wayTo(to, editingStoryForPointer())) void client.dispatch(step);
    }
    await client.dispatch(insert.command, insert.transfer);
}
