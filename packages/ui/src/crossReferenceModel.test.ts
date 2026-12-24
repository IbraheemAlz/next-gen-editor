import { describe, expect, it } from 'vitest';
import type { ReferenceTarget } from '@nge/core';
import { choices, contents, referenceTypes } from './crossReferenceModel';

const at = (idx: number) => ({ path: { steps: [{ kind: 'BLOCK' as const, idx }] }, offset: 0 });
const targets: ReferenceTarget[] = [
    { kind: 'Heading', at: at(0), text: '1. Intro', level: 1 },
    { kind: 'NumberedItem', at: at(0), text: '1. Intro', level: 1 },
    { kind: 'Heading', at: at(1), text: 'Detail', level: 2 },
    { kind: 'Caption', label: 'figure', at: at(2), text: 'figure 1', level: 1 },
    { kind: 'Caption', label: 'شكل', at: at(3), text: 'شكل 1', level: 1 },
];
const bookmarks = [
    { name: 'Here', at: at(0) },
    { name: '_Ref1', at: at(1), hidden: true },
];

describe('crossReferenceModel (#866)', () => {
    it("offers Word's types, then the document's own labels", () => {
        expect(referenceTypes(targets).map((t) => t.shown)).toEqual([
            'Numbered item',
            'Heading',
            'Bookmark',
            'Footnote',
            'Endnote',
            'Figure',
            'Table',
            'Equation',
            'شكل',
        ]);
    });

    it('lists the targets of a type, sub-headings indented, hidden bookmarks left out', () => {
        const shown = (type: string) => choices(type, targets, bookmarks).map((c) => c.shown);
        expect(shown('Heading')).toEqual(['1. Intro', '\u00a0\u00a0\u00a0Detail']);
        expect(shown('Caption:Figure')).toEqual(['figure 1']);
        expect(shown('Caption:Table')).toEqual([]);
        expect(choices('Bookmark', targets, bookmarks)).toEqual([
            { shown: 'Here', to: { bookmark: 'Here' } },
        ]);
    });

    it('offers what the type can be repeated by', () => {
        const of = (type: string) => contents(type).map((c) => c.content);
        expect(of('Footnote')).toEqual(['NoteNumber', 'Page', 'Position', 'NoteMark']);
        expect(of('Caption:شكل')[1]).toBe('LabelAndNumber');
        expect(of('Heading')[0]).toBe('Text');
        expect(of('NumberedItem')[0]).toBe('Number');
    });
});
