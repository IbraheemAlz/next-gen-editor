/* Issue #454 — a field code is written from left to right in every interface: in
 * the Arabic one the quotes and the backslash of `DATE \@ "dd/MM/yyyy"` stood on
 * the wrong side. */
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

it('the box of a field code is written from the left', () => {
    const file = fileURLToPath(
        new URL('../../packages/ui/src/FieldButtons.tsx', import.meta.url),
    );
    const boxes = [...readFileSync(file, 'utf8').matchAll(/<input\b[\s\S]*?\n\s*\/>/g)]
        .map(([tag]) => tag)
        .filter((tag) => tag.includes('nge-fields__input'));
    expect(boxes).toHaveLength(1);
    expect(boxes[0]).toContain('dir="ltr"');
});
