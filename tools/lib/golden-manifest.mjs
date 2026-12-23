/**
 * The visual-diff farm's EXPECTED-CASE list (issue #698).
 *
 * The farm used to run "whatever `.png` is in `golden/`": an empty directory
 * exited 0, and a golden deleted or renamed by accident simply shrank the run
 * (a case nobody compares any more is indistinguishable from a case that
 * passes). `tools/visual-diff/expected-cases.json` names every case the
 * farm must compare, per renderer; this module is the pure half (no I/O
 * beyond reading the manifest and listing a directory) so the rules are unit
 * tested and shared by `run.mjs` and any other consumer.
 *
 * Rules, all hard failures independent of the tier threshold:
 *  - a manifest case with no golden is MISSING;
 *  - a golden with no manifest entry is UNLISTED (a new case must be
 *    registered, a rename must update the manifest - so the list stays the
 *    whole contract and a stray golden never runs unannounced);
 *  - an empty manifest or an empty golden directory is never a pass.
 */
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { basename } from 'node:path';

/** The renderers a manifest may list. */
export const RENDERERS = Object.freeze(['canvas2d', 'vello']);

/**
 * Validate a parsed manifest and return `{ canvas2d: string[], vello: string[] }`.
 * Throws a readable error on a malformed file: a manifest that cannot be
 * trusted must stop the run, not shrink it.
 */
export function parseManifest(json, label = 'expected-cases.json') {
    if (json === null || typeof json !== 'object' || Array.isArray(json)) {
        throw new Error(`${label}: expected an object keyed by renderer`);
    }
    const out = {};
    for (const renderer of RENDERERS) {
        const list = json[renderer];
        if (!Array.isArray(list)) {
            throw new Error(`${label}: "${renderer}" must be an array of case names`);
        }
        const seen = new Set();
        for (const name of list) {
            if (typeof name !== 'string' || !/^[a-z0-9][a-z0-9-]*$/.test(name)) {
                throw new Error(`${label}: "${renderer}" has an invalid case name ${JSON.stringify(name)}`);
            }
            if (seen.has(name)) throw new Error(`${label}: "${renderer}" lists ${name} twice`);
            seen.add(name);
        }
        out[renderer] = [...list];
    }
    if (out.canvas2d.length === 0) {
        throw new Error(`${label}: "canvas2d" is empty - an empty farm is not a pass`);
    }
    return out;
}

/** Read and validate the manifest at `path`. */
export function readManifest(path) {
    if (!existsSync(path)) throw new Error(`${path}: manifest missing`);
    return parseManifest(JSON.parse(readFileSync(path, 'utf8')), path);
}

/** The `<case>` names of the `.png` goldens directly inside `dir`, sorted
 *  (a missing directory is an empty one). */
export function listGoldens(dir) {
    if (!existsSync(dir)) return [];
    return readdirSync(dir, { withFileTypes: true })
        .filter((d) => d.isFile() && d.name.endsWith('.png'))
        .map((d) => basename(d.name, '.png'))
        .sort();
}

/**
 * Compare the expected case names with the goldens on disk.
 * @returns {{ missing: string[], unlisted: string[], present: string[] }}
 *   `present` = expected AND on disk (the cases the farm can compare).
 */
export function compareCases(expected, found) {
    const have = new Set(found);
    const want = new Set(expected);
    return {
        missing: expected.filter((n) => !have.has(n)).sort(),
        unlisted: found.filter((n) => !want.has(n)).sort(),
        present: expected.filter((n) => have.has(n)).sort(),
    };
}

/**
 * Human-readable problems for one renderer's comparison (empty = fine).
 * `golden/` is `dir`, shown in the message so the fix is obvious.
 */
export function manifestProblems(renderer, dir, { missing, unlisted, present }) {
    const problems = [];
    for (const n of missing) {
        problems.push(
            `${renderer}: golden missing for expected case "${n}" (${dir}/${n}.png) - ` +
                `restore it, or remove the case from expected-cases.json on purpose`,
        );
    }
    for (const n of unlisted) {
        problems.push(
            `${renderer}: golden "${n}" (${dir}/${n}.png) is not in expected-cases.json - ` +
                `register the case (a rename must update the manifest)`,
        );
    }
    if (present.length === 0 && missing.length > 0) {
        problems.push(`${renderer}: no expected case has a golden - an empty run is not a pass`);
    }
    return problems;
}
