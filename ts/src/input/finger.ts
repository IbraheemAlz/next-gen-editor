/* Issue #1137 - what a finger on a page means is not known when it comes down:
 * the browser may take it for scrolling. It is a tap when the browser says so
 * (its `click`), and a press that is held says so itself: only some systems
 * have an event for that. No DOM here; `pointer.ts` acts on it. */

/** As long as Android and Windows wait. */
export const HOLD_MS = 500;
/** How far a finger that rests may wander, in CSS px. */
export const REST_PX = 10;

/** What it needs of a `PointerEvent`. */
export interface Contact {
    pointerId: number;
    /** `false`: a second finger, for zooming. */
    isPrimary: boolean;
    clientX: number;
    clientY: number;
}

export interface Finger<E extends Contact> {
    down(e: E): void;
    move(e: E): void;
    /** Lifted, or taken over by the browser. */
    end(e: E): void;
    /** The last press was held: what the browser makes of it (a click, a menu
     *  of its own) is not wanted. */
    held(): boolean;
    /** The page is gone. */
    forget(): void;
}

export function createFinger<E extends Contact>(onHold: (e: E) => void): Finger<E> {
    let resting: { e: E; timer: ReturnType<typeof setTimeout> } | undefined;
    let held = false;
    const forget = (): void => {
        clearTimeout(resting?.timer);
        resting = undefined;
    };
    return {
        down(e) {
            forget();
            held = false;
            if (!e.isPrimary) return;
            const timer = setTimeout(() => {
                resting = undefined;
                held = true;
                onHold(e);
            }, HOLD_MS);
            resting = { e, timer };
        },
        move(e) {
            if (resting?.e.pointerId !== e.pointerId) return;
            const { clientX, clientY } = resting.e;
            if (Math.hypot(e.clientX - clientX, e.clientY - clientY) > REST_PX) forget();
        },
        end(e) {
            if (resting?.e.pointerId === e.pointerId) forget();
        },
        held: () => held,
        forget,
    };
}
