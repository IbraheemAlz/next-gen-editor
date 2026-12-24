import { describe, expect, it } from 'vitest';
import {
    BUDGET_BYTES,
    budgetLine,
    byCrate,
    crateOf,
    genericName,
    parseWasm,
    report,
    sumBy,
    withoutHash,
} from './wasm-size.mjs';

const section = (id, ...bytes) => [id, bytes.length, ...bytes];
const text = (s) => [s.length, ...Buffer.from(s)];

/** One imported function, two of its own, their names, and eight data bytes. */
function smallModule({ names = true } = {}) {
    const name = [
        ...text('name'),
        1,
        2 + text('a::x').length + 1 + text('b::y').length,
        2,
        ...[1, ...text('a::x')],
        ...[2, ...text('b::y')],
    ];
    return Uint8Array.from([
        ...[0, 0x61, 0x73, 0x6d, 1, 0, 0, 0],
        ...section(1, 1, 0x60, 0, 0),
        ...section(2, 1, ...text('env'), ...text('f'), 0, 0),
        ...section(3, 2, 0, 0),
        ...section(10, 2, 2, 0, 0x0b, 4, 0, 0x01, 0x01, 0x0b),
        ...section(11, 1, 0, 0x41, 0, 0x0b, 8, 1, 2, 3, 4, 5, 6, 7, 8),
        ...(names ? section(0, ...name) : []),
    ]);
}

describe('parseWasm', () => {
    it('measures every section and names functions after the imported ones', () => {
        const bytes = smallModule();
        const wasm = parseWasm(bytes);
        expect(wasm.bytes).toBe(bytes.length);
        expect(wasm.sections.map((s) => s.name)).toEqual([
            'type', 'import', 'function', 'code', 'data', 'custom "name"',
        ]);
        expect(8 + wasm.sections.reduce((n, s) => n + s.bytes, 0)).toBe(bytes.length);
        expect(wasm.functions).toEqual([
            { index: 1, name: 'a::x', bytes: 3 },
            { index: 2, name: 'b::y', bytes: 5 },
        ]);
    });

    it('refuses what is no module or ends too early', () => {
        expect(() => parseWasm(Uint8Array.from([1, 2, 3]))).toThrow('not a wasm module');
        expect(() => parseWasm(smallModule().subarray(0, 40))).toThrow('truncated');
    });
});

describe('names', () => {
    it('loses the hash of a symbol and of a crate', () => {
        expect(withoutHash('a::b::h0123456789abcdef')).toBe('a::b');
        expect(withoutHash('<a[0123456789abcdef]::T>::f')).toBe('<a::T>::f');
    });

    it('puts every use of a generic function into one row', () => {
        expect(genericName('<a::Reader>::map::<b::X<c::Y>>')).toBe('<a::Reader>::map::<…>');
        expect(genericName('<a::T<b::U> as c::Tr<d::V>>::f')).toBe('<a::T<…> as c::Tr<…>>::f');
        expect(genericName('a::f::<fn(b::X) -> b::Y>')).toBe('a::f::<…>');
    });

    it('counts a standard type for the crate it holds', () => {
        expect(crateOf('<alloc[ab]::vec::Vec<engine[cd]::Block>>::push')).toEqual({
            crate: 'engine',
            hash: 'cd',
        });
        expect(crateOf('core::fmt::write').crate).toBe('core');
        expect(crateOf(undefined).crate).toBe('(other)');
    });

    it('shows a crate that is linked in two versions twice', () => {
        const rows = byCrate([
            { name: 'fonts[aaaa1]::f', bytes: 5 },
            { name: 'fonts[bbbb2]::f', bytes: 3 },
            { name: 'one[cccc3]::f', bytes: 1 },
        ]);
        expect(rows.map((r) => r.key)).toEqual(['fonts [aaaa]', 'fonts [bbbb]', 'one']);
    });
});

describe('report', () => {
    it('sums by key, largest first', () => {
        const items = [{ k: 'a', bytes: 1 }, { k: 'b', bytes: 5 }, { k: 'a', bytes: 2 }];
        expect(sumBy(items, (i) => i.k)).toEqual([
            { key: 'b', bytes: 5, count: 1 },
            { key: 'a', bytes: 3, count: 2 },
        ]);
    });

    it('says what is left of the budget, or how much is over it', () => {
        expect(budgetLine(BUDGET_BYTES - 1024)).toContain('**1.0 KiB left**');
        expect(budgetLine(BUDGET_BYTES + 2048)).toContain('**2.0 KiB over the budget**');
    });

    it('lists crates only for a build with names', () => {
        expect(report(parseWasm(smallModule()))).toContain('CODE BY CRATE');
        const stripped = report(parseWasm(smallModule({ names: false })));
        expect(stripped).not.toContain('CODE BY CRATE');
        expect(stripped).toContain('Engine file:');
    });
});
