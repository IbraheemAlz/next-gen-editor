/* Issue #897 — the caret's way to where a picture was dropped. */
import { describe, expect, it } from 'vitest';
import { wayTo, type PagePoint } from './picture-drop';

const at = { x: 10, y: 20 };
const on = (page: number, band: PagePoint['band'] = null): PagePoint => ({ page, at, band });
const place = (page: number) => ({ type: 'PLACE_CARET_AT_POINT', page, at });

describe('wayTo', () => {
    it('in the text it is a click: cells, notes and text boxes the engine finds', () => {
        expect(wayTo(on(2))).toEqual([place(2)]);
        expect(wayTo(on(0, 'Header'))).toEqual([place(0)]);
        expect(wayTo(on(1), { area: 'Footnote', page: 1 })).toEqual([place(1)]);
        expect(wayTo(on(1), { area: 'TextBox', page: 1 })).toEqual([place(1)]);
    });

    it('while a header is edited: into it, into another band, or back to the text', () => {
        const header = { area: 'Header', page: 1 };
        expect(wayTo(on(1, 'Header'), header)).toEqual([place(1)]);
        expect(wayTo(on(2, 'Header'), header)).toEqual([
            { type: 'ENTER_HEADER_FOOTER', page: 2, area: 'Header' },
            place(2),
        ]);
        expect(wayTo(on(1, 'Footer'), header)).toEqual([
            { type: 'ENTER_HEADER_FOOTER', page: 1, area: 'Footer' },
            place(1),
        ]);
        expect(wayTo(on(1), header)).toEqual([{ type: 'EXIT_HEADER_FOOTER' }, place(1)]);
    });

    it('from a text box of a header as from the header (#162)', () => {
        const box = { area: 'TextBox', band: 'Header', page: 1 };
        expect(wayTo(on(1, 'Header'), box)).toEqual([place(1)]);
        expect(wayTo(on(2, 'Header'), box)).toEqual([
            { type: 'ENTER_HEADER_FOOTER', page: 2, area: 'Header' },
            place(2),
        ]);
        expect(wayTo(on(1), box)).toEqual([{ type: 'EXIT_HEADER_FOOTER' }, place(1)]);
    });
});
