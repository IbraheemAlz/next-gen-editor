/* Issue #149 — Ctrl/Cmd+click follows the link under the pointer: an address
 * opens beside the editor, a place in the document takes the caret there. A
 * cross-reference leads to a place like any link (issue #1035).
 * While the key is held, the pointer over a link that can be followed is a
 * hand.
 *
 * The press stays an ordinary click (`pointer.ts` puts the caret where it
 * lands), so nothing changes where there is no link.
 *
 * Issue #894 — a selected floating picture is moved by a layer over the
 * canvas, which can come up between the press and the release of the click
 * that selects it. So the page card listens, for the canvas and that layer. */
import { goToPlace, openExternalLink, type EngineHandle, type LinkDestination } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import type { Point } from '../engine/types';

/** Pointer travel (CSS px) past which a press-release is a drag. */
const CLICK_SLOP_PX = 4;

/** Not with Alt: AltGr reaches the page as Ctrl+Alt on Windows (#678). */
const followKey = (e: MouseEvent | KeyboardEvent): boolean =>
    (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;

/** The page itself, or the layer over its selected picture. */
const pageUnder = (e: Event): HTMLElement | undefined =>
    e.target instanceof HTMLElement && e.target.matches('canvas, .image-body-drag')
        ? e.target
        : undefined;

/** Open an address beside the editor, or take the caret to a bookmark and show
 *  it near the top of the view (issue #1092). */
export async function followLink(
    client: EngineClient,
    to: { url: string } | { place: string },
): Promise<void> {
    if ('url' in to) {
        openExternalLink(to.url);
        return;
    }
    /* The same cast as in `sdk-bridge.tsx`: the client is the engine. */
    await goToPlace(client as unknown as EngineHandle, { type: 'BOOKMARK', name: to.place });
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
    const card = canvas.closest<HTMLElement>('[data-page-index]') ?? canvas;

    /* A press that has moved is a drag wherever it ends: with Ctrl, selected
       text brought back to where it was is copied nowhere (issue #1239), and
       opens nothing. */
    let press: { x: number; y: number } | undefined;
    const goneFrom = (e: MouseEvent): void => {
        const far = press && Math.hypot(e.clientX - press.x, e.clientY - press.y);
        if (far !== undefined && far > CLICK_SLOP_PX) press = undefined;
    };
    const onDown = (e: PointerEvent): void => {
        press = e.button === 0 && pageUnder(e) ? { x: e.clientX, y: e.clientY } : undefined;
    };
    const onClick = (e: MouseEvent): void => {
        goneFrom(e);
        if (!press || !followKey(e) || e.detail > 1) return;
        void leadsTo(toLocal(e))
            .then(async (to) => {
                if (to?.type === 'URL') await followLink(client, to);
                if (to?.type === 'PLACE') await followLink(client, { place: to.name });
            })
            .catch(failed);
    };

    /* What shows the hand. */
    let hand: HTMLElement | undefined;
    const showHand = (on: HTMLElement | undefined): void => {
        if (hand !== on) hand?.style.removeProperty('cursor');
        hand = on;
        on?.style.setProperty('cursor', 'pointer');
    };
    let over: MouseEvent | undefined;
    let held = false;
    let asking = false;
    const look = async (): Promise<void> => {
        if (!held || over === undefined) {
            showHand(undefined);
            return;
        }
        /* One question at a time; its answer asks again if the pointer moved. */
        if (asking) return;
        asking = true;
        const at = over;
        const to = await leadsTo(toLocal(at)).finally(() => (asking = false));
        if (held && over !== at) return look();
        showHand(held && to ? pageUnder(at) : undefined);
    };
    const update = (at: MouseEvent | undefined, key: boolean): void => {
        const idle = !key && !held;
        over = at;
        held = key;
        if (!idle) void look().catch(failed);
    };
    const onMove = (e: PointerEvent): void => {
        goneFrom(e);
        if (pageUnder(e)) update(e, followKey(e) && e.buttons === 0);
        else onLeave();
    };
    const onLeave = (): void => update(undefined, false);
    const onKey = (e: KeyboardEvent): void => {
        if (over !== undefined && followKey(e) !== held) update(over, followKey(e));
    };

    /* That layer keeps its press to itself. */
    card.addEventListener('pointerdown', onDown, true);
    card.addEventListener('click', onClick);
    card.addEventListener('pointermove', onMove);
    card.addEventListener('pointerleave', onLeave);
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKey);
    window.addEventListener('blur', onLeave);
    return () => {
        card.removeEventListener('pointerdown', onDown, true);
        card.removeEventListener('click', onClick);
        card.removeEventListener('pointermove', onMove);
        card.removeEventListener('pointerleave', onLeave);
        window.removeEventListener('keydown', onKey);
        window.removeEventListener('keyup', onKey);
        window.removeEventListener('blur', onLeave);
    };
}
