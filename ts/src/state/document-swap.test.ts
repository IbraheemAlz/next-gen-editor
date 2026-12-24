import { describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import { onDocumentSwap } from './document-swap';

/* Issue #399 - File > New / Close replace the document exactly as an open
 * does, though they answer with a plain SELECTION_CHANGED. */

function setup() {
    const observers = new Set<(cmd: Command, evt: Event) => void>();
    const swapped = vi.fn();
    const off = onDocumentSwap(
        {
            onCommandReply: (fn) => {
                observers.add(fn);
                return () => observers.delete(fn);
            },
        },
        swapped,
    );
    const reply = (cmd: string, evt: string) => {
        for (const fn of observers) fn({ type: cmd } as Command, { type: evt } as Event);
    };
    return { swapped, off, reply };
}

describe('onDocumentSwap', () => {
    it('hears an open and a close, whatever they answer', () => {
        const { swapped, reply } = setup();
        reply('OPEN_DOCUMENT', 'DOCUMENT_LOADED');
        expect(swapped).toHaveBeenCalledTimes(1);
        reply('LOAD_DOCX', 'DOCUMENT_LOADED');
        expect(swapped).toHaveBeenCalledTimes(2);
        reply('CLOSE_DOCUMENT', 'SELECTION_CHANGED');
        expect(swapped).toHaveBeenCalledTimes(3);
    });

    it('stays quiet for a refused open and for everything else', () => {
        const { swapped, reply } = setup();
        reply('OPEN_DOCUMENT', 'ERROR');
        reply('INSERT_TEXT', 'SELECTION_CHANGED');
        reply('GO_TO_PAGE', 'SELECTION_CHANGED');
        expect(swapped).not.toHaveBeenCalled();
    });

    it('stops when told to', () => {
        const { swapped, off, reply } = setup();
        off();
        reply('CLOSE_DOCUMENT', 'SELECTION_CHANGED');
        expect(swapped).not.toHaveBeenCalled();
    });
});
