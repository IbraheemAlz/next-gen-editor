/* Issue #1186 — the document's name: what the user may call it, and what the
 * browser's tab says. */
import { describe, expect, it } from 'vitest';
import type { EngineHandle } from '@nge/core';
import {
    allowedInName,
    documentNameFor,
    extensionOf,
    fileNameOf,
    nameDirection,
    stemOf,
    tabTitle,
} from './documentName';

const engine = (hasUnsavedChanges = false) =>
    ({ hasUnsavedChanges, subscribe: () => () => undefined }) as unknown as EngineHandle;

describe('a name the user types', () => {
    it('is a Word file, with one extension', () => {
        expect(fileNameOf('Report')).toBe('Report.docx');
        expect(fileNameOf('Report.docx')).toBe('Report.docx');
        expect(fileNameOf('Report.DOCX ')).toBe('Report.docx');
        expect(fileNameOf('Report v1.2')).toBe('Report v1.2.docx');
        expect(fileNameOf('تقرير نهائي')).toBe('تقرير نهائي.docx');
    });

    it('keeps what the document is: a template, a file with macros (#1421)', () => {
        expect(fileNameOf('Orders 2', 'Orders.docm')).toBe('Orders 2.docm');
        expect(fileNameOf('Letter 2', 'Letter.DOTX')).toBe('Letter 2.dotx');
        expect(fileNameOf('Orders 2.docm', 'Orders.docm')).toBe('Orders 2.docm');
        expect(fileNameOf('Orders 2.docx', 'Orders.docm')).toBe('Orders 2.docm');
        expect(fileNameOf('Damaged.docm')).toBe('Damaged.docm');
        expect(fileNameOf('Report', 'Report.doc')).toBe('Report.docx');
        expect(['Orders.docm', 'Old.doc', undefined].map(extensionOf)).toEqual([
            '.docm',
            '.docx',
            '.docx',
        ]);
    });

    it('has no dot or space at an end, and is not empty', () => {
        expect(fileNameOf('  Report. ')).toBe('Report.docx');
        expect(fileNameOf('...')).toBeUndefined();
        expect(fileNameOf('   ')).toBeUndefined();
        expect(fileNameOf('.docx')).toBe('docx.docx');
    });

    it('loses what no file name can have; an Arabic question mark is a letter', () => {
        expect(allowedInName('a\\b/c:d*e?f"g<h>i|j\n')).toBe('abcdefghij');
        expect(allowedInName('لماذا؟')).toBe('لماذا؟');
        expect(allowedInName('evil\u202Excod.exe')).toBe('evilxcod.exe');
    });

    it('is the stem of the file for the box', () => {
        expect(stemOf('Report v1.2.docx')).toBe('Report v1.2');
        expect(stemOf('notes')).toBe('notes');
    });
});

describe('nameDirection', () => {
    it('is that of its first letter, and the host\'s before there is one', () => {
        expect(nameDirection('Report تقرير')).toBe('ltr');
        expect(nameDirection('2026 - تقرير Report')).toBe('rtl');
        expect(nameDirection('2026')).toBeUndefined();
        expect(nameDirection('')).toBeUndefined();
    });
});

describe('documentNameFor', () => {
    it('is one per engine, and its file has the name from the save on', () => {
        const e = engine();
        const doc = documentNameFor(e);
        expect(documentNameFor(e)).toBe(doc);
        doc.settle('Report.docx');
        expect([doc.name(), doc.renamed(), doc.unsaved()]).toEqual(['Report.docx', false, false]);
        doc.rename('Report 2');
        expect([doc.name(), doc.renamed(), doc.unsaved()]).toEqual(['Report 2.docx', true, true]);
        doc.choose('Report 2.docx');
        doc.settle('Report 2.docx');
        expect([doc.renamed(), doc.unsaved()]).toEqual([false, false]);
    });

    it('is told to the client, which keeps it with the session (#1258)', () => {
        const named: unknown[] = [];
        const nameDocument = (name: unknown): unknown => named.push(name);
        const doc = documentNameFor(Object.assign(engine(), { nameDocument }));
        expect(named, 'nobody has said one yet').toEqual([]);
        doc.settle('Report.docx');
        doc.settle('Report.docx');
        doc.rename('Plan');
        doc.settle(undefined);
        expect(named).toEqual(['Report.docx', 'Plan.docx', undefined]);
    });

    it('of a file that holds more is another one where it comes back (#1209)', () => {
        const named: unknown[] = [];
        const nameDocument = (name: unknown): unknown => named.push(name);
        const doc = documentNameFor(Object.assign(engine(), { nameDocument }));
        doc.settle('Book.docx', 'Book (2).docx');
        expect([doc.name(), doc.unsaved()], 'on the page it is the file').toEqual(['Book.docx', false]);
        expect(named.at(-1)).toBe('Book (2).docx');
        doc.rename('Mine');
        expect(named.at(-1), 'the user’s word counts').toBe('Mine.docx');
        doc.choose('Mine.docx');
        doc.settle('Mine.docx');
        doc.settle('Next.docx');
        expect(named.at(-1)).toBe('Next.docx');
    });

    it('stays the kind of file it was opened as (#1421)', () => {
        const doc = documentNameFor(engine());
        doc.settle('Orders.docm');
        doc.rename('Orders 2');
        expect([doc.name(), doc.renamed()]).toEqual(['Orders 2.docm', true]);
        doc.rename('Orders');
        expect([doc.name(), doc.renamed()]).toEqual(['Orders.docm', false]);
        doc.settle(undefined);
        doc.rename('New');
        expect(doc.name(), 'the next document is one of its own').toBe('New.docx');
    });

    it('takes no empty name, and its old one back', () => {
        const doc = documentNameFor(engine());
        doc.settle('Report.docx');
        doc.rename('  ');
        expect(doc.renamed()).toBe(false);
        doc.rename('Other');
        doc.rename('Report');
        expect([doc.name(), doc.renamed()]).toEqual(['Report.docx', false]);
    });

    it('keeps a name given while the old file was being written', () => {
        const doc = documentNameFor(engine());
        doc.settle('Report.docx');
        doc.rename('Report 2');
        doc.settle('Report.docx');
        expect([doc.name(), doc.renamed()]).toEqual(['Report 2.docx', true]);
    });

    it('is called what the user chose in the end, the old file too', () => {
        const doc = documentNameFor(engine());
        doc.settle('Report.docx');
        doc.rename('Report 2');
        doc.choose('Report.docx');
        doc.settle('Report.docx');
        expect([doc.name(), doc.renamed()]).toEqual(['Report.docx', false]);
    });

    it('is forgotten with the document', () => {
        const doc = documentNameFor(engine());
        doc.rename('Report');
        doc.settle(undefined);
        expect([doc.name(), doc.unsaved()]).toEqual([undefined, false]);
        doc.settle('Next.docx');
        expect(doc.name()).toBe('Next.docx');
    });

    it('ends the typing of a name when a save begins', () => {
        const doc = documentNameFor(engine());
        doc.commit();
        doc.onCommit(() => doc.rename('Typed'));
        doc.commit();
        expect(doc.name()).toBe('Typed.docx');
        doc.onCommit(undefined);
        doc.commit();
    });
});

describe('tabTitle', () => {
    const app = 'Next-Gen Editor';
    it('begins with a star while something is not saved', () => {
        expect(tabTitle({ name: 'Report.docx', unsaved: false, app })).toBe(
            'Report.docx – Next-Gen Editor',
        );
        expect(tabTitle({ name: 'Report.docx', unsaved: true, app })).toBe(
            '*Report.docx – Next-Gen Editor',
        );
    });

    it('keeps an Arabic name together, in its own direction', () => {
        expect(tabTitle({ name: 'تقرير 2026.docx', unsaved: true, app })).toBe(
            '*\u2068تقرير 2026.docx\u2069 – Next-Gen Editor',
        );
    });
});
