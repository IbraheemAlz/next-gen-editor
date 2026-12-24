import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, expect, it } from 'vitest';

const SCRIPT = fileURLToPath(new URL('../corpus/file-issue.mjs', import.meta.url));
let dir;
beforeEach(() => (dir = mkdtempSync(join(tmpdir(), 'file-issue-'))));
afterEach(() => rmSync(dir, { recursive: true }));

/** Run the script over a summary with this text (none: no such file). */
function run(text) {
    const file = join(dir, 'summary.json');
    if (text !== undefined) writeFileSync(file, text);
    const { status, stdout } = spawnSync(process.execPath, [SCRIPT, '--json', file, '--dry-run'], { encoding: 'utf8' });
    return { status, stdout };
}

it('a corpus run that broke is no night without findings (issue #699)', () => {
    for (const [text, why] of [
        [undefined, 'no summary: ENOENT'],
        ['', 'no summary: '],
        ['{"total_documents": 0, "failure_buckets": []}', 'the run read no document'],
        ['null', 'the run read no document'],
    ]) {
        const { status, stdout } = run(text);
        expect(status).toBe(1);
        expect(stdout).toContain(`::error title=Corpus harness broken::${why}`);
    }
});

it('one that read its documents is, whatever it found', () => {
    const clean = run('{"total_documents": 170, "failure_buckets": []}');
    expect(clean).toEqual({ status: 0, stdout: expect.stringContaining('0 panic/crash signature(s)') });
    const bucket = { outcome: 'panic', signature: 's', count: 1, examplePath: 'files/a.docx', exampleBytes: 9 };
    const found = run(JSON.stringify({ total_documents: 170, failure_buckets: [bucket] }));
    expect(found).toEqual({ status: 0, stdout: expect.stringContaining('(dry-run) gh issue create') });
});
