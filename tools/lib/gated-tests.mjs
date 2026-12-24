#!/usr/bin/env node
/**
 * Did every test behind a cargo feature run (issues #321 / #699)?
 *
 * A test behind `cfg(feature = "...")` is gone without a word when the feature
 * is off, and `cargo test` stays green. Which tests those are is read from the
 * sources and compared with what `cargo test` printed, so there is no list to
 * keep. `cargo fmt --check` guarantees the shape this reads: an attribute has a
 * line of its own, and a block ends at the indent it began at.
 *
 * CLI (`ci.yml`): node tools/lib/gated-tests.mjs <src dir> <feature> <cargo test log>
 */
import { readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { annotate } from './ci-report.mjs';

/** The names of the `#[test]` functions in `lines`. */
function testsIn(lines) {
    const names = [];
    let marked = false;
    for (const line of lines) {
        const code = line.trim();
        const fn = /^(?:pub(?:\(\w+\))? )?fn (\w+)/.exec(code);
        if (fn && marked) names.push(fn[1]);
        marked = code === '#[test]' || (marked && !fn);
    }
    return names;
}

/** The names of the tests that are there only with `feature`: those that have
 *  the gate themselves and those of a module that has it. `files` maps the path
 *  of a source file to its text. */
export function gatedTests(files, feature) {
    /* `any(test, ...)` and `not(feature ...)` are there without it as well. */
    const gate = new RegExp(`^#\\[cfg\\((?!.*any\\(|.*not\\(feature).*feature = "${feature}"`);
    const names = new Set();
    for (const [path, text] of files) {
        const lines = text.split('\n');
        for (const [at, line] of lines.entries()) {
            if (!gate.test(line.trim())) continue;
            let from = at;
            while (/^\s*#\[/.test(lines[from - 1])) from -= 1;
            let item = at;
            while (/^\s*(#\[|\/\/)/.test(lines[item])) item += 1;
            const [, mod, open] = /^\s*(?:pub(?:\(\w+\))? )?mod (\w+)( \{)?/.exec(lines[item]) ?? [];
            let within = lines.slice(from, item + 1);
            if (open) {
                const close = `${/^\s*/.exec(lines[item])[0]}}`;
                within = lines.slice(item, lines.indexOf(close, item));
            } else if (mod) {
                within = moduleFile(files, path, mod, within.join('\n')).split('\n');
            }
            for (const name of testsIn(within)) names.add(name);
        }
    }
    return [...names];
}

/** The text of the file `mod name;` in `path` stands for. */
function moduleFile(files, path, name, attributes) {
    const dir = dirname(path);
    const given = /#\[path = "(.+)"\]/.exec(attributes)?.[1];
    const homes = given
        ? [join(dir, given)]
        : [dir, join(dir, basename(path, '.rs'))].flatMap((d) => [join(d, `${name}.rs`), join(d, name, 'mod.rs')]);
    const file = homes.find((home) => files.has(home));
    if (!file) throw new Error(`${path}: no file for mod ${name}`);
    return files.get(file);
}

/** Those of `names` that the output of `cargo test` does not have. An ignored
 *  test counts: it was compiled, and that is the question. */
export function notRun(names, log) {
    const lines = log.matchAll(/^test (?:\S+::)?(\w+)(?: - should panic)? \.\.\. (?:ok|ignored)/gm);
    const ran = new Set([...lines].map((line) => line[1]));
    return names.filter((name) => !ran.has(name));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
    const [dir, feature, log] = process.argv.slice(2);
    if (!log) {
        console.error('usage: gated-tests.mjs <src dir> <feature> <cargo test log>');
        process.exit(2);
    }
    const paths = readdirSync(dir, { recursive: true }).filter((path) => path.endsWith('.rs'));
    const files = new Map(paths.map((path) => [join(dir, path), readFileSync(join(dir, path), 'utf8')]));
    const names = gatedTests(files, feature);
    const missing = notRun(names, readFileSync(log, 'utf8'));
    console.log(`${names.length} tests stand behind "${feature}", ${missing.length} of them did not run`);
    if (names.length === 0 || missing.length > 0) {
        annotate('error', `tests behind "${feature}" did not run`, missing.join('\n') || `none found in ${dir}`);
        process.exit(1);
    }
}
