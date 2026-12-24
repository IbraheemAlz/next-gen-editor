import { describe, expect, it } from 'vitest';
import { docFormatForFileName } from './createEditorCommands';
import { isWordFormat, wordFormatOf } from './wordFiles';

/* Issue #1193 - a file is saved as what it is. */

describe('wordFormatOf', () => {
    it('is the ending of the four files a save writes', () => {
        expect(wordFormatOf('Report.docx')).toBe('docx');
        expect(wordFormatOf('Letter.DOTX')).toBe('dotx');
        expect(wordFormatOf('Orders 24.12.docm')).toBe('docm');
        expect(wordFormatOf('Company.dotm')).toBe('dotm');
    });

    it('is nothing for any other file', () => {
        const others = ['old.doc', 'old.dot', 'notes.txt', 'docx', 'a.docx.zip', 'a.', ''];
        for (const name of [...others, 'a.constructor', undefined]) {
            expect(wordFormatOf(name), name ?? 'none').toBeUndefined();
        }
    });
});

it('an export is no save of the document', () => {
    for (const format of ['html', 'plain_text', 'pdf', 'toString']) {
        expect(isWordFormat(format), format).toBe(false);
    }
});

it('a file opens as what it is, and an old one by its bytes', () => {
    const opens = Object.entries({
        'Report.docx': 'docx',
        'Letter.dotx': 'dotx',
        'Orders.docm': 'docm',
        'Company.DOTM': 'dotm',
        'old.doc': 'docx',
        'old.dot': 'docx',
        'notes.txt': 'plain_text',
        'page.htm': 'html',
    });
    for (const [name, format] of opens) expect(docFormatForFileName(name), name).toBe(format);
    expect(docFormatForFileName(undefined)).toBe('docx');
});
