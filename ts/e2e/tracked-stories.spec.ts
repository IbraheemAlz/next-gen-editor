import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { boot, type RibbonTab, ribbonTool, settle } from './helpers/editor';
import {
    decide,
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';

/* Issue #368 — review mode in a header, a footer, a footnote, an endnote and
 * a text box. Before, the Track changes toggle and Accept / Reject were
 * refused while a story was edited, and typing there with review mode on
 * changed the text without a trace: nothing in the review pane, nothing to
 * reject, no `<w:ins>` in the file.
 *
 * Real UI: a double-click on the band (or the toolbar's Insert footnote /
 * endnote / text box) enters the story, real key presses edit it, the
 * toolbar toggles review mode and accepts / rejects all, the review pane's
 * buttons decide one change, File -> Save / Open carries it. `__dispatch`
 * only seeds the body and reads the edited story's text back. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** The body `Alpha body text`, the caret after `Alpha`. */
async function seed(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 5 };
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: 'Alpha body text' });
        await d({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    });
}

/** The text of the story being edited (the body in the body), paragraphs
 *  joined with `\n`; the caret goes back where it was. */
async function storyText(page: Page): Promise<string> {
    await settle(page);
    return page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        const at = (await d({ type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: false })).range;
        await d({ type: 'SELECT_ALL' });
        const clip = await d({ type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: false });
        if (at) await d({ type: 'SET_SELECTION', range: at, caret: at.end });
        return clip.plain as string;
    });
}

const press = async (page: Page, key: string, times = 1): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
};

async function enterHeader(page: Page): Promise<void> {
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 40);
    await expect(page.locator('.story-band')).toHaveCount(1);
}

interface Story {
    badge: string;
    area: string;
    part: string;
    /** What the story opens with before any typing: a note's own mark (which
     *  the plain text leaves out) and its space. */
    opens: string;
    enter: (page: Page) => Promise<void>;
}

const button = (tab: RibbonTab, name: string) => async (page: Page) =>
    (await ribbonTool(page, tab, name)).click();

const STORIES: Story[] = [
    { badge: 'Header', area: 'Header', part: 'word/header1.xml', opens: '', enter: enterHeader },
    {
        badge: 'Footnote 1',
        area: 'Footnote',
        part: 'word/footnotes.xml',
        opens: '\u{FFFC} ',
        enter: button('References', 'Insert footnote'),
    },
    {
        badge: 'Endnote 1',
        area: 'Endnote',
        part: 'word/endnotes.xml',
        opens: '\u{FFFC} ',
        enter: button('References', 'Insert endnote'),
    },
    {
        badge: 'Text box',
        area: 'TextBox',
        part: 'word/document.xml',
        opens: '',
        enter: button('Insert', 'Insert text box'),
    },
];

for (const story of STORIES) {
    test(`${story.area}: typing, Backspace and Enter are recorded, listed, saved and resolved (#368)`, async ({
        page,
    }) => {
        test.setTimeout(90_000);
        await boot(page);
        await seed(page);
        await story.enter(page);
        await page.keyboard.type('Acme Corp');
        await setTracking(page, true);
        await expect(page.locator('.nge-review__btn--track')).toBeEnabled();

        /* An own insertion shrinks; original text is struck, not removed. */
        await page.keyboard.type(' Ltdx');
        await press(page, 'Backspace');
        await press(page, 'Control+Home');
        if (story.opens !== '') await press(page, 'ArrowRight', 2);
        await press(page, 'Delete', 4);
        await press(page, 'Control+End');
        await press(page, 'Enter');
        await page.keyboard.type('line two');
        expect(await storyText(page)).toBe(`${story.opens}Acme Corp Ltd\nline two`);

        const rows = reviewRows(page);
        await expect(rows).toHaveCount(4);
        await expect(rows.locator('.nge-tc__kind')).toHaveText([
            'Inserted',
            'Deleted',
            'Paragraph split',
            'Inserted',
        ]);
        await expect(rows.locator('.nge-tc__story')).toHaveText(Array(4).fill(story.badge));
        await expect(rows.first()).toHaveAttribute('data-story', story.area);

        /* One change, from inside the story: the caret stays in it. */
        await decide(rows.nth(1), 'Accept');
        await expect(rows).toHaveCount(3);
        expect(await storyText(page)).toBe(`${story.opens} Corp Ltd\nline two`);

        /* Saved in the story's part, and listed again when reopened. */
        const saved = await saveThroughFileMenu(page);
        const xml = partXml(saved, story.part);
        expect(xml).toMatch(/<w:ins [^>]*><w:r>(<w:rPr>.*?<\/w:rPr>)?<w:t[^>]*> Ltd<\/w:t>/);
        expect(xml).toMatch(/<w:pPr>.*?<w:rPr><w:ins [^>]*\/>/);
        await openThroughFileMenu(page, saved);
        await expect(rows).toHaveCount(3);
        await expect(rows.locator('.nge-tc__story')).toHaveText(Array(3).fill(story.badge));

        /* All of them, from the body. */
        await decideAll(page, 'Reject');
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await press(page, 'Control+z');
        await expect(rows).toHaveCount(3);
        await decideAll(page, 'Accept');
        const accepted = partXml(await saveThroughFileMenu(page), story.part);
        expect(accepted).not.toMatch(/<w:(ins|del) /);
        expect(accepted).toContain(' Ltd');
        expect(accepted).toContain('line two');
        expect(accepted).not.toContain('Acme');
    });
}

test('Reject all inside a header gives it its text back; the body keeps its own change apart (#368)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await seed(page);
    await setTracking(page, true);
    await page.keyboard.type(' new');
    await enterHeader(page);
    await page.keyboard.type('Head');
    const rows = reviewRows(page);
    await expect(rows).toHaveCount(2);
    /* The body's change first, without a badge. */
    await expect(rows.first()).not.toHaveAttribute('data-story', /./);
    await expect(rows.first().locator('.nge-tc__story')).toHaveCount(0);

    /* The body's change is decided from inside the header: still in it. */
    await decide(rows.first(), 'Reject');
    await expect(rows).toHaveCount(1);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('Alpha body text');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('er');
    expect(await storyText(page)).toBe('Header');

    await decideAll(page, 'Reject');
    expect(await storyText(page)).toBe('');
});
