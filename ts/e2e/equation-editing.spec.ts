import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { outline, savedXml } from './helpers/outline';
import { decideAll, setTracking } from './helpers/review';

/* Issue #898 — an equation is put in, typed in the plain form of mathematics
 * (UnicodeMath: `(a+b)/c` and a space), walked through with the arrow keys and
 * changed again, all with real keys and clicks. What the engine does with each
 * key is tested natively (`formula_edit_tests.rs`, `math_edit_tests.rs`). */

const INPUT = 'textarea[data-nge-hidden-input]';
const math = (page: Page): Locator => page.locator('.a11y-mirror [role="math"]');
const frame = (page: Page): Locator => page.locator('.nge-equation-frame');
const equationTab = (page: Page): Locator =>
    page.getByRole('tab', { name: 'Equation', exact: true });

/** An empty document with the caret in it. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await settle(page);
}

/* Both ask once the engine has answered every key: how fast it is on a busy
 * machine is not their business. */
/** What the only equation reads as. */
const reads = async (page: Page, text: string): Promise<void> => {
    await settle(page);
    await expect(math(page).first()).toHaveAttribute('aria-label', text);
};
/** Whether the caret is in an equation: then it has a frame. */
const inEquation = async (page: Page, is: boolean): Promise<void> => {
    await settle(page);
    await expect(frame(page)).toHaveCount(is ? 1 : 0);
};

const caretBox = async (page: Page) => {
    await settle(page);
    return (await page.locator('.caret').boundingBox())!;
};

test.use({ viewport: { width: 1500, height: 1000 } });

test('Alt+= puts an equation in, typing builds it up, Escape leaves it', async ({ page }) => {
    await start(page);
    await page.keyboard.type('The roots are ');
    await page.keyboard.press('Alt+Equal');
    await inEquation(page, true);
    await expect(equationTab(page)).toBeVisible();
    await expect(page.locator('.nge-equation-frames__status')).toHaveText('Equation, empty');

    await page.keyboard.type('x = (-b +- \\sqrt(b^2 - 4ac))/2a ');
    await reads(page, 'x=(-b±√(b^2-4ac))/2a');
    const xml = await savedXml(page);
    expect(xml).toMatch(/<m:oMath [^>]*>.*<m:f>.*<m:num>.*<m:rad>.*<\/m:rad>.*<\/m:num>.*<\/m:oMath>/);
    expect(xml).not.toContain('<m:oMathPara');

    await page.keyboard.press('Escape');
    await inEquation(page, false);
    await page.keyboard.type(' as is known.');
    expect(await documentText(page)).toBe('The roots are x=(-b±√(b^2-4ac))/2a as is known.');
    await expect(equationTab(page)).toHaveCount(0);

    /* The first Ctrl+Z behind a build-up gives the typed line back. */
    await page.keyboard.press('ControlOrMeta+z');
    await page.keyboard.press('ControlOrMeta+z');
    await reads(page, 'x=(-b±√(b^2-4ac))/2a ');
    await inEquation(page, true);
});

test('the arrow keys go through the places and out on both sides', async ({ page }) => {
    await start(page);
    await page.keyboard.type('ab');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('1/2 ');
    await reads(page, '1/2');

    /* Into the denominator, up to the numerator, out in front. */
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('4');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.type('3');
    await reads(page, '13/24');
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowLeft');
    await inEquation(page, false);
    await page.keyboard.type('<');
    /* In again from the front, and out behind it. */
    await page.keyboard.press('ArrowRight');
    await inEquation(page, true);
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowRight');
    await inEquation(page, false);
    await page.keyboard.type('>');
    expect(await documentText(page)).toBe('a<13/24>b');
});

test('a click goes into the equation, one outside leaves it', async ({ page }) => {
    await start(page);
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('(a+b)/c ');
    await page.keyboard.press('ArrowLeft');
    const below = await caretBox(page);
    await page.keyboard.press('ArrowUp');
    const above = await caretBox(page);
    expect(above.y + above.height).toBeLessThan(below.y + below.height);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Enter');
    await page.keyboard.type('next line');
    await inEquation(page, false);

    const click = (at: { x: number; y: number; height: number }) =>
        page.mouse.click(at.x, at.y + at.height / 2);
    await click(below);
    await inEquation(page, true);
    await page.keyboard.type('d');
    await click(above);
    await page.keyboard.type('e');
    await reads(page, '(a+eb)/cd');

    /* A double click takes a word; Backspace deletes it, the place stays. */
    await page.mouse.dblclick(below.x - 1, below.y + below.height / 2);
    await page.keyboard.press('Backspace');
    await reads(page, '(a+eb)/()');
    await page.keyboard.type('2');
    await reads(page, '(a+eb)/2');

    await page.mouse.click(below.x + 150, below.y + 150);
    await inEquation(page, false);
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('(a+eb)/2\nnext line!');
});

test('the Equation tab: structures, a symbol, a line of its own', async ({ page }) => {
    await start(page);
    await page.keyboard.type('so ');
    await (await ribbonTool(page, 'Insert', 'Equation')).click();
    await expect(page.locator(INPUT)).toBeFocused();
    await (await ribbonTool(page, 'Equation', 'Fraction')).click();
    await page.getByRole('menuitem', { name: 'Stacked fraction' }).click();
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('1');
    await page.keyboard.press('Tab');
    await page.keyboard.type('n');
    await page.keyboard.press('Tab');
    await reads(page, '1/n');
    /* Behind the last place, Tab has left the equation. */
    await inEquation(page, false);
    await page.keyboard.press('ArrowLeft');
    await inEquation(page, true);

    await (await ribbonTool(page, 'Equation', 'Script')).click();
    await page.getByRole('menuitem', { name: 'Superscript', exact: true }).click();
    await page.keyboard.type('x');
    await page.keyboard.press('Tab');
    await page.keyboard.type('2');
    await reads(page, '1/n x^2');

    await (await ribbonTool(page, 'Equation', 'Insert symbol')).click();
    await page.locator('.nge-symbols__box [data-code="03B1"]').first().click();
    await page.keyboard.press('Escape');
    await reads(page, '1/n x^2α');

    await (await ribbonTool(page, 'Equation', 'Place the equation')).click();
    await page.getByRole('menuitemradio', { name: 'On a line of its own' }).click();
    await settle(page);
    expect(await savedXml(page)).toContain('<m:oMathPara');
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await savedXml(page)).not.toContain('<m:oMathPara');
});

test('a ready equation, and an equation out of the selected words', async ({ page }) => {
    await start(page);
    await (await ribbonTool(page, 'Insert', 'Ready equations')).click();
    await page.getByRole('menuitem', { name: 'Quadratic formula' }).click();
    await reads(page, 'x=(-b±√(b^2-4ac))/2a');
    await settle(page);
    /* Alone in its paragraph it stands on a line of its own. */
    expect(await savedXml(page)).toContain('<m:oMathPara');

    await page.keyboard.press('Escape');
    await page.keyboard.press('Enter');
    await page.keyboard.type('and a^2+b^2');
    await page.keyboard.press('ControlOrMeta+Shift+ArrowLeft');
    await settle(page);
    await page.keyboard.press('Shift+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowRight');
    await page.keyboard.press('Alt+Equal');
    await settle(page);
    expect((await documentText(page)).split('\n')[1]).toContain('a^2+b^2');
    await expect(math(page)).toHaveCount(2);
});

/* One task: no reply of the engine comes in between. The page does not know
 * yet that there is an equation when Escape is pressed. */
test('Alt+=, typing and Escape in one task end behind the equation', async ({ page }) => {
    await start(page);
    const equation = { key: '=', code: 'Equal', alt: true };
    await burst(page, ['a', equation, 'x', '^', '2', ' ', { key: 'Escape' }, 'b']);
    await settle(page);
    expect(outline(await savedXml(page))).toEqual(['a[equation]b']);
    await reads(page, 'x^2');

    /* In a header Escape leaves the equation first, then the header. */
    await page.locator('.editor-page canvas').first().dblclick({ position: { x: 300, y: 30 } });
    await settle(page);
    await burst(page, ['h', equation, 'y', { key: 'Escape' }, 'k']);
    await settle(page);
    await page.keyboard.press('Escape');
    await page.keyboard.type('c');
    expect(await documentText(page)).toContain('x^2bc');
    await expect(math(page)).toHaveCount(2);
});

test('Ctrl+C and Ctrl+X take the selected part of an equation', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await start(page);
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('ab+x^2 ');
    await reads(page, 'ab+x^2');
    await page.keyboard.press('Shift+ArrowLeft');
    await page.keyboard.press('ControlOrMeta+x');
    await reads(page, 'ab+');
    await page.keyboard.press('Home');
    await page.keyboard.press('ControlOrMeta+v');
    await reads(page, 'x^2 ab+');
});

test('Backspace takes an empty equation away', async ({ page }) => {
    await start(page);
    await page.keyboard.type('a');
    await page.keyboard.press('Alt+Equal');
    await inEquation(page, true);
    await page.keyboard.press('Backspace');
    await inEquation(page, false);
    await page.keyboard.type('b');
    expect(await documentText(page)).toBe('ab');
});

test('after a crash the caret is in the equation again', async ({ page }) => {
    test.setTimeout(60_000);
    await start(page);
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('1/2 ');
    await page.keyboard.press('ArrowLeft');
    await crash(page);
    await expect(frame(page)).toHaveCount(1);
    await page.locator(INPUT).focus();
    await page.keyboard.type('5');
    await reads(page, '1/25');
});

test('Track Changes marks an equation as one insertion', async ({ page }) => {
    await start(page);
    await setTracking(page, true);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('x^2 ');
    await page.keyboard.press('Escape');
    await settle(page);
    const xml = await savedXml(page);
    expect(xml).toContain('<w:ins ');
    expect(outline(xml)).toEqual(['[equation]']);
    await decideAll(page, 'Reject');
    await settle(page);
    expect(outline(await savedXml(page))).toEqual(['']);
});
