/**
 * Issue #1366 — the zooms the controls ask for, one after the other (no DOM,
 * no Solid; unit-tested).
 *
 * The engine answers a zoom when it has laid the pages out at it, down to the
 * caret. "+" and "-" counted from the zoom of the last answer, so every click
 * that came before the next one asked for the same zoom again and was lost. A
 * step counts from what was asked for last. While an answer is on the way only
 * the newest zoom waits: five quick clicks lay the pages out twice, not five
 * times.
 */
import { clampZoom } from './fitWidth';

export class ZoomAsks {
    /** Where the engine ends once all is answered; nothing is on its way without it. */
    private goal: number | undefined;
    private sent: number | undefined;
    private working: Promise<void> | undefined;

    constructor(private readonly send: (zoom: number) => Promise<unknown>) {}

    /** The zoom `delta` away from the one asked for last, else from the one
     *  that is `shown`. Two decimals: 1.0 + 0.1 is 1.1, not 1.1000000000000001. */
    step(shown: number, delta: number): number {
        return clampZoom(Math.round(((this.goal ?? shown) + delta) * 100) / 100);
    }

    /** Done once the engine has answered it, or a newer one. */
    ask(zoom: number): Promise<void> {
        this.goal = clampZoom(zoom);
        return (this.working ??= this.work());
    }

    /** Somebody else sets the zoom from here on ("Fit width"): what still
     *  waits is not asked for any more. */
    drop(): void {
        this.goal = this.sent;
    }

    private async work(): Promise<void> {
        try {
            while (this.goal !== undefined && this.goal !== this.sent) {
                this.sent = this.goal;
                await this.send(this.sent);
            }
        } catch {
            /* The engine went away meanwhile. It comes back with the zoom it
               had, and the next step counts from that. */
        } finally {
            this.goal = undefined;
            this.sent = undefined;
            this.working = undefined;
        }
    }
}
