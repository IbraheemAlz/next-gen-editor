/**
 * Issue #496 - "Open what can be read", offered for a file the engine refused
 * as damaged. What a repair does is the engine's (`format-docx`
 * `opc/salvage.rs`); here is only for which files it is offered and what the
 * document is called. No DOM: unit-tested.
 */
import { t } from '@nge/core';

const starts = (bytes: Uint8Array, at: number, mark: readonly number[]): boolean =>
    mark.every((byte, i) => bytes[at + i] === byte);

/** An OLE compound file: a `.doc`, or a `.docx` with a password. */
const COMPOUND = [0xd0, 0xcf, 0x11, 0xe0] as const;
/** The header every part of a `.docx` has (`PK\x03\x04`). */
const PART = [0x50, 0x4b, 0x03, 0x04] as const;

/** Whether parts of a document can be left in the file: with none there is
 *  nothing to offer. */
export function mayBeReadInPart(bytes: Uint8Array): boolean {
    if (starts(bytes, 0, COMPOUND)) return false;
    for (let at = bytes.indexOf(PART[0]); at >= 0; at = bytes.indexOf(PART[0], at + 1)) {
        if (starts(bytes, at, PART)) return true;
    }
    return false;
}

/** `Report.docx` -> `Report (repaired).docx`: a document of its own, so no
 *  save goes into the damaged file. */
export function repairedName(name: string): string {
    return `${name.replace(/\.[^.]+$/, '')} (${t('repaired')}).docx`;
}
