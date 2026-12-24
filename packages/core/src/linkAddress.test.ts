/* Issue #846 — what a typed address becomes, and how a stored one is shown. */
import { describe, expect, it } from 'vitest';
import { normalizeLinkAddress, shownAddress } from './linkAddress';

const url = (raw: string): string | undefined => {
    const got = normalizeLinkAddress(raw);
    return got.ok && got.target.type === 'URL' ? got.target.url : undefined;
};

describe('normalizeLinkAddress', () => {
    it.each([
        ['example.com', 'https://example.com'],
        ['  example.com/a?b=1#c  ', 'https://example.com/a?b=1#c'],
        ['http://example.com', 'http://example.com'],
        ['HTTPS://Example.com', 'HTTPS://Example.com'],
        ['//example.com/x', 'https://example.com/x'],
        ['localhost:8080/x', 'https://localhost:8080/x'],
        ['example.com:443', 'https://example.com:443'],
        ['name@example.com', 'mailto:name@example.com'],
        ['mailto:name@example.com?subject=Hi', 'mailto:name@example.com?subject=Hi'],
        ['tel:+966500000000', 'tel:+966500000000'],
        ['example.com/@name', 'https://example.com/@name'],
        ['example.com/my file', 'https://example.com/my%20file'],
        ['مثال.السعودية', 'https://مثال.السعودية'],
    ])('%s is %s', (raw, want) => {
        expect(url(raw)).toBe(want);
    });

    it('#name is a bookmark of the document', () => {
        expect(normalizeLinkAddress('#Budget')).toEqual({
            ok: true,
            target: { type: 'PLACE', place: { type: 'BOOKMARK', name: 'Budget' } },
        });
    });

    it.each([
        'javascript:alert(1)',
        'JavaScript:alert(1)',
        'java\nscript:alert(1)',
        'data:text/html,x',
        'file:///etc/passwd',
        'C:\\share\\x.docx',
        '/relative',
        '../up',
        'https://',
        '#',
        'https://exa\u0000mple.com',
    ])('refuses %j and says why', (raw) => {
        const got = normalizeLinkAddress(raw);
        expect(got.ok).toBe(false);
        if (!got.ok) {
            expect(got.empty).toBe(false);
            expect(got.reason).not.toBe('');
        }
    });

    it('nothing typed is no error', () => {
        expect(normalizeLinkAddress('  ')).toEqual({ ok: false, empty: true, reason: '' });
    });
});

describe('shownAddress', () => {
    it('spells out every character that reorders the text around it', () => {
        const controls = '\u061C\u200E\u200F\u202A\u202B\u202C\u202D\u202E\u2066\u2067\u2068\u2069';
        const shown = shownAddress(`https://${controls}a@evil.example/moc.knab`);
        expect(shown).toBe(`https://${encodeURIComponent(controls)}a@evil.example/moc.knab`);
        expect(shown).toMatch(/^[\x21-\x7e]+$/);
    });

    it.each(['https://example.com/a?b=1#c', 'https://مثال.السعودية/صفحة', '#الميزانية', 'a%20b', ''])(
        'leaves %j alone',
        (address) => {
            expect(shownAddress(address)).toBe(address);
        },
    );
});
