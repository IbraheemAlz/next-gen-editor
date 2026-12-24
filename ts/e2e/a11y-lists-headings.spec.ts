import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { caretBox } from './helpers/images';
import { REL, docxPackage, sectPr } from './helpers/picture-docx';
import { openFile } from './helpers/files';

/* Issues #758 / #628 — lists and headings in the screen-reader mirror,
 * through the REAL UI.
 *
 * #758: the mirror gave every list item as a plain `<p>`: no marker, no
 * level, no list. It now holds real nested lists (`role="list"` >
 * `role="listitem"` + `aria-level`) whose items start with the marker the
 * page shows, wherever the item sits — body, table cell, header, footnote,
 * text box — and an edit that renumbers the items below re-labels them in
 * place.
 *
 * #628: a heading is `role="heading"` with its level, from its style or
 * outline level (a German `berschrift1` included), and a heading that is
 * bold through its style reads bold.
 *
 * Two kinds of evidence: the mirror's DOM, and Chrome's own computed
 * accessibility tree (CDP `Accessibility.getFullAXTree`) — what a screen
 * reader is actually given. The mirror is plain DOM, valid under headless
 * Chrome. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/lists_and_headings.docx', import.meta.url),
);
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';

async function open(page: Page, bytes: Uint8Array, last: string): Promise<void> {
    await openFile(page, {
        name: 'lists.docx',
        mimeType: DOCX,
        buffer: Buffer.from(bytes),
    });
    await expect(page.locator('.a11y-mirror')).toContainText(last, { timeout: 15_000 });
}

/** The mirror as an outline, two spaces per nesting: `list`,
 *  `item@<level> <marker>| text` (+ `(pos/size)` when stated), `h<level>
 *  text`, `p text`, and the region roles. */
async function outline(page: Page): Promise<string[]> {
    return page.evaluate(() => {
        const out: string[] = [];
        const walk = (el: Element, depth: number): void => {
            const line = (s: string): void => void out.push('  '.repeat(depth) + s);
            for (const child of el.children) {
                const role = child.getAttribute('role');
                if (role === 'list') {
                    line('list');
                    walk(child, depth + 1);
                } else if (role === 'listitem') {
                    const marker = child.querySelector(':scope > .a11y-marker')?.textContent ?? '?';
                    const text = child.querySelector(':scope > p')?.textContent ?? '?';
                    const size = child.getAttribute('aria-setsize');
                    const count = size ? ` (${child.getAttribute('aria-posinset')}/${size})` : '';
                    line(`item@${child.getAttribute('aria-level')} ${marker}| ${text}${count}`);
                    walk(child, depth + 1);
                } else if (child.tagName === 'P') {
                    /* An item's own paragraph is on its line already. */
                    if (el.getAttribute('role') === 'listitem') continue;
                    line(`${role === 'heading' ? `h${child.getAttribute('aria-level')}` : 'p'} ${child.textContent}`);
                } else if (child.tagName !== 'SPAN') {
                    const name = role ?? child.tagName.toLowerCase();
                    const pass = ['TBODY', 'TR'].includes(child.tagName);
                    if (!pass) line(name);
                    walk(child, pass ? depth : depth + 1);
                }
            }
        };
        walk(document.querySelector('.a11y-mirror')!, 0);
        return out;
    });
}

interface AxNode {
    role: string;
    name: string;
    level: number | undefined;
    children: AxNode[];
}

/** Chrome's computed accessibility tree under the mirror (ignored nodes
 *  dropped, their children kept). */
async function axMirror(page: Page): Promise<AxNode> {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Accessibility.enable');
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    await cdp.detach();
    const byId = new Map(nodes.map((n) => [n.nodeId, n]));
    const build = (id: string): AxNode[] => {
        const n = byId.get(id);
        if (!n) return [];
        const children = (n.childIds ?? []).flatMap(build);
        if (n.ignored) return children;
        return [
            {
                role: String(n.role?.value),
                name: String(n.name?.value ?? ''),
                level: n.properties?.find((p) => p.name === 'level')?.value.value as number | undefined,
                children,
            },
        ];
    };
    const mirror = nodes.find((n) => n.role?.value === 'document' && n.name?.value === 'Document');
    if (!mirror) throw new Error('no document node in the accessibility tree');
    return build(mirror.nodeId)[0]!;
}

/** The text a screen reader reads out of a node, its nested lists left out. */
function spoken(node: AxNode): string {
    if (node.role === 'StaticText') return node.name;
    return node.children
        .filter((c) => c.role !== 'list')
        .map(spoken)
        .join('');
}

test('every list and heading of a document is described, nested and numbered as on the page', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await open(page, readFileSync(FIXTURE), 'Last item');
    expect(await outline(page)).toEqual([
        'h1 Safety rules (draft)',
        'p Before you start:',
        'list',
        '  item@1 1. | Switch off the power (1/3)',
        '    list',
        '      item@2 a) | At the main switch',
        '      item@2 b) | At the machine',
        '  item@1 2. | Wait ten minutes (2/3)',
        'p The display goes dark.',
        'list',
        '  item@1 3. | Open the cover (3/3)',
        /* A restart: another list, right behind the first. */
        'list',
        '  item@1 1. | Close the cover',
        'list',
        '  item@1 • | مفتاح ربط',
        /* A numbered heading is a heading, its number in its name. */
        'h2 I. Maintenance',
        'table',
        '  gridcell',
        '    list',
        '      item@1 • | cell item one',
        '      item@1 • | cell item two',
        '  gridcell',
        '    p cell text',
        /* The text box and the footnote sit INSIDE their item: the list is
           one list of three. */
        'list',
        '  item@1 • | See the box',
        '    group',
        '      list',
        '        item@1 1. | Hammer',
        '        item@1 2. | Pliers',
        '  item@1 • | See the note1',
        '    doc-footnote',
        '      p 1 Tools:',
        '      list',
        '        item@1 • | Note item',
        '  item@1 • | Last item',
        'banner',
        '  list',
        '    item@1 1. | Header item',
    ]);
    /* The right-to-left item reads right to left, its marker included. */
    const rtl = page.locator('.a11y-mirror [role="listitem"]', { hasText: 'مفتاح' });
    await expect(rtl).toHaveAttribute('dir', 'rtl');
    await expect(rtl.locator(':scope > p')).toHaveAttribute('dir', 'rtl');

    /* #628 — bold through the style only; the run that turns bold off is
       regular. */
    const heading = page.locator('.a11y-mirror [role="heading"]').first();
    await expect(heading.locator('span').first()).toHaveCSS('font-weight', '700');
    await expect(heading.locator('span').nth(1)).toHaveCSS('font-weight', '400');

    /* Nothing of it can take the focus, and none of it is on the screen. */
    const mirror = await page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror')!;
        const all = [...root.querySelectorAll<HTMLElement>('*')];
        const box = root.getBoundingClientRect();
        return {
            focusable: all.filter((el) => el.tabIndex >= 0).length,
            focusInside: root.contains(document.activeElement),
            size: [box.width, box.height],
            overflow: getComputedStyle(root).overflow,
            clip: getComputedStyle(root).clipPath,
        };
    });
    expect(mirror).toEqual({
        focusable: 0,
        focusInside: false,
        size: [1, 1],
        overflow: 'hidden',
        clip: 'inset(50%)',
    });
});

test("Chrome's accessibility tree has the nested list and the heading", async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await open(page, readFileSync(FIXTURE), 'Last item');
    const root = await axMirror(page);

    const heading = root.children[0]!;
    expect([heading.role, heading.level, heading.name]).toEqual(['heading', 1, 'Safety rules (draft)']);

    const list = root.children.find((n) => n.role === 'list')!;
    expect(list.children.map((n) => [n.role, n.level, spoken(n)])).toEqual([
        ['listitem', 1, '1. Switch off the power'],
        ['listitem', 1, '2. Wait ten minutes'],
    ]);
    const nested = list.children[0]!.children.find((n) => n.role === 'list')!;
    expect(nested.children.map((n) => [n.role, n.level, spoken(n)])).toEqual([
        ['listitem', 2, 'a) At the main switch'],
        ['listitem', 2, 'b) At the machine'],
    ]);
    const numbered = root.children.filter((n) => n.role === 'heading')[1]!;
    expect([numbered.level, numbered.name]).toEqual([2, 'I. Maintenance']);
});

test('typing, Enter, Tab and the list buttons keep the lists current, in place', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Plates');
    await page.getByRole('button', { name: 'Numbered list' }).click();
    await page.locator(INPUT).focus();
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Cups');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Forks');
    await expect
        .poll(() => outline(page))
        .toEqual(['list', '  item@1 1. | Plates', '  item@1 2. | Cups', '  item@1 3. | Forks']);

    /* Mark the items: what follows must move and re-label THESE elements,
       never rebuild them (a screen reader keeps its place in the list). */
    await page.evaluate(() => {
        document.querySelectorAll('.a11y-mirror [role="listitem"]').forEach((el, i) => {
            (el as any).__item = ['Plates', 'Cups', 'Forks'][i];
        });
    });
    const marked = (): Promise<Array<[string, string]>> =>
        page.evaluate(() =>
            [...document.querySelectorAll('.a11y-mirror [role="listitem"]')].map((el) => [
                (el as any).__item ?? 'new',
                el.querySelector(':scope > .a11y-marker')!.textContent!,
            ]),
        );

    /* Enter at the end of the first item: a new "2.", the rest renumbered. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Bowls');
    await expect
        .poll(() => outline(page))
        .toEqual([
            'list',
            '  item@1 1. | Plates',
            '  item@1 2. | Bowls',
            '  item@1 3. | Cups',
            '  item@1 4. | Forks',
        ]);
    expect(await marked()).toEqual([
        ['Plates', '1. '],
        ['new', '2. '],
        ['Cups', '3. '],
        ['Forks', '4. '],
    ]);

    /* Tab at the start of the item: one level deeper, the rest renumbered. */
    await page.keyboard.press('Home');
    await page.keyboard.press('Tab');
    await expect
        .poll(() => outline(page))
        .toEqual([
            'list',
            '  item@1 1. | Plates',
            '    list',
            '      item@2 a. | Bowls',
            '  item@1 2. | Cups',
            '  item@1 3. | Forks',
        ]);
    expect((await marked()).map(([who]) => who)).toEqual(['Plates', 'new', 'Cups', 'Forks']);

    /* The nested item leaves the list: two lists around a paragraph, the
       count going on in the second. */
    await (await ribbonTool(page, 'Home', 'Remove list')).click();
    await expect
        .poll(() => outline(page))
        .toEqual([
            'list',
            '  item@1 1. | Plates (1/3)',
            'p Bowls',
            'list',
            '  item@1 2. | Cups (2/3)',
            '  item@1 3. | Forks (3/3)',
        ]);

    /* And the whole session undone, step by step, ends where it began. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Z');
    await page.keyboard.press('Control+Z');
    await expect
        .poll(() => outline(page))
        .toEqual([
            'list',
            '  item@1 1. | Plates',
            '  item@1 2. | Bowls',
            '  item@1 3. | Cups',
            '  item@1 4. | Forks',
        ]);
});

test('the styles dropdown makes a heading, and body text again', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Scope');
    const apply = async (label: string): Promise<void> => {
        await page.locator('.nge-styles__trigger').click();
        await page.getByRole('menuitemradio', { name: label, exact: true }).click();
        await settle(page);
    };
    await apply('Heading 2');
    await expect.poll(() => outline(page)).toEqual(['h2 Scope']);
    await expect(page.locator('.a11y-mirror [role="heading"]')).toHaveCount(1);
    /* An empty heading would be announced as "heading level 2, blank". */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await expect.poll(() => outline(page)).toEqual(['p ']);
    await page.keyboard.type('Scope of work');
    await expect.poll(() => outline(page)).toEqual(['h2 Scope of work']);
    await apply('Normal');
    await expect.poll(() => outline(page)).toEqual(['p Scope of work']);
});

test('a numbered heading is renumbered in place, and an edit in an item\'s text box stays in it', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await open(page, readFileSync(FIXTURE), 'Last item');
    /* Setup only: the caret to the start of "Maintenance" (block 10). */
    await page.evaluate(async () => {
        const at = { path: { steps: [{ kind: 'BLOCK', idx: 10 }] }, offset: 0 };
        await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: at, end: at },
            caret: at,
        });
        for (const el of document.querySelectorAll('.a11y-mirror [role="heading"]')) {
            (el as any).__kept = el.textContent;
        }
    });
    await page.locator(INPUT).focus();
    await page.keyboard.press('Enter');
    const headings = page.locator('.a11y-mirror [role="heading"]');
    await expect(headings).toHaveText(['Safety rules (draft)', /^I\.\s*$/, 'II. Maintenance']);
    expect(await headings.nth(2).evaluate((el) => (el as any).__kept)).toBe('I. Maintenance');
    await page.keyboard.press('Control+Z');
    await expect(headings).toHaveText(['Safety rules (draft)', 'I. Maintenance']);

    /* A click into the text box anchored in "See the box" (3.5 in right of
       the margin, at its anchor line), then typing: the box stays inside
       its item, and the list is still one list. */
    const box = page.locator('.a11y-mirror [role="listitem"] > [role="group"]');
    await page.evaluate(async () => {
        const at = { path: { steps: [{ kind: 'BLOCK', idx: 12 }] }, offset: 0 };
        await (window as any).__dispatch({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    });
    const anchor = (await caretBox(page))!;
    const page0 = page.locator('.editor-page[data-page-index="0"]');
    const pxPerIn = (await page0.boundingBox())!.width / (11906 / 1440);
    await page0.click({ position: { x: 4.8 * pxPerIn, y: anchor.y + anchor.h } });
    await expect(box).toHaveAttribute('aria-current', 'true');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Big ');
    await expect(box.locator('[role="listitem"]').first()).toHaveText('1. Big Hammer');
    await expect(box).toHaveAttribute('aria-current', 'true');
    await expect(
        page.locator('.a11y-mirror > [role="list"]', { hasText: 'Last item' }).locator(':scope > [role="listitem"]'),
    ).toHaveCount(3);
});

test('one keystroke in a 200-item list is one small delta and one changed paragraph', async ({ page }) => {
    test.setTimeout(90_000);
    const W_NS = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
    const text = (i: number): string => `Item number ${i} of the list, about sixty characters of plain text`;
    const bytes = docxPackage({
        body:
            Array.from(
                { length: 200 },
                (_, i) =>
                    '<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>' +
                    `<w:r><w:t>${text(i)}</w:t></w:r></w:p>`,
            ).join('') + sectPr(1440),
        docRels: [['rId1', `${REL}numbering`, 'numbering.xml']],
        numbering:
            `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering ${W_NS}>` +
            '<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/>' +
            '<w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>' +
            '</w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>',
    });
    await boot(page);
    await open(page, bytes, text(199));
    expect((await documentText(page)).split('\n').length).toBeGreaterThanOrEqual(200);
    const items = page.locator('.a11y-mirror > [role="list"] > [role="listitem"]');
    await expect(items).toHaveCount(200);

    /* Count the broadcasts' bytes and the mirror's own DOM mutations. */
    await page.evaluate(() => {
        const w = window as any;
        w.__deltas = [];
        w.__mutated = 0;
        w.__engineClient.subscribe((ev: any) => {
            if (ev.type === 'ACCESSIBILITY_TREE_DELTA' && ev.patches.length > 0) {
                w.__deltas.push({
                    kinds: ev.patches.map((p: any) => p.type),
                    bytes: JSON.stringify(ev.patches).length,
                });
            }
        });
        new MutationObserver((records) => {
            w.__mutated += records.length;
        }).observe(document.querySelector('.a11y-mirror')!, {
            subtree: true,
            childList: true,
            attributes: true,
            characterData: true,
        });
    });
    const take = (): Promise<{ deltas: Array<{ kinds: string[]; bytes: number }>; mutated: number }> =>
        page.evaluate(() => {
            const w = window as any;
            const got = { deltas: w.__deltas, mutated: w.__mutated };
            w.__deltas = [];
            w.__mutated = 0;
            return got;
        });

    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    await take();
    await page.keyboard.type('x');
    await expect(items.first().locator(':scope > p')).toHaveText(`x${text(0)}`);
    await settle(page);
    const key = await take();
    expect(key.deltas.map((d) => d.kinds)).toEqual([['UPDATE']]);
    expect(key.deltas[0]!.bytes).toBeLessThan(300);
    /* The item's paragraph swapped for the new one; the item, its marker
       and the other 199 untouched. */
    expect(key.mutated).toBe(1);

    /* Enter at the top renumbers 199 items: their numbers are sent, not
       their text. */
    await page.keyboard.press('Enter');
    await expect(items).toHaveCount(201);
    await expect(items.last().locator(':scope > .a11y-marker')).toHaveText('201. ');
    await settle(page);
    const enter = await take();
    expect(enter.deltas.map((d) => d.kinds)).toEqual([['UPDATE', 'INSERT', 'RELABEL']]);
    expect(enter.deltas[0]!.bytes).toBeLessThan(2_500);
});
