import { describe, expect, it } from 'vitest';
import type { CommentSnapshot } from '@nge/core';
import { anchorOf, compareComments, placeNote, standsIn } from './commentPlace';

const comment = (id: number, more: Partial<CommentSnapshot> = {}): CommentSnapshot => ({
    id,
    author: 'A',
    date: '',
    text: `comment ${id}`,
    start_block: 0,
    start_offset: 0,
    end_block: 0,
    end_offset: 4,
    ...more,
});
const header = { area: 'Header', rid: 'rId7' } as const;

describe('placeNote', () => {
    it('is silent for a comment on text of the body', () => {
        expect(placeNote(comment(1))).toBeUndefined();
        expect(placeNote(comment(1, { start_offset: 4, end_block: 1, end_offset: 4 }))).toBeUndefined();
    });
    it('names the story the text is in (issue #264)', () => {
        expect(placeNote(comment(1, { story: header }))).toBe('Header');
        const note = { area: 'Footnote', rid: '2', marker: 'iv' } as const;
        expect(placeNote(comment(1, { story: note }))).toBe('Footnote iv');
    });
    it('says when the text is gone (issue #692), once for a thread', () => {
        const gone = { start_offset: 4 };
        expect(placeNote(comment(1, gone))).toBe('This comment is not on any text.');
        expect(placeNote(comment(2, { ...gone, parent_id: 1 }))).toBeUndefined();
    });
});

describe('standsIn', () => {
    it('is about the story that is open, the body when none is', () => {
        expect(standsIn(comment(1), undefined)).toBe(true);
        expect(standsIn(comment(1), header)).toBe(false);
        expect(standsIn(comment(1, { story: header }), undefined)).toBe(false);
        expect(standsIn(comment(1, { story: header }), header)).toBe(true);
        expect(standsIn(comment(1, { story: header }), { ...header, rid: 'rId8' })).toBe(false);
    });
});

describe('compareComments', () => {
    it('lists the body by its text, then the stories as they come', () => {
        const at = (id: number, block: number) => comment(id, { start_block: block });
        const list = [
            comment(4, { story: { area: 'Footer', rid: 'rId8' } }),
            at(9, 2),
            comment(1, { story: header, start_block: 1 }),
            at(7, 0),
            at(3, 2),
        ];
        expect(list.sort(compareComments).map((c) => c.id)).toEqual([7, 3, 9, 4, 1]);
    });
});

describe('anchorOf', () => {
    it('takes the full paths where the engine reports them (issue #254)', () => {
        const start_path = { steps: [{ kind: 'BLOCK' as const, idx: 3 }] };
        expect(anchorOf(comment(1, { start_path }))).toEqual({
            start: { path: start_path, offset: 0 },
            end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 4 },
        });
    });
});
