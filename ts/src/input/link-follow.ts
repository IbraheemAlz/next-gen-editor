/* Issue #149 — Ctrl/Cmd+click follows the link under the pointer: an address
 * opens beside the editor, a place in the document takes the caret there. A
 * cross-reference leads to a place like any link (issue #1035).
 * While the key is held, the pointer over a link that can be followed is a
 * hand.
 *
 * The press stays an ordinary click (`pointer.ts` puts the caret where it
 * lands), so nothing changes where there is no link. */
import { openExternalLink, type LinkDestination } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import type { Point } from '../engine/types';

/** Pointer travel (CSS px) past which a press-release is a drag. */
const CLICK_SLOP_PX = 4;

/** Not with Alt: AltGr reaches the page as Ctrl+Alt on Windows (#678). */
const followKey = (e: MouseEvent | KeyboardEvent): boolean =>
    (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;

/** Open an address beside the editor, or take the caret to a bookmark. */
export async function followLink(
    client: EngineClient,
    to: { url: string } | { place: string },
): Promise<void> {
    if ('url' in to) {
        openExternalLink(to.url);
        return;
    }
    await client.dispatch({
        type: 'GO_TO_PLACE',
        place: { type: 'BOOKMARK', name: to.place },
        select: false,
    });
}

/** Issue #891 — follow the link the caret is in (Alt+Enter). `explain` is
 *  called for one that leads nowhere; outside a link nothing happens. The
 *  engine is asked, so a caret that is still on its way counts. */
export async function followLinkAtCaret(client: EngineClient, explain: () => void): Promise<void> {
    const evt = await client.dispatch({ type: 'GET_LINK_CONTEXT' });
    const link = evt.type === 'LINK_CONTEXT' ? (evt.link ?? evt.reference) : undefined;
    const to = link?.destination;
    if (to?.type === 'URL') await followLink(client, to);
    else if (to?.type === 'PLACE') await followLink(client, { place: to.name });
    else if (to) explain();
}

export function attachLinkFollow(
    canvas: HTMLCanvasElement,
    client: EngineClient,
    pageIdx: number,
    toLocal: (e: MouseEvent) => Point,
): () => void {
    /** Where the link at `at` leads, when it can be followed. */
    const leadsTo = async (at: Point): Promise<LinkDestination | undefined> => {
        const evt = await client.dispatch({ type: 'RESOLVE_LINK_AT_POINT', page: pageIdx, at });
        const to = evt.type === 'LINK_TARGET' ? evt.link?.destination : undefined;
        return to?.type === 'URL' || to?.type === 'PLACE' ? to : undefined;
    };
    const failed = (e: unknown): void => console.error('follow link failed', e);

    let press: { x: number; y: number } | undefined;
    const onDown = (e: PointerEvent): void => {
        press = e.button === 0 ? { x: e.clientX, y: e.clientY } : undefined;
    };
    const onClick = (e: MouseEvent): void => {
        if (!press || !followKey(e) || e.detail > 1) return;
        if (Math.hypot(e.clientX - press.x, e.clientY - press.y) > CLICK_SLOP_PX) return;
        void leadsTo(toLocal(e))
            .then(async (to) => {
                if (to?.type === 'URL') await followLink(client, to);
                if (to?.type === 'PLACE') await followLink(client, { place: to.name });
            })
            .catch(failed);
    };

    let over: MouseEvent | undefined;
    let held = false;
    let asking = false;
    const look = async (): Promise<void> => {
        if (!held || over === undefined) {
            canvas.style.cursor = '';
            return;
        }
        /* One question at a time; its answer asks again if the pointer moved. */
        if (asking) return;
        asking = true;
        const at = over;
        const to = await leadsTo(toLocal(at)).finally(() => (asking = false));
        if (held && over !== at) return look();
        canvas.style.cursor = held && to ? 'pointer' : '';
    };
    const update = (at: MouseEvent | undefined, key: boolean): void => {
        const idle = !key && !held;
        over = at;
        held = key;
        if (!idle) void look().catch(failed);
    };
    const onMove = (e: PointerEvent): void => update(e, followKey(e) && e.buttons === 0);
    const onLeave = (): void => update(undefined, false);
    const onKey = (e: KeyboardEvent): void => {
        if (over !== undefined && followKey(e) !== held) update(over, followKey(e));
    };

    canvas.addEventListener('pointerdown', onDown);
    canvas.addEventListener('click', onClick);
    canvas.addEventListener('pointermove', onMove);
    canvas.addEventListener('pointerleave', onLeave);
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKey);
    window.addEventListener('blur', onLeave);
    return () => {
        canvas.removeEventListener('pointerdown', onDown);
        canvas.removeEventListener('click', onClick);
        canvas.removeEventListener('pointermove', onMove);
        canvas.removeEventListener('pointerleave', onLeave);
        window.removeEventListener('keydown', onKey);
        window.removeEventListener('keyup', onKey);
        window.removeEventListener('blur', onLeave);
    };
}
