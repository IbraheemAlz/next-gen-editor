#!/usr/bin/env node
/**
 * Make a failure of a NON-BLOCKING CI job visible (issue #698).
 *
 * `qa-harness` in `ci.yml` is `continue-on-error: true` on purpose (golden
 * pixel reproducibility on the runner is unproven), which leaves the workflow
 * conclusion `success` whatever the harnesses found - a red job nobody reads.
 * Two GitHub features stay visible regardless of that setting and need no
 * token scope: an ANNOTATION (`::error title=...::...` workflow command, a
 * red entry on the run page and in the PR checks) and the job SUMMARY
 * (`$GITHUB_STEP_SUMMARY`, Markdown rendered on the run page). This module
 * emits both; the pure formatters are unit tested.
 *
 * A test that failed and passed on CI's one retry leaves no trace either
 * (issue #699): `flaky` names it the same two ways.
 *
 * CLI (used by `ci.yml`):
 *   node tools/lib/ci-report.mjs failed <name> <what> [logfile]
 *       one annotation + a summary section (with the log's tail when given)
 *   node tools/lib/ci-report.mjs verdict <name> [<name>...]
 *       the job-level headline for the harnesses that failed
 *   node tools/lib/ci-report.mjs flaky <report.json>
 *       the flaky tests of a Playwright run, from its `json` reporter
 */
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

/** Escape the DATA part of a workflow command (`::error ...::<data>`). */
export function escapeData(s) {
    return String(s).replace(/%/g, '%25').replace(/\r/g, '%0D').replace(/\n/g, '%0A');
}

/** Escape a PROPERTY value (`title=...`) of a workflow command. */
export function escapeProperty(s) {
    return escapeData(s).replace(/:/g, '%3A').replace(/,/g, '%2C');
}

/** The workflow-command line for an annotation. `level`: error | warning | notice. */
export function formatAnnotation(level, title, message) {
    return `::${level} title=${escapeProperty(title)}::${escapeData(message)}`;
}

/** Print an annotation to stdout (the runner parses it from there). */
export function annotate(level, title, message, out = (l) => console.log(l)) {
    out(formatAnnotation(level, title, message));
}

/** Append Markdown to the job summary; a no-op outside GitHub Actions.
 *  @returns {boolean} whether anything was written */
export function appendSummary(markdown, env = process.env) {
    const file = env.GITHUB_STEP_SUMMARY;
    if (!file) return false;
    appendFileSync(file, `${markdown}\n`);
    return true;
}

/** The last `n` lines of `text` (what a reader needs from a long log). */
export function tailLines(text, n = 40) {
    const lines = String(text).replace(/\s+$/, '').split('\n');
    return lines.slice(-n).join('\n');
}

/** Escape `|` and newlines so a value is safe inside a Markdown table cell. */
export function cell(s) {
    return String(s).replace(/\|/g, '\\|').replace(/\n/g, ' ');
}

/** The tests of a Playwright JSON report that failed and passed on the retry,
 *  each with what its first failure said. */
export function flakyTests(report) {
    const inside = (suite) => [
        ...(suite.specs ?? []).flatMap(({ file, line, title, tests }) =>
            tests
                .filter((test) => test.status === 'flaky')
                .map(({ results }) => ({
                    where: `${file}:${line}`,
                    title,
                    said: (results.find((r) => r.error)?.error.message ?? '').replace(/\x1b\[[\d;]*m/g, ''),
                })),
        ),
        ...(suite.suites ?? []).flatMap(inside),
    ];
    return report.suites.flatMap(inside);
}

/* ---- CLI -------------------------------------------------------------- */

function failed(name, what, logFile) {
    annotate('error', `${name} failed`, `${name}: ${what}. See the job summary / log.`);
    let md = `### :x: ${name} failed\n\n${what}\n`;
    if (logFile && existsSync(logFile)) {
        md += `\n<details open><summary>last lines of the log</summary>\n\n\`\`\`\n${tailLines(
            readFileSync(logFile, 'utf8'),
        )}\n\`\`\`\n\n</details>\n`;
    }
    appendSummary(md);
}

function verdict(names) {
    annotate(
        'error',
        'QA harnesses failed',
        `${names.join(', ')} failed. This job is non-blocking (continue-on-error), so the ` +
            `workflow stays green - read the job summary.`,
    );
    appendSummary(
        `## :x: QA harnesses failed: ${names.join(', ')}\n\n` +
            `\`qa-harness\` is non-blocking, so the workflow conclusion stays \`success\`; ` +
            `this red annotation and summary are the signal.\n`,
    );
}

function flaky(file) {
    const tests = flakyTests(JSON.parse(readFileSync(file, 'utf8')));
    if (tests.length === 0) return;
    const places = tests.map((test) => test.where).join(', ');
    annotate('warning', 'Flaky browser tests', `Failed and passed on the retry: ${places}. See the job summary.`);
    const rows = tests.map((test) => `| ${test.where} | ${cell(test.title)} | ${cell(test.said.slice(0, 300))} |`);
    appendSummary(
        `### :warning: ${tests.length} flaky browser test(s)\n\n` +
            `Failed once and passed on the retry: a race that is lost now and then, not a pass.\n\n` +
            `| Test | Title | The failure |\n| --- | --- | --- |\n${rows.join('\n')}\n`,
    );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
    const [cmd, ...rest] = process.argv.slice(2);
    if (cmd === 'failed' && rest.length >= 2) {
        failed(rest[0], rest[1], rest[2]);
    } else if (cmd === 'verdict' && rest.length >= 1) {
        verdict(rest);
    } else if (cmd === 'flaky' && rest.length === 1) {
        flaky(rest[0]);
    } else {
        console.error('usage: ci-report.mjs failed <name> <what> [logfile] | verdict <name>... | flaky <report.json>');
        process.exit(2);
    }
}
