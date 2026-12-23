import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
    annotate,
    appendSummary,
    cell,
    escapeData,
    escapeProperty,
    formatAnnotation,
    tailLines,
} from './ci-report.mjs';

const dirs = [];
afterEach(() => {
    while (dirs.length) rmSync(dirs.pop(), { recursive: true, force: true });
});

describe('workflow-command formatting (issue #698)', () => {
    it('escapes data and property values the way the runner parses them', () => {
        expect(escapeData('50%\nnext\r')).toBe('50%25%0Anext%0D');
        expect(escapeProperty('a:b,c')).toBe('a%3Ab%2Cc');
    });

    it('formats an annotation line', () => {
        expect(formatAnnotation('error', 'visual-diff: hello', 'diff 3%\nsee log')).toBe(
            '::error title=visual-diff%3A hello::diff 3%25%0Asee log',
        );
        const lines = [];
        annotate('warning', 't', 'm', (l) => lines.push(l));
        expect(lines).toEqual(['::warning title=t::m']);
    });
});

describe('summary + helpers', () => {
    it('appends to GITHUB_STEP_SUMMARY and is a no-op without it', () => {
        const d = mkdtempSync(join(tmpdir(), 'ci-report-'));
        dirs.push(d);
        const file = join(d, 'summary.md');
        expect(appendSummary('x', {})).toBe(false);
        expect(appendSummary('## one', { GITHUB_STEP_SUMMARY: file })).toBe(true);
        expect(appendSummary('## two', { GITHUB_STEP_SUMMARY: file })).toBe(true);
        expect(readFileSync(file, 'utf8')).toBe('## one\n## two\n');
    });

    it('tails a log and escapes table cells', () => {
        expect(tailLines('1\n2\n3\n4\n\n', 2)).toBe('3\n4');
        expect(cell('a|b\nc')).toBe('a\\|b c');
    });
});
