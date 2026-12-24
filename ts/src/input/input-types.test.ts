/* Issue #673 — every `beforeinput` the browser sends does something or says why
 * not. The list is the Input Events specification's (level 2, section 4.1.3). */
import { describe, expect, it } from 'vitest';
import { planInput, type InputPlan, type InputRequest } from './input-types';

const plan = (inputType: string, data: string | null = null, selected = false): InputPlan =>
    planInput({ inputType, data }, selected);
const erase = (forward: boolean, by_word = false) => ({
    type: 'DELETE_AT_CARET',
    forward,
    by_word,
});
const reach = (direction: string) => ({ type: 'MOVE_CARET', direction, extend: true });

const TYPES = [
    'insertText',
    'insertReplacementText',
    'insertLineBreak',
    'insertParagraph',
    'insertOrderedList',
    'insertUnorderedList',
    'insertHorizontalRule',
    'insertFromYank',
    'insertFromDrop',
    'insertFromPaste',
    'insertFromPasteAsQuotation',
    'insertTranspose',
    'insertCompositionText',
    'insertLink',
    'insertFromComposition',
    'deleteWordBackward',
    'deleteWordForward',
    'deleteSoftLineBackward',
    'deleteSoftLineForward',
    'deleteEntireSoftLine',
    'deleteHardLineBackward',
    'deleteHardLineForward',
    'deleteByDrag',
    'deleteByCut',
    'deleteContent',
    'deleteContentBackward',
    'deleteContentForward',
    'deleteByComposition',
    'deleteCompositionText',
    'historyUndo',
    'historyRedo',
    'formatBold',
    'formatSetBlockTextDirection',
];

describe('planInput', () => {
    it('answers every type: with commands, with words, or because a composition has it', () => {
        for (const type of TYPES) {
            const got = plan(type, 'rtl');
            if (got.kind === 'post') expect(got.commands.length, type).toBeGreaterThan(0);
            if (got.kind === 'refuse') expect(got.why, type).toMatch(/^Not.*\.$/);
            if (got.kind === 'leave') expect(type).toMatch(/composition/i);
        }
    });

    it('letters, Enter and the deletions name no place', () => {
        expect(plan('insertText', 'a')).toEqual({
            kind: 'post',
            commands: [{ type: 'INSERT_TEXT', at: undefined, text: 'a' }],
        });
        for (const enter of ['insertLineBreak', 'insertParagraph']) {
            expect(plan(enter)).toEqual({
                kind: 'post',
                commands: [{ type: 'SPLIT_PARAGRAPH', at: undefined }],
            });
        }
        expect(plan('deleteContentBackward')).toEqual({ kind: 'post', commands: [erase(false)] });
        expect(plan('deleteWordForward')).toEqual({ kind: 'post', commands: [erase(true, true)] });
    });

    it('a deletion of the line reaches its end first, a selection goes alone', () => {
        for (const kind of ['Soft', 'Hard']) {
            expect(plan(`delete${kind}LineBackward`)).toEqual({
                kind: 'post',
                commands: [reach('LineHome'), erase(false)],
            });
            expect(plan(`delete${kind}LineForward`)).toEqual({
                kind: 'post',
                commands: [reach('LineEnd'), erase(true)],
            });
            expect(plan(`delete${kind}LineBackward`, null, true)).toEqual({
                kind: 'post',
                commands: [erase(false)],
            });
        }
    });

    it('the browser’s own Undo and Redo are the document’s', () => {
        expect(plan('historyUndo')).toEqual({ kind: 'post', commands: [{ type: 'UNDO' }] });
        expect(plan('historyRedo')).toEqual({ kind: 'post', commands: [{ type: 'REDO' }] });
    });

    it('text the browser brings goes in as plain text', () => {
        const paste = { kind: 'post', commands: [{ type: 'PASTE_PLAIN', text: 'abc' }] };
        expect(plan('insertFromDrop', 'abc')).toEqual(paste);
        const dataTransfer = { getData: (type: string) => (type === 'text/plain' ? 'abc' : '') };
        const drop: InputRequest = { inputType: 'insertFromDrop', data: null, dataTransfer };
        expect(planInput(drop, false)).toEqual(paste);
        expect(plan('insertFromDrop')).toEqual({ kind: 'post', commands: [] });
    });

    it('a correction goes in for the selected word, never for a guessed one', () => {
        expect(plan('insertReplacementText', 'the', true)).toEqual({
            kind: 'post',
            commands: [{ type: 'INSERT_TEXT', at: undefined, text: 'the' }],
        });
        const alone = plan('insertReplacementText', 'the');
        expect(alone).toMatchObject({ kind: 'refuse', why: expect.stringContaining('“the”') });
        const long = plan('insertReplacementText', '\u{1F600}'.repeat(200));
        expect(long).toMatchObject({
            why: expect.stringContaining(`“${'\u{1F600}'.repeat(40)}…”`),
        });
    });

    it('a writing direction is the paragraph’s', () => {
        expect(plan('formatSetBlockTextDirection', 'rtl')).toEqual({
            kind: 'post',
            commands: [{ type: 'SET_PARAGRAPH_DIRECTION', direction: 'Rtl' }],
        });
        expect(plan('formatSetBlockTextDirection', null)).toEqual({ kind: 'post', commands: [] });
    });
});
