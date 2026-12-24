/* Issue #98 - which errors end an engine. */
import { describe, expect, it } from 'vitest';
import { engineDied } from './engine-death';

/** A module whose one export runs into `body`. */
function trap(body: number[]): unknown {
    const func = [0x00, ...body, 0x0b];
    const bytes = new Uint8Array([
        ...[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00],
        ...[0x01, 0x04, 0x01, 0x60, 0x00, 0x00], // type: () -> ()
        ...[0x03, 0x02, 0x01, 0x00], // function 0
        ...[0x05, 0x03, 0x01, 0x00, 0x01], // memory: one page
        ...[0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00], // export "f"
        ...[0x0a, func.length + 2, 0x01, func.length, ...func],
    ]);
    const { f } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
    try {
        (f as () => void)();
    } catch (e: unknown) {
        return e;
    }
    throw new Error('it did not trap');
}

describe('engineDied', () => {
    it('knows every trap, not only a panic', () => {
        const panic = trap([0x00]);
        /* i32.const 0x7fffff00, i32.load, drop */
        const outside = trap([0x41, 0x80, 0xfe, 0xff, 0xff, 0x07, 0x28, 0x02, 0x00, 0x1a]);
        expect(String(panic)).toMatch(/unreachable/);
        expect(String(outside)).not.toMatch(/unreachable/);
        expect(engineDied(panic)).toBe(true);
        expect(engineDied(outside)).toBe(true);
    });

    it('knows an exhausted stack, in every browser', () => {
        const recurse = (): number => 1 + recurse();
        try {
            recurse();
        } catch (e: unknown) {
            expect(engineDied(e)).toBe(true);
        }
        expect(engineDied(new Error('too much recursion'))).toBe(true);
    });

    it('knows an engine left borrowed by the call that trapped', () => {
        const next = 'recursive use of an object detected which would lead to unsafe aliasing in rust';
        expect(engineDied(new Error(next))).toBe(true);
    });

    it('leaves an ordinary error alone', () => {
        expect(engineDied(new Error('engine not initialized'))).toBe(false);
        expect(engineDied(new RangeError('Invalid typed array length: -1'))).toBe(false);
        expect(engineDied(new DOMException('full', 'QuotaExceededError'))).toBe(false);
        expect(engineDied('no such page')).toBe(false);
    });
});
