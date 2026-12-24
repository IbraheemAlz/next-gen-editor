/* Issue #332 - the #388 "does the engine equal what the user last saved?"
 * transition, shared by the worker and the main-thread EngineClient.
 * Issue #742 - fed by the ENGINE's own "the document changed" answer
 * (`documentChanged`: its revision moved across the command), not by the
 * command's class. */
import { describe, expect, it } from 'vitest';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { foldReply, nextCleanState } from './clean-state';

const cmd = (type: string, extra: Record<string, unknown> = {}): Command =>
    ({ type, ...extra }) as unknown as Command;
const evt = (type: string): Event => ({ type }) as unknown as Event;
const ok = evt('PAINTED');
const refused = evt('ERROR');
const saved = evt('DOCUMENT_SAVED');

/** One step of a session: the command, the engine's reply and whether the
 *  engine's document revision moved across it (what the worker reports). */
type Step = [Command, Event, boolean?];

/** Fold a whole session from a clean start. */
function fold(steps: Step[], from = true): boolean {
    return steps.reduce<boolean>(
        (clean, [c, e, changed]) => nextCleanState(clean, c, e, changed),
        from,
    );
}

describe('nextCleanState (#388) - without the engine signal', () => {
    /* `documentChanged` omitted: a reply that did not say (an older worker,
       a fake) falls back to the command's class, conservatively. */
    it('an accepted document-mutating command makes a clean document dirty', () => {
        expect(nextCleanState(true, cmd('INSERT_TEXT'), ok)).toBe(false);
        expect(nextCleanState(true, cmd('DELETE_AT_CARET'), ok)).toBe(false);
    });

    it('a dirty document stays dirty on further edits', () => {
        expect(nextCleanState(false, cmd('INSERT_TEXT'), ok)).toBe(false);
    });

    it('read-only / selection / view commands change nothing', () => {
        for (const type of ['HIT_TEST', 'GET_SELECTION_AS_CLIPBOARD']) {
            expect(nextCleanState(true, cmd(type), ok), type).toBe(true);
            expect(nextCleanState(false, cmd(type), ok), type).toBe(false);
        }
    });

    it('an unknown command type is treated conservatively, as a mutation', () => {
        // a newer wire message the generated table does not know: better a
        // spurious "unsaved changes" prompt than a silently lost edit
        expect(nextCleanState(true, cmd('NOT_A_COMMAND'), ok)).toBe(false);
        expect(nextCleanState(false, cmd('NOT_A_COMMAND'), ok)).toBe(false);
    });
});

describe('nextCleanState (#388) - what needs no engine signal', () => {
    it('commands that start a new document leave it clean, even from dirty', () => {
        for (const type of ['OPEN_DOCUMENT', 'LOAD_DOCX', 'RENDER_PAGE', 'CLOSE_DOCUMENT']) {
            for (const changed of [undefined, true, false]) {
                expect(nextCleanState(false, cmd(type), ok, changed), type).toBe(true);
                expect(nextCleanState(true, cmd(type), ok, changed), type).toBe(true);
            }
        }
    });

    it('SAVE_DOCX cleans only when the reply is DOCUMENT_SAVED', () => {
        expect(nextCleanState(false, cmd('SAVE_DOCX'), saved)).toBe(true);
        expect(nextCleanState(false, cmd('SAVE_DOCX'), ok)).toBe(false);
        expect(nextCleanState(true, cmd('SAVE_DOCX'), ok)).toBe(true);
    });

    it('a refused command (ERROR reply) changes nothing, whatever it was', () => {
        for (const changed of [undefined, true, false]) {
            expect(nextCleanState(true, cmd('INSERT_TEXT'), refused, changed)).toBe(true);
            expect(nextCleanState(false, cmd('INSERT_TEXT'), refused, changed)).toBe(false);
            expect(nextCleanState(false, cmd('SAVE_DOCX'), refused, changed)).toBe(false);
            expect(nextCleanState(false, cmd('OPEN_DOCUMENT'), refused, changed)).toBe(false);
        }
    });
});

describe('nextCleanState (#742) - File -> Save is a save', () => {
    /* File -> Save and Ctrl+S dispatch `SAVE_DOCUMENT { format: 'docx' }`,
       never `SAVE_DOCX`: before #742 the fold ignored it, so a document
       saved through the real UI stayed "unsaved" for good. */
    it('SAVE_DOCUMENT in the docx format that answered DOCUMENT_SAVED cleans', () => {
        expect(nextCleanState(false, cmd('SAVE_DOCUMENT', { format: 'docx' }), saved, false)).toBe(
            true,
        );
        expect(nextCleanState(false, cmd('SAVE_DOCUMENT', { format: 'docx' }), saved)).toBe(true);
    });

    it('and so does a template or a file with macros (#1193)', () => {
        for (const format of ['dotx', 'docm', 'dotm']) {
            const save = cmd('SAVE_DOCUMENT', { format });
            expect(nextCleanState(false, save, saved, false), format).toBe(true);
            expect(foldReply({ clean: false }, save, saved, false, 7), format).toEqual({
                clean: false,
                handedOut: 7,
            });
        }
    });

    it('a refused or unanswered docx save does not clean', () => {
        expect(nextCleanState(false, cmd('SAVE_DOCUMENT', { format: 'docx' }), refused)).toBe(false);
        expect(nextCleanState(false, cmd('SAVE_DOCUMENT', { format: 'docx' }), ok)).toBe(false);
    });

    it('an HTML / plain-text / PDF export is not a save of the document', () => {
        for (const format of ['html', 'plain_text', 'pdf']) {
            expect(nextCleanState(false, cmd('SAVE_DOCUMENT', { format }), saved, false), format).toBe(
                false,
            );
            expect(nextCleanState(true, cmd('SAVE_DOCUMENT', { format }), saved, false), format).toBe(
                true,
            );
        }
        expect(nextCleanState(false, cmd('EXPORT_PDF'), saved, false)).toBe(false);
    });
});

describe('nextCleanState (#742) - the engine decides, not the command class', () => {
    it('an accepted mutating command that left the revision alone keeps a clean document clean', () => {
        /* Bold on a collapsed caret, Undo with no history, Backspace at the
           start, a table command with nothing to do, Align to the current
           alignment on an engine that skips the step. */
        for (const type of [
            'TOGGLE_FORMATTING',
            'UNDO',
            'REDO',
            'DELETE_AT_CARET',
            'SPLIT_CELL',
            'SET_CELL_SHADING',
            'SET_TABLE_PROPERTIES',
            'MERGE_CELLS',
        ]) {
            expect(nextCleanState(true, cmd(type), ok, false), type).toBe(true);
        }
    });

    it('... and does not clean a document that is already dirty', () => {
        expect(nextCleanState(false, cmd('SPLIT_CELL'), ok, false)).toBe(false);
        expect(nextCleanState(false, cmd('UNDO'), ok, false)).toBe(false);
    });

    it('a command that moved the revision dirties, whatever its class', () => {
        expect(nextCleanState(true, cmd('INSERT_TEXT'), ok, true)).toBe(false);
        expect(nextCleanState(true, cmd('UNDO'), ok, true)).toBe(false);
        /* The engine's answer wins both ways: a command the table calls
           read-only that nevertheless changed the document is a change. */
        expect(nextCleanState(true, cmd('HIT_TEST'), ok, true)).toBe(false);
    });

    it('a command the table does not know is judged by the engine too', () => {
        expect(nextCleanState(true, cmd('NOT_A_COMMAND'), ok, false)).toBe(true);
        expect(nextCleanState(true, cmd('NOT_A_COMMAND'), ok, true)).toBe(false);
    });
});

describe('nextCleanState (#742) - whole sessions', () => {
    const open = cmd('OPEN_DOCUMENT');
    const type = cmd('INSERT_TEXT');
    const save = cmd('SAVE_DOCUMENT', { format: 'docx' });

    it('a no-op table command on a freshly opened document leaves it clean', () => {
        expect(fold([[open, ok], [cmd('SPLIT_CELL'), ok, false]])).toBe(true);
    });

    it('a no-op after a save keeps it clean; the next real edit dirties it', () => {
        const session: Step[] = [
            [open, ok],
            [type, ok, true],
            [save, saved, false],
            [cmd('TOGGLE_FORMATTING'), ok, false],
            [cmd('UNDO'), ok, false],
        ];
        expect(fold(session)).toBe(true);
        expect(fold([...session, [type, ok, true]])).toBe(false);
    });

    it('undoing back to the saved text stays unsaved (the revision moved)', () => {
        /* Decision (#742): the engine's revision counts history steps taken
           in either direction and keeps no content hash, so a document
           undone to the very text on disk is still a revision the file does
           not have. Clean means "no accepted command has moved the revision
           since the last save / open"; a spurious prompt is the safe error. */
        const session: Step[] = [
            [open, ok],
            [type, ok, true],
            [save, saved, false],
            [type, ok, true],
            [cmd('UNDO'), ok, true],
        ];
        expect(fold(session)).toBe(false);
        /* A later save is what cleans it, and the redo afterwards dirties it. */
        expect(fold([...session, [save, saved, false]])).toBe(true);
        expect(fold([...session, [save, saved, false], [cmd('REDO'), ok, true]])).toBe(false);
    });

    it('a refused edit between a save and a reload does not dirty it', () => {
        expect(fold([[open, ok], [type, ok, true], [save, saved], [type, refused, false]])).toBe(true);
    });

    it('a restarted engine (revision back at 0) cannot make a dirty document look clean', () => {
        /* The worker reports whether the counter moved ACROSS the command,
           so a respawn that restarts it is invisible to the fold: a dirty
           document stays dirty through any run of unchanged replies, and a
           clean one goes dirty on the first command that does move it. */
        expect(fold([[type, ok, false], [cmd('UNDO'), ok, false]], false)).toBe(false);
        expect(fold([[cmd('TOGGLE_FORMATTING'), ok, false], [type, ok, true]], true)).toBe(false);
    });

    it('an export between edits leaves the unsaved state alone', () => {
        const html = cmd('SAVE_DOCUMENT', { format: 'html' });
        expect(fold([[open, ok], [type, ok, true], [html, saved, false]])).toBe(false);
        expect(fold([[open, ok], [html, saved, false]])).toBe(true);
    });
});
