/* Issue #847 - the Format Painter: one paint, locked on, put down. */
import { describe, expect, it } from 'vitest';
import type { EngineHandle } from './EngineProvider';
import { createFormatPainter, formatPainterFor } from './formatPainter';
import type { Command, Event } from './types';
import { onUiRequest, requestUi } from './uiRequests';

function painter() {
    const posted: string[] = [];
    return { posted, p: createFormatPainter((cmd) => posted.push(cmd.type)) };
}

describe('createFormatPainter', () => {
    it('a click copies and paints once', () => {
        const { posted, p } = painter();
        p.paint();
        expect(posted).toEqual([]);
        p.press();
        expect(p.mode()).toBe('once');
        p.paint();
        p.paint();
        expect(posted).toEqual(['COPY_FORMATTING', 'PASTE_FORMATTING']);
        expect(p.mode()).toBe('off');
    });

    it('a double click keeps it on, copying once', () => {
        const { posted, p } = painter();
        p.press();
        p.lock();
        p.paint();
        p.paint();
        expect(posted).toEqual(['COPY_FORMATTING', 'PASTE_FORMATTING', 'PASTE_FORMATTING']);
        expect(p.mode()).toBe('locked');
        expect(p.cancel()).toBe(true);
        expect(p.cancel()).toBe(false);
        p.paint();
        expect(posted).toHaveLength(3);
    });

    it('another click puts it down; a double click on a locked one copies afresh', () => {
        const { posted, p } = painter();
        p.press();
        p.press();
        expect(p.mode()).toBe('off');
        p.lock();
        p.press();
        p.lock();
        expect(p.mode()).toBe('locked');
        expect(posted).toEqual(['COPY_FORMATTING', 'COPY_FORMATTING', 'COPY_FORMATTING']);
    });
});

describe('per engine', () => {
    const engine = () => {
        const posted: Command[] = [];
        const listeners: ((e: Event) => void)[] = [];
        const handle = {
            dispatch: (cmd: Command) => {
                posted.push(cmd);
                return Promise.resolve({ type: 'PONG' } as unknown as Event);
            },
            subscribe: (fn: (e: Event) => void) => {
                listeners.push(fn);
                return () => {};
            },
        } as unknown as EngineHandle;
        return { posted, handle, emit: (e: unknown) => listeners.forEach((fn) => fn(e as Event)) };
    };

    it('one painter for the button, the keys and the pointer; a new document puts it down', () => {
        const { posted, handle, emit } = engine();
        const p = formatPainterFor(handle);
        expect(formatPainterFor(handle)).toBe(p);
        expect(formatPainterFor(engine().handle)).not.toBe(p);
        p.lock();
        expect(posted).toEqual([{ type: 'COPY_FORMATTING' }]);
        emit({ type: 'SELECTION_CHANGED' });
        expect(p.mode()).toBe('locked');
        for (const type of ['DOCUMENT_LOADED', 'DOCUMENT_CLOSED']) {
            p.lock();
            emit({ type });
            expect(p.mode()).toBe('off');
        }
    });

    it('a dialog key reaches the mounted component of its own engine', () => {
        const { handle } = engine();
        let opened = 0;
        requestUi(handle, 'font-dialog');
        const off = onUiRequest(handle, 'font-dialog', () => (opened += 1));
        requestUi(handle, 'font-dialog');
        requestUi(engine().handle, 'font-dialog');
        off();
        requestUi(handle, 'font-dialog');
        expect(opened).toBe(1);
    });
});
