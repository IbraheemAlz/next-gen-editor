/* Issue #1323 — tracked changes and comments in the screen reader's copy: what
 * Chrome tells a screen reader of them. Which text is under what is proven in
 * `a11y_review_tests.rs`. */
import { expect, test, type Page } from '@playwright/test';
import { answered, boot } from './helpers/editor';
import { commentedDocx } from './helpers/comment-docx';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx } from './helpers/tables';

const run = (text: string, tag = 't'): string =>
    `<w:r><w:${tag} xml:space="preserve">${text}</w:${tag}></w:r>`;
const change = (tag: string, id: number, author: string, inside: string): string =>
    `<w:${tag} w:id="${id}" w:author="${author}" w:date="2026-12-24T09:00:00Z">${inside}</w:${tag}>`;

/** What Chrome hands on: the elements of `roles` with name, text, details. */
async function told(page: Page, roles: readonly string[]): Promise<string[]> {
    const cdp = await page.context().newCDPSession(page);
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    await cdp.detach();
    const byId = new Map(nodes.map((n) => [n.nodeId, n]));
    const textOf = (id: string): string => {
        const n = byId.get(id);
        if (n?.role?.value === 'StaticText') return String(n.name?.value ?? '');
        return (n?.childIds ?? []).map(textOf).join('');
    };
    /* As it is read; the list itself goes level by level. */
    const read = (id: string): typeof nodes => {
        const n = byId.get(id);
        return n === undefined ? [] : [n, ...(n.childIds ?? []).flatMap(read)];
    };
    return read(nodes[0]?.nodeId ?? '')
        .filter((n) => roles.includes(String(n.role?.value)))
        .map((n) => {
            const details = n.properties?.find((p) => p.name === 'details')?.value.relatedNodes;
            return [
                n.role?.value,
                n.name?.value || n.description?.value,
                textOf(n.nodeId),
                ...(details ?? []).map((d) => `-> ${d.idref}`),
            ]
                .filter(Boolean)
                .join(' | ');
        });
}

test('text put in, struck or moved says so, and by whom', async ({ page }) => {
    await boot(page);
    const body =
        `<w:p>${run('one ')}${change('ins', 1, 'Sara', run('new ') + run('words '))}` +
        `${change('del', 2, 'Omar', run('two', 'delText'))}${run(' three')}</w:p>` +
        `<w:p>${change('moveFrom', 3, 'Sara', run('gone'))}${change('moveTo', 4, 'Sara', run('here'))}</w:p>`;
    await openDocx(page, 'changes.docx', storedDocx(documentXml(body)));
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror.locator('p').first()).toHaveText('one new words two three');
    expect(await told(page, ['insertion', 'deletion'])).toEqual([
        'insertion | Inserted by Sara | new words ',
        'deletion | Deleted by Omar | two',
        'deletion | Moved away by Sara | gone',
        'insertion | Moved here by Sara | here',
    ]);
});

test('commented text leads to the comment, and the comment to its answers', async ({ page }) => {
    await boot(page);
    const note = (id: number, author: string, text: string): string =>
        `<w:comment w:id="${id}" w:author="${author}" w:date="2026-12-24T09:00:00Z" w:initials="A">` +
        `<w:p w14:paraId="0000000${id + 1}"><w:r><w:t>${text}</w:t></w:r></w:p></w:comment>`;
    const docx = commentedDocx(3, note(0, 'Ada', 'why?') + note(1, 'سارة', 'لماذا؟') + note(2, 'Ada', 'done'), '');
    await openDocx(page, 'comments.docx', docx);
    const mirror = page.locator('.a11y-mirror');
    /* A role Playwright does not know by name yet. */
    await expect(mirror.locator('[role="comment"]')).toHaveCount(3);
    expect(await told(page, ['mark', 'comment'])).toEqual([
        'mark | text 0 | -> nge-a11y-comment-0',
        'comment | Comment by Ada | why?',
        'mark | text 1 | -> nge-a11y-comment-1',
        'comment | Comment by سارة | لماذا؟',
        'mark | text 2 | -> nge-a11y-comment-2',
        'comment | Comment by Ada | done',
    ]);
    await expect(mirror.locator('#nge-a11y-comment-1 p')).toHaveAttribute('lang', 'ar');

    /* An answer and a decision reach it; the text around keeps its elements. */
    await mirror.locator('p').first().evaluate((el) => (el.dataset['kept'] = ''));
    await page.evaluate(async () => {
        const { __dispatch: dispatch } = window as unknown as {
            __dispatch(cmd: object): Promise<unknown>;
        };
        await dispatch({ type: 'REPLY_TO_COMMENT', parent_id: 0, text: 'because', author: 'You' });
        await dispatch({ type: 'RESOLVE_COMMENT', id: 0, resolved: true });
    });
    const first = mirror.locator('#nge-a11y-comment-0');
    await expect(first).toHaveAccessibleName('Comment by Ada, resolved');
    const answer = first.locator('[role="comment"]');
    await expect(answer).toHaveAccessibleName('Answer by You');
    await expect(answer).toHaveText('because');
    await expect(mirror.locator('p[data-kept]')).toHaveCount(1);

    /* Typing in front of the text keeps the mark on it. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('new ');
    await answered(page);
    await expect(mirror.locator('p').first()).toHaveText('new text 0');
    await expect(mirror.locator('mark').first()).toHaveText('text 0');
});
