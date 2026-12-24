import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { frameLife } from './printSurface';

/* Issue #849 - how long the hidden frame of a print stays. The browser's
 * dialog makes its pages from that frame, so it must outlive the dialog. */

const MINUTE = 60_000;

beforeEach(() => {
    vi.useFakeTimers();
});
afterEach(() => {
    vi.useRealTimers();
});

describe('frameLife', () => {
    it('keeps the frame while the dialog is open, however long, and ends it after', () => {
        const end = vi.fn();
        const life = frameLife(end);
        life.printed();
        life.blurred();
        vi.advanceTimersByTime(30 * MINUTE);
        expect(end).not.toHaveBeenCalled();
        life.focused();
        vi.advanceTimersByTime(2_000);
        expect(end).toHaveBeenCalledTimes(1);
    });

    it('knows a dialog that was up before print() returned', () => {
        const end = vi.fn();
        const life = frameLife(end);
        life.blurred();
        life.printed();
        vi.advanceTimersByTime(30 * MINUTE);
        expect(end).not.toHaveBeenCalled();
    });

    it("stays for the system's dialog that follows the browser's own", () => {
        const end = vi.fn();
        const life = frameLife(end);
        life.printed();
        life.blurred();
        life.focused();
        vi.advanceTimersByTime(300);
        life.blurred();
        vi.advanceTimersByTime(5 * MINUTE);
        expect(end).not.toHaveBeenCalled();
        life.focused();
        vi.advanceTimersByTime(2_000);
        expect(end).toHaveBeenCalledTimes(1);
    });

    it('ends after a minute when no dialog was ever seen', () => {
        const end = vi.fn();
        const life = frameLife(end);
        life.printed();
        /* The focus coming back from elsewhere is not a dialog closing. */
        life.focused();
        vi.advanceTimersByTime(MINUTE - 1);
        expect(end).not.toHaveBeenCalled();
        vi.advanceTimersByTime(1);
        expect(end).toHaveBeenCalledTimes(1);
    });

    it('ends soon after `afterprint`, and never once it was stopped', () => {
        const end = vi.fn();
        const life = frameLife(end);
        life.printed();
        life.afterPrint();
        vi.advanceTimersByTime(2_000);
        expect(end).toHaveBeenCalledTimes(1);
        life.afterPrint();
        life.stop();
        vi.advanceTimersByTime(2 * MINUTE);
        expect(end).toHaveBeenCalledTimes(1);
    });
});
