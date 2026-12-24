/* Issue #345 - the event log never sees an encrypted document's password.
 * Issue #708 - a layout-resolved command is journalled as the engine's
 * resolved form.
 * Issue #831 - a row says when its command recorded a change.
 * Issue #1350 - and which clock an edit of a date read. */
import { describe, expect, it, vi } from 'vitest';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { commandMeta } from '@nge/core/command-meta';
import {
    isJournalled,
    journalEntry,
    journalSafe,
    readAt,
    recordedAt,
    replayOf,
} from './journal-safe';

describe('journalSafe (#345)', () => {
    it('strips OPEN_DOCUMENT.password and keeps every other field', () => {
        const bytes = new Uint8Array([1, 2, 3]);
        const open = {
            type: 'OPEN_DOCUMENT',
            bytes,
            format: 'docx',
            name: 'locked.docx',
            password: 'pass',
        } as unknown as Command;
        const safe = journalSafe(open) as Record<string, unknown>;
        expect('password' in safe).toBe(false);
        expect(safe.type).toBe('OPEN_DOCUMENT');
        expect(safe.bytes).toBe(bytes);
        expect(safe.name).toBe('locked.docx');
        expect(safe.format).toBe('docx');
        /* The caller's command is not mutated. */
        expect((open as unknown as { password: string }).password).toBe('pass');
    });

    it('returns a command without secrets unchanged (same object)', () => {
        const plain = {
            type: 'OPEN_DOCUMENT',
            bytes: new Uint8Array(),
            format: 'docx',
        } as unknown as Command;
        expect(journalSafe(plain)).toBe(plain);
        const typing = { type: 'INSERT_TEXT', text: 'pass' } as unknown as Command;
        expect(journalSafe(typing)).toBe(typing);
    });

    it('of a new password it says only that there is one (#445)', () => {
        const set: Command = { type: 'SET_DOCUMENT_PASSWORD', password: 'pass' };
        expect(journalSafe(set)).toEqual({ type: 'SET_DOCUMENT_PASSWORD', withheld: true });
        /* An empty one removes the password: nothing is withheld. */
        const removed: Command = { type: 'SET_DOCUMENT_PASSWORD' };
        expect(journalSafe({ ...removed, password: '' })).toEqual(removed);
        expect(journalSafe(removed)).toBe(removed);
    });

    /* Issue #447 - what the engine wrote in its place stands (`proven`, the
     * hash of the file); where it could not, a replay unlocks nothing and locks
     * nothing that nobody could unlock. */
    it('of the password of a protection it says nothing', () => {
        const stop: Command = { type: 'STOP_PROTECTION', password: 'pass' };
        expect(journalSafe(stop)).toEqual({ type: 'STOP_PROTECTION' });
        const proven: Command = { type: 'STOP_PROTECTION', proven: true };
        expect(journalSafe(proven)).toBe(proven);
        const protect: Command = { type: 'PROTECT_DOCUMENT', mode: 'forms', password: 'pass' };
        expect(journalSafe(protect)).toEqual({
            type: 'PROTECT_DOCUMENT',
            mode: 'forms',
            withheld: true,
        });
        const open: Command = { type: 'PROTECT_DOCUMENT', mode: 'forms' };
        expect(journalSafe(open)).toBe(open);
    });
});

describe('isJournalled', () => {
    it('is what `bridge::meta` says, refused or not', () => {
        for (const ok of [true, false]) {
            expect(isJournalled({ type: 'PING' }, ok)).toBe(true);
            expect(isJournalled({ type: 'INSERT_TEXT', text: 'x' } as Command, ok)).toBe(true);
            expect(isJournalled({ type: 'REQUEST_STATS' }, ok)).toBe(false);
        }
    });

    it('but for a password the engine did not take (#445)', () => {
        const set: Command = { type: 'SET_DOCUMENT_PASSWORD', password: 'x'.repeat(256) };
        expect(isJournalled(set, true)).toBe(true);
        expect(isJournalled(set, false)).toBe(false);
    });
});

describe('isJournalled', () => {
    const kept = (type: string): boolean => isJournalled({ type } as Command);

    it('keeps what a later command depends on, not what only reads', () => {
        for (const type of ['INSERT_TEXT', 'MOVE_CARET', 'SET_ZOOM', 'PING']) {
            expect(kept(type), type).toBe(true);
        }
        for (const type of ['HIT_TEST', 'REQUEST_PAINT', 'SNAPSHOT', 'RECOVER']) {
            expect(kept(type), type).toBe(false);
        }
    });

    it('keeps no font: the page gives every engine its fonts anew (#909)', () => {
        expect(kept('LOAD_FONT')).toBe(false);
        expect(kept('SET_FONT_PRIORITY')).toBe(false);
    });

    it('keeps no switch of the marks: the page tells every engine (#1261)', () => {
        expect(kept('SET_FORMATTING_MARKS')).toBe(false);
    });
});

describe('journalEntry (#708)', () => {
    const restore = { type: 'RESTORE_SELECTION', state: new Uint8Array([7]) } as unknown as Command;

    it('asks the engine for the resolved form of every pointer / geometry move', () => {
        const resolved: Command[] = [
            { type: 'PLACE_CARET_AT_POINT', page: 0, at: { x: 1, y: 2 } },
            { type: 'EXTEND_SELECTION_TO_POINT', page: 0, at: { x: 1, y: 2 } },
            { type: 'SELECT_WORD_AT', at: { x: 1, y: 2 } },
            { type: 'SELECT_PARAGRAPH_AT', at: { x: 1, y: 2 } },
            { type: 'SELECT_CELL_AT', at: { x: 1, y: 2 } },
            {
                type: 'SELECT_UNITS_IN_PAGE',
                page: 0,
                from: { x: 1, y: 2 },
                to: { x: 1, y: 2 },
                unit: 'Word',
            },
            { type: 'MOVE_CARET', direction: 'Down', extend: false },
            { type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' },
        ] as unknown as Command[];
        for (const cmd of resolved) {
            expect(commandMeta(cmd.type).journal, cmd.type).toBe('resolved');
            const resolve = vi.fn(() => restore);
            expect(journalEntry(cmd, true, resolve)).toBe(restore);
            expect(resolve).toHaveBeenCalledWith(cmd, true);
        }
    });

    it('passes the reply outcome through (a refused move journals the unchanged session)', () => {
        const click = { type: 'PLACE_CARET_AT_POINT', page: 0, at: { x: 1, y: 2 } } as unknown as Command;
        const resolve = vi.fn(() => restore);
        journalEntry(click, false, resolve);
        expect(resolve).toHaveBeenCalledWith(click, false);
    });

    it('asks the engine for the name of a font (#430)', () => {
        const format = (font_family: string) =>
            ({ type: 'APPLY_FORMATTING', attrs: { font_family } }) as unknown as Command;
        expect(commandMeta('APPLY_FORMATTING').journal).toBe('named');
        const named = format('HP Simplified');
        expect(journalEntry(format('house'), true, () => named)).toBe(named);
    });

    it('asks the engine whether there was a step to take (#1428)', () => {
        for (const type of ['UNDO', 'REDO'] as const) {
            expect(journalEntry({ type }, true, () => restore)).toBe(restore);
        }
    });

    it('journals every other logged command as sent, without asking the engine', () => {
        const resolve = vi.fn(() => restore);
        for (const cmd of [
            { type: 'INSERT_TEXT', text: 'x' },
            { type: 'SET_SELECTION', range: {}, caret: {} },
            { type: 'SELECT_ALL' },
            { type: 'EXIT_HEADER_FOOTER' },
            { type: 'PING' },
            restore,
        ] as unknown as Command[]) {
            expect(journalEntry(cmd, true, resolve)).toBe(cmd);
        }
        expect(resolve).not.toHaveBeenCalled();
    });

    it('strips the password of an as-sent open (#345)', () => {
        const open = {
            type: 'OPEN_DOCUMENT',
            bytes: new Uint8Array(),
            format: 'docx',
            password: 'pass',
        } as unknown as Command;
        expect('password' in (journalEntry(open, true, () => restore) as object)).toBe(false);
    });

    it('keeps the command as sent when the engine cannot resolve it', () => {
        const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
        const click = { type: 'SELECT_WORD_AT', at: { x: 1, y: 2 } } as unknown as Command;
        expect(
            journalEntry(click, true, () => {
                throw new Error('engine gone');
            }),
        ).toBe(click);
        expect(warn).toHaveBeenCalled();
        warn.mockRestore();
    });
});

describe('the time of a tracked change (#831)', () => {
    const letter = { type: 'INSERT_TEXT', text: 'x' } as unknown as Command;

    it('stands in the row of its command, and in front of it in a replay', () => {
        const row = recordedAt(letter, '2026-12-24T09:00:00Z');
        expect(letter, 'what was sent stays as it is').toEqual({ type: 'INSERT_TEXT', text: 'x' });
        expect(replayOf(row)).toEqual([
            {
                type: 'SET_REVIEW_IDENTITY',
                author: '',
                date: '2026-12-24T09:00:00Z',
                next_only: true,
            },
            letter,
        ]);
    });

    it('is in no row of a command that recorded nothing', () => {
        expect(recordedAt(letter, undefined)).toBe(letter);
        expect(replayOf(letter)).toEqual([letter]);
    });
});

describe('the clock an edit of a date read (#1350)', () => {
    const erase: Command = { type: 'DELETE_AT_CARET', forward: false, by_word: false };
    const clock: Command = {
        type: 'SET_RENDER_DATE',
        year: 2026,
        month: 12,
        day: 24,
        hour: 9,
        minute: 5,
        second: 7,
    };

    it('stands in its row, and in front of it in a replay', () => {
        const row = readAt(erase, clock);
        expect(erase, 'what was sent stays as it is').not.toHaveProperty('read_clock');
        expect(replayOf(row)).toEqual([clock, erase]);
    });

    it('stands beside the time of a tracked change', () => {
        const row = readAt(recordedAt(erase, '2026-12-24T09:00:00Z'), clock);
        const replayed = replayOf(row);
        expect(replayed.map((cmd) => cmd.type)).toEqual([
            'SET_RENDER_DATE',
            'SET_REVIEW_IDENTITY',
            'DELETE_AT_CARET',
        ]);
        expect(replayed.at(-1)).toEqual(erase);
    });

    it('is in no row of a command that read none', () => {
        expect(readAt(erase, undefined)).toBe(erase);
    });
});
