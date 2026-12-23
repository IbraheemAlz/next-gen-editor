/* Issue #737 - the Fit-width zoom. `fitZoomFor` is a function of the
 * viewport's width and the ENGINE's page width and nothing else; the ledger
 * tracks the asks really in flight. The first describe replays the failure
 * the issue measured (1400x900: expected 1.28, latched 1.62) against the old
 * derivation to show what the new inputs rule out. */
import { describe, expect, it } from 'vitest';
import {
    A4_WIDTH_CSS,
    clampZoom,
    fitZoomFor,
    FitRequestLedger,
    MAX_ZOOM,
    MIN_ZOOM,
    sameZoom,
} from './fitWidth';

const A4_CSS = 793.73;
/** 1400 px window, 320 px rail, paddings: the content width of the issue. */
const AVAIL = 1016;

/** The pre-#737 derivation: the page's 100 % width = card width ÷ zoom. */
const legacyFit = (avail: number, cardWidth: number, zoom: number): number =>
    clampZoom(Math.floor((avail / (cardWidth / zoom)) * 100) / 100);

describe('fitZoomFor (#737)', () => {
    it('fills the viewport with the engine page width: 1016 / 793.73 -> 1.28', () => {
        expect(fitZoomFor(AVAIL, A4_CSS)).toBe(1.28);
    });

    it('is a function of the viewport and the page width ONLY - a card that lags the zoom cannot move it', () => {
        /* The refit that lands between the zoom's reply and the repaint: the
           zoom signal already says 128 %, the page card is still the 100 %
           one (794 px). The old derivation divides one by the other. */
        const zoomSignal = 1.28;
        const staleCard = 794;
        expect(legacyFit(AVAIL, staleCard, zoomSignal)).toBe(1.63); // the latched wrong zoom
        /* New: neither the card nor the zoom signal is an input. */
        expect(fitZoomFor(AVAIL, A4_CSS)).toBe(1.28);
        /* ... and a refit one frame later, with the card caught up, agrees. */
        expect(legacyFit(AVAIL, 1016, zoomSignal)).toBe(1.28);
        expect(fitZoomFor(AVAIL, A4_CSS)).toBe(1.28);
    });

    it('the old derivation also disagreed with itself on the card\'s own width at 100 %', () => {
        /* 794 (ceil'd device px) ÷ 1 -> 1.27, the engine's 793.73 -> 1.28. */
        expect(legacyFit(AVAIL, 794, 1)).toBe(1.27);
        expect(fitZoomFor(AVAIL, A4_CSS)).toBe(1.28);
    });

    it('floors to a whole percent so the page never overflows', () => {
        expect(fitZoomFor(1000, A4_CSS)).toBe(1.25);
        expect(fitZoomFor(793, A4_CSS)).toBe(0.99); // 0.9991 floors down, never up to 1
        expect(fitZoomFor(794, A4_CSS)).toBe(1);
    });

    it('fits a landscape / custom first section by its own width', () => {
        const landscape = 1122.53;
        expect(fitZoomFor(AVAIL, landscape)).toBe(0.9);
    });

    it('falls back to A4 portrait before the engine reported a page width', () => {
        expect(fitZoomFor(AVAIL, undefined)).toBe(fitZoomFor(AVAIL, A4_WIDTH_CSS));
        expect(fitZoomFor(AVAIL, 0)).toBe(fitZoomFor(AVAIL, A4_WIDTH_CSS));
        expect(fitZoomFor(AVAIL, -3)).toBe(fitZoomFor(AVAIL, A4_WIDTH_CSS));
    });

    it('clamps to the engine\'s zoom range', () => {
        expect(fitZoomFor(10, A4_CSS)).toBe(MIN_ZOOM);
        expect(fitZoomFor(100_000, A4_CSS)).toBe(MAX_ZOOM);
    });

    it('has nothing to fit into without a positive width', () => {
        expect(fitZoomFor(0, A4_CSS)).toBeNull();
        expect(fitZoomFor(-1, A4_CSS)).toBeNull();
        expect(fitZoomFor(Number.NaN, A4_CSS)).toBeNull();
    });
});

describe('sameZoom', () => {
    it('is the half-percent the engine round trip can move a zoom by', () => {
        expect(sameZoom(1.28, 1.2801)).toBe(true);
        expect(sameZoom(1.28, 1.27)).toBe(false);
    });
});

describe('FitRequestLedger (#737)', () => {
    it('asks once for a zoom whose reply is in flight (the observer\'s initial callback is swallowed)', () => {
        const ledger = new FitRequestLedger();
        const first = ledger.plan(1.28, 1);
        expect(first).toEqual({ zoom: 1.28 });
        expect(ledger.plan(1.28, 1)).toBeNull();
        expect(ledger.inFlight()).toEqual([first]);
    });

    it('forgets an ask once its zoom has landed, so a later fit with another result is asked for', () => {
        const ledger = new FitRequestLedger();
        /* The wrong ask the issue latched: 1.62. */
        ledger.plan(1.62, 1);
        expect(ledger.landed(1.62)).toBe(true);
        expect(ledger.inFlight()).toEqual([]);
        /* The corrective refit (right inputs now) is NOT swallowed by the
           old target - the engine is at 1.62 and the fit says 1.28. */
        expect(ledger.plan(1.28, 1.62)).toEqual({ zoom: 1.28 });
        expect(ledger.landed(1.28)).toBe(true);
        /* ... and once at 1.28 the same fit is a no-op. */
        expect(ledger.plan(1.28, 1.28)).toBeNull();
    });

    it('asks again while an older ask is in flight when the fit changed, and the replies land in order', () => {
        const ledger = new FitRequestLedger();
        ledger.plan(1.62, 1);
        const corrective = ledger.plan(1.28, 1);
        expect(corrective).toEqual({ zoom: 1.28 });
        expect(ledger.inFlight().map((r) => r.zoom)).toEqual([1.62, 1.28]);
        /* The mode's own zoom lands twice; neither is "another control". */
        expect(ledger.landed(1.62)).toBe(true);
        expect(ledger.inFlight().map((r) => r.zoom)).toEqual([1.28]);
        expect(ledger.landed(1.28)).toBe(true);
        expect(ledger.inFlight()).toEqual([]);
    });

    it('compares a fit with the zoom the engine will END on, not the one it is at', () => {
        const ledger = new FitRequestLedger();
        ledger.plan(1.28, 1);
        /* The window grew back before the reply: the fit is 1.0 = the zoom
           the engine is still at, but it will end on 1.28 -> ask 1.0. */
        expect(ledger.plan(1, 1)).toEqual({ zoom: 1 });
        expect(ledger.landed(1.28)).toBe(true);
        expect(ledger.landed(1)).toBe(true);
    });

    it('treats a zoom nobody asked for as another control\'s (the mode ends)', () => {
        const ledger = new FitRequestLedger();
        ledger.plan(1.28, 1);
        expect(ledger.landed(0.75)).toBe(false);
        /* A fit that finds the engine already there still defends that zoom. */
        const there = new FitRequestLedger();
        expect(there.plan(1.28, 1.28)).toBeNull();
        expect(there.landed(2)).toBe(false);
    });

    it('does not defend a zoom before it asked for anything (no viewport yet)', () => {
        expect(new FitRequestLedger().landed(2)).toBe(true);
    });

    it('settling an ask that never lands (refused, trapped) drops it', () => {
        const ledger = new FitRequestLedger();
        const req = ledger.plan(1.28, 1)!;
        ledger.settle(req);
        expect(ledger.inFlight()).toEqual([]);
        /* Nothing is "in flight" any more: the same fit is asked again. */
        expect(ledger.plan(1.28, 1)).toEqual({ zoom: 1.28 });
        /* Settling an ask that already landed is a no-op. */
        const second = ledger.plan(1.5, 1.28)!;
        expect(ledger.landed(1.5)).toBe(true);
        ledger.settle(second);
        expect(ledger.inFlight()).toEqual([]);
    });

    it('reset forgets asks and the held zoom', () => {
        const ledger = new FitRequestLedger();
        ledger.plan(1.28, 1);
        ledger.reset();
        expect(ledger.inFlight()).toEqual([]);
        expect(ledger.landed(3)).toBe(true);
    });
});
