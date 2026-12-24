#!/usr/bin/env node
/**
 * What the engine's `.wasm` file is made of: bytes by section, by crate, by
 * generic function, and the largest functions. The CI gate only says "too
 * big"; this says who grew.
 *
 *   node tools/lib/wasm-size.mjs --build           a named release build + report
 *   node tools/lib/wasm-size.mjs FILE              report on an existing file
 *   node tools/lib/wasm-size.mjs FILE --summary    one line: size, budget, rest
 *                                                  (into the CI job summary)
 * Options: `--top N` rows per list (30), `--crate NAME` that crate only.
 *
 * The shipped file carries no names, so the lists by crate need `--build`: the
 * release build with its names kept, in `target/wasm-size/`, before `wasm-opt`
 * (which then takes about a tenth off the code). A crate linked in two
 * versions stands there twice, with the start of its hash.
 */
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { appendSummary } from './ci-report.mjs';

/** The gate of `ci.yml` / `release.yml`: the raw file, 15 MiB. */
export const BUDGET_BYTES = 15728640;

const SECTIONS = [
    'custom', 'type', 'import', 'function', 'table', 'memory', 'global',
    'export', 'start', 'element', 'code', 'data', 'data count', 'tag',
];

/** Reads LEB128 numbers and byte ranges from a buffer. */
class Reader {
    constructor(bytes, pos = 0, end = bytes.length) {
        this.bytes = bytes;
        this.pos = pos;
        this.end = end;
    }
    u8() {
        if (this.pos >= this.end) throw new Error('wasm: truncated');
        return this.bytes[this.pos++];
    }
    leb() {
        let value = 0;
        let scale = 1;
        for (let i = 0; i < 10; i++) {
            const byte = this.u8();
            value += (byte & 0x7f) * scale;
            if (byte < 0x80) return value;
            scale *= 128;
        }
        throw new Error('wasm: number too long');
    }
    take(length) {
        if (this.pos + length > this.end) throw new Error('wasm: truncated');
        const from = this.pos;
        this.pos += length;
        return this.bytes.subarray(from, this.pos);
    }
    text() {
        return new TextDecoder().decode(this.take(this.leb()));
    }
}

/**
 * The parts of a module: `{ bytes, sections: [{ name, bytes }], functions:
 * [{ index, name, bytes }] }`. A function without a name (a stripped file) has
 * `name: undefined`.
 */
export function parseWasm(bytes) {
    if (bytes.length < 8 || bytes[0] !== 0 || bytes[1] !== 0x61 || bytes[2] !== 0x73 || bytes[3] !== 0x6d) {
        throw new Error('not a wasm module');
    }
    const r = new Reader(bytes, 8);
    const sections = [];
    const functions = [];
    const names = new Map();
    let imported = 0;
    while (r.pos < r.end) {
        const from = r.pos;
        const id = r.u8();
        const size = r.leb();
        const s = new Reader(bytes, r.pos, r.pos + size);
        r.take(size);
        let name = SECTIONS[id] ?? `section ${id}`;
        if (id === 0) {
            name = `custom "${s.text()}"`;
            if (name === 'custom "name"') readNames(s, names);
        } else if (id === 2) {
            imported = readImports(s);
        } else if (id === 10) {
            const count = s.leb();
            for (let i = 0; i < count; i++) {
                const start = s.pos;
                s.take(s.leb());
                functions.push({ index: i, bytes: s.pos - start });
            }
        }
        sections.push({ name, bytes: r.pos - from });
    }
    for (const f of functions) {
        f.index += imported;
        f.name = names.get(f.index);
    }
    return { bytes: bytes.length, sections, functions };
}

function readImports(s) {
    let functions = 0;
    const count = s.leb();
    const limits = () => {
        const flag = s.leb();
        s.leb();
        if (flag & 1) s.leb();
    };
    for (let i = 0; i < count; i++) {
        s.take(s.leb());
        s.take(s.leb());
        const kind = s.u8();
        if (kind === 0) {
            functions++;
            s.leb();
        } else if (kind === 1) {
            s.u8();
            limits();
        } else if (kind === 2) limits();
        else if (kind === 3) s.take(2);
        else s.take(1), s.leb();
    }
    return functions;
}

function readNames(s, names) {
    while (s.pos < s.end) {
        const id = s.u8();
        const size = s.leb();
        const sub = new Reader(s.bytes, s.pos, s.pos + size);
        s.take(size);
        if (id !== 1) continue;
        const count = sub.leb();
        for (let i = 0; i < count; i++) {
            const index = sub.leb();
            names.set(index, sub.text());
        }
    }
}

/** `a::b<c>::h0123456789abcdef` without the compiler's hash. */
export function withoutHash(name) {
    return name.replace(/::h[0-9a-f]{16}(?=$|[^0-9a-z])/g, '').replace(/\[[0-9a-f]{12,16}\]/g, '');
}

/** The name with every `<…>` argument list emptied: one row per generic. */
export function genericName(name) {
    const s = withoutHash(name);
    let out = '';
    let depth = 0;
    for (let i = 0; i < s.length; i++) {
        const c = s[i];
        if (c === '<') {
            /* A leading `<T as Trait>` is the item itself, not its arguments. */
            if (depth === 0 && (i === 0 || !/[\w>:]/.test(s[i - 1]))) {
                const close = matching(s, i);
                out += `<${genericName(s.slice(i + 1, close))}>`;
                i = close;
                continue;
            }
            if (depth === 0) out += '<…>';
            depth++;
        } else if (c === '>' && s[i - 1] !== '-') {
            if (depth > 0) depth--;
        } else if (depth === 0) out += c;
    }
    return out;
}

function matching(s, open) {
    let depth = 0;
    for (let i = open; i < s.length; i++) {
        if (s[i] === '<') depth++;
        else if (s[i] === '>' && s[i - 1] !== '-' && --depth === 0) return i;
    }
    return s.length;
}

const LANGUAGE = new Set(['core', 'alloc', 'std', 'hashbrown', 'compiler_builtins']);

/**
 * The crate a function belongs to, `{ crate, hash }`: the first one named in
 * it that is not the standard library, so `Vec<engine::Block>::push` counts
 * for `engine`. `hash` tells two versions of one crate apart.
 */
export function crateOf(name) {
    let first;
    for (const [, crate, hash] of (name ?? '').matchAll(/(?<![\w:\]])([a-z_][a-z0-9_]*)(?:\[([0-9a-f]+)\])?::/g)) {
        const found = { crate, hash };
        if (!LANGUAGE.has(crate)) return found;
        first ??= found;
    }
    return first ?? { crate: '(other)', hash: undefined };
}

/** `[{ key, bytes, count }]` by crate, one linked twice standing there twice. */
export function byCrate(functions) {
    const hashes = new Map();
    const found = functions.map((f) => ({ ...crateOf(f.name), bytes: f.bytes }));
    for (const { crate, hash } of found) {
        if (hash) hashes.set(crate, (hashes.get(crate) ?? new Set()).add(hash));
    }
    const twice = (c) => c.hash && hashes.get(c.crate).size > 1;
    return sumBy(found, (c) => (twice(c) ? `${c.crate} [${c.hash.slice(0, 4)}]` : c.crate));
}

/** `[{ key, bytes, count }]`, largest first. */
export function sumBy(items, keyOf) {
    const rows = new Map();
    for (const item of items) {
        const key = keyOf(item);
        const row = rows.get(key) ?? { key, bytes: 0, count: 0 };
        row.bytes += item.bytes;
        row.count++;
        rows.set(key, row);
    }
    return [...rows.values()].sort((a, b) => b.bytes - a.bytes || (a.key < b.key ? -1 : 1));
}

const kib = (n) => `${(n / 1024).toFixed(1)} KiB`;
const pad = (n, width) => n.toLocaleString('en-US').padStart(width);

/** The one line for the CI job summary. */
export function budgetLine(bytes, budget = BUDGET_BYTES) {
    const left = budget - bytes;
    const share = ((bytes / budget) * 100).toFixed(1);
    const rest = left > 0
        ? `**${kib(left)} left**`
        : `**${kib(-left)} over the budget**`;
    return `Engine file: ${bytes.toLocaleString('en-US')} bytes, ${share} % of the ${budget / 1048576} MiB budget, ${rest}.`;
}

function table(title, rows, total, top) {
    const out = [`\n${title}`];
    for (const row of rows.slice(0, top)) {
        const share = ((row.bytes / total) * 100).toFixed(1).padStart(5);
        const count = row.count === undefined ? '' : `${String(row.count).padStart(6)}x`;
        out.push(`${pad(row.bytes, 12)} ${share}% ${count}  ${row.key}`);
    }
    if (rows.length > top) {
        const rest = rows.slice(top).reduce((n, row) => n + row.bytes, 0);
        out.push(`${pad(rest, 12)}        ${' '.repeat(5)}   (${rows.length - top} more)`);
    }
    return out.join('\n');
}

/** The report's text for a parsed module. */
export function report(wasm, { top = 30, crate } = {}) {
    const named = wasm.functions.some((f) => f.name);
    const out = [
        named
            ? 'A build with its names, before wasm-opt: the gate measures the shipped file.'
            : budgetLine(wasm.bytes).replace(/\*\*/g, ''),
    ];
    out.push(table('BY SECTION', sumBy(wasm.sections, (s) => s.name), wasm.bytes, 20));
    if (!named) {
        out.push('\nNo names in this file: `--build` makes one that has them.');
        return out.join('\n');
    }
    const functions = crate
        ? wasm.functions.filter((f) => crateOf(f.name).crate === crate)
        : wasm.functions;
    const bytes = functions.reduce((n, f) => n + f.bytes, 0);
    const list = (title, rows) => out.push(table(title, rows, bytes, top));
    list('CODE BY CRATE', byCrate(functions));
    list('CODE BY GENERIC FUNCTION', sumBy(functions, (f) => genericName(f.name ?? '(no name)')));
    list('LARGEST FUNCTIONS', sumBy(functions, (f) => withoutHash(f.name ?? '(no name)')));
    return out.join('\n');
}

/** The release build with its names, made from the sources around this file. */
function namedBuild() {
    const root = fileURLToPath(new URL('../..', import.meta.url));
    const out = join(root, 'target/wasm-size');
    execFileSync(
        'wasm-pack',
        ['build', '--release', '--no-opt', '--target', 'web', '--out-dir', out, 'crates/engine-wasm'],
        {
            cwd: root,
            stdio: ['ignore', 2, 2],
            env: {
                ...process.env,
                CARGO_PROFILE_RELEASE_STRIP: 'none',
                CARGO_PROFILE_RELEASE_DEBUG: '0',
                /* Added to the flags of `.cargo/config.toml`: full type names. */
                CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS: '-Csymbol-mangling-version=v0',
            },
        },
    );
    return join(out, 'engine_wasm_bg.wasm');
}

function main(argv) {
    const value = (flag) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : undefined);
    const top = value('--top');
    const crate = value('--crate');
    const file = argv.includes('--build')
        ? namedBuild()
        : argv.find((a) => !a.startsWith('--') && a !== top && a !== crate);
    if (!file) {
        console.error('usage: wasm-size.mjs --build | FILE [--summary] [--top N] [--crate NAME]');
        return 2;
    }
    const wasm = parseWasm(readFileSync(file));
    console.log(report(wasm, { top: top ? Number(top) : undefined, crate }));
    if (argv.includes('--summary')) appendSummary(budgetLine(wasm.bytes));
    return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
    process.exitCode = main(process.argv.slice(2));
}
