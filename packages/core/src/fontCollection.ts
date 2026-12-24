/**
 * Issue #907 — one font out of a collection (`.ttc`): a computer keeps several
 * faces of a family in one file, and the engine reads single fonts. The tables
 * are copied as they are behind a directory of their own (OpenType
 * specification, "Font Collections"). Pure.
 */

interface Table {
    row: Uint8Array;
    data: Uint8Array;
}

const text = (bytes: Uint8Array): string => String.fromCharCode(...bytes);
const viewOf = (bytes: Uint8Array): DataView =>
    new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

/** The tables a directory at `at` lists; a range error where the file ends
 *  before one does. */
function tablesAt(file: Uint8Array, at: number): Map<string, Table> {
    const view = viewOf(file);
    const found = new Map<string, Table>();
    for (let i = 0; i < Math.min(view.getUint16(at + 4), 100); i += 1) {
        const row = file.subarray(at + 12 + 16 * i, at + 28 + 16 * i);
        const [from, length] = [viewOf(row).getUint32(8), viewOf(row).getUint32(12)];
        if (from + length > file.length) throw new RangeError('a table outside the file');
        found.set(text(row.subarray(0, 4)), { row, data: file.subarray(from, from + length) });
    }
    return found;
}

/** Name 6 of the `name` table: what the system calls the face. */
function postScriptNames(table: Uint8Array | undefined): string[] {
    if (!table) return [];
    const view = viewOf(table);
    const names: string[] = [];
    for (let i = 0; i < Math.min(view.getUint16(2), 1000); i += 1) {
        const at = 6 + 12 * i;
        if (view.getUint16(at + 6) !== 6) continue;
        const from = view.getUint16(4) + view.getUint16(at + 10);
        const bytes = table.subarray(from, from + view.getUint16(at + 8));
        /* The names are ASCII, in two bytes each but for the old Macintosh. */
        names.push(text(bytes.filter((b) => b !== 0)));
    }
    return names;
}

/** The font `postScriptName` of a collection; any other file as it is. */
export function oneFont(file: Uint8Array, postScriptName: string): Uint8Array {
    if (text(file.subarray(0, 4)) !== 'ttcf') return file;
    const view = viewOf(file);
    const faces = Array.from({ length: Math.min(view.getUint32(8), 100) }, (_, i) =>
        view.getUint32(12 + 4 * i),
    ).map((at) => ({ at, tables: tablesAt(file, at) }));
    const named = ({ tables }: (typeof faces)[number]): boolean =>
        postScriptNames(tables.get('name')?.data).includes(postScriptName);
    const face = faces.find(named) ?? faces[0];
    if (!face) throw new RangeError('an empty collection');

    const tables = [...face.tables.values()];
    const head = 12 + 16 * tables.length;
    const padded = (length: number): number => Math.ceil(length / 4) * 4;
    /* Tables that all say "the whole file" would make a hundred of it. */
    const size = tables.reduce((n, t) => n + padded(t.data.length), head);
    if (size > head + padded(file.length) + 4 * tables.length) {
        throw new RangeError('tables on top of each other');
    }
    const out = new Uint8Array(size);
    out.set(file.subarray(face.at, face.at + 12));
    viewOf(out).setUint16(4, tables.length);
    let at = head;
    tables.forEach(({ row, data }, i) => {
        out.set(row, 12 + 16 * i);
        viewOf(out).setUint32(12 + 16 * i + 8, at);
        out.set(data, at);
        at += padded(data.length);
    });
    return out;
}
