/* The first minutes of a new document as a writer spends them, in English and in
 * Arabic: a title, a word in bold in the middle of typing, a font and a size
 * with nothing selected, a click elsewhere and back, Enter inside a word, lines
 * joined and taken apart, and the selections of the mouse. One document from
 * the first step to the last; after each the file says what it should. */
import { expect, test, type Page } from '@playwright/test';
import { at, blank, keys, place, sameAfterReopening, type, withPictures, xmlOf } from './helpers/arabic';
import { openTab, ribbonTool, settle } from './helpers/editor';
import { client } from './helpers/tables';

test.describe.configure({ timeout: 300_000 });

/** The body as its file has it, a line for each paragraph: its style, <- for
 *  one from the right, and the text with *bold* and {font size}. */
async function lines(page: Page): Promise<string[]> {
    const xml = await xmlOf(page);
    return (xml.match(/<w:p[ >].*?<\/w:p>|<w:p\/>/g) ?? []).map((p) => {
        const style = /<w:pStyle w:val="([^"]*)"/.exec(p)?.[1] ?? '';
        const runs = (p.replace(/<w:pPr>.*?<\/w:pPr>/, '').match(/<w:r[ >].*?<\/w:r>/g) ?? []).map((r) => {
            const is = (re: RegExp): string => re.exec(r)?.[1] ?? '';
            const font = is(/w:(?:ascii|cs)="([^"]*)"/);
            const size = Number(is(/<w:sz(?:Cs)? w:val="(\d+)"/)) / 2;
            return {
                text: (r.match(/<w:t[ >].*?<\/w:t>/g) ?? []).join('').replace(/<[^>]*>/g, ''),
                look: `${/<w:b(?:Cs)?\/>/.test(r) ? '*' : ''}${font || size ? `{${font} ${size}}` : ''}`,
            };
        });
        let out = '';
        let look = '';
        for (const run of runs) {
            if (run.look !== look) out += `${look.includes('*') ? '*' : ''}${run.look}`;
            out += run.text;
            look = run.look;
        }
        return `${style}${p.includes('<w:bidi/>') ? '<-' : ''}|${out}${look.includes('*') ? '*' : ''}`;
    });
}

for (const w of [
    {
        name: 'English',
        dir: '',
        title: 'Annual report',
        text: ['The first ', 'bold', ' words.'],
        cut: ['bo', 'ld'],
        letter: 'X',
        more: ' Larger',
        font: 'Gelasio',
        words: ['first', 'words'],
    },
    {
        name: 'Arabic',
        dir: '<-',
        title: 'التقرير السنوي',
        text: ['الكلمة الأولى ', 'غامقة', ' هنا.'],
        cut: ['غا', 'مقة'],
        letter: 'س',
        more: ' أكبر',
        font: 'Cairo',
        words: ['الأولى', 'هنا'],
    },
]) {
    test(`${w.name}: the first minutes of a new document`, async ({ page }) => {
        const step = async (name: string, want: string[]): Promise<void> => {
            expect.soft(await lines(page), name).toEqual(want);
        };
        const line = w.text.join('');
        const heading = `Heading1${w.dir}|${w.title}`;
        const [before, bold, behind] = w.text as [string, string, string];
        /* Behind a heading a paragraph is in the style that follows it. */
        const body = `Normal${w.dir}|`;
        const text = `${body}${before}*${bold}*${behind}`;
        const larger = `{${w.font} 20}${w.more}`;

        await withPictures(page);
        await blank(page);
        await type(page, w.title);
        await page.locator('.nge-styles__trigger').click();
        await page.getByRole('menuitemradio', { name: 'Heading 1' }).click();
        await settle(page);
        await step('the title in Heading 1', [heading]);

        await type(page, `\n${before}`);
        await keys(page, 'Control+b');
        await type(page, bold);
        await keys(page, 'Control+b');
        await type(page, behind);
        await step('a bold word in the middle of typing', [heading, text]);

        await openTab(page, 'Home');
        const box = page.getByLabel('Font family');
        const value = await box.evaluate(
            (el: HTMLSelectElement, name) =>
                [...el.options].find((o) => o.label.replace(/ ·$/, '') === name)!.value,
            w.font,
        );
        await box.selectOption(value);
        const size = await ribbonTool(page, 'Home', 'Font size (pt)', 'spinbutton');
        await size.fill('20');
        await size.press('Enter');
        await type(page, w.more);
        await step('a font and a size with nothing selected', [heading, text + larger]);

        const click = async (
            i: number,
            whole: string,
            piece: string,
            end: 'before' | 'behind',
            options: Parameters<Page['mouse']['click']>[2] & { modifiers?: 'Shift' } = {},
        ): Promise<void> => {
            const b = await place(page, i, whole, piece);
            const right = (end === 'behind') === (w.dir === '');
            const c = await client(page, right ? b.right - 1 : b.left + 1, (b.top + b.bottom) / 2);
            if (options.modifiers) await page.keyboard.down(options.modifiers);
            await page.mouse.click(c.x, c.y, options);
            if (options.modifiers) await page.keyboard.up(options.modifiers);
            await settle(page);
        };
        const all = line + w.more;
        await click(0, w.title, w.title, 'before');
        expect.soft(await at(page, w.title), 'a click in front of the title').toBe(`|${w.title}`);
        await click(1, all, all, 'behind');
        expect.soft(await at(page, all), 'a click behind the text').toBe(`${all}|`);
        await type(page, '!');
        await step('typed on after a click elsewhere and back', [heading, `${text}${larger}!`]);
        await keys(page, 'Backspace');

        await click(1, all, w.cut[0]!, 'behind');
        expect.soft(await at(page, all), 'a click inside the bold word').toBe(all.replace(bold, w.cut.join('|')));
        await type(page, `\n${w.letter}`);
        await step('Enter inside the bold word', [
            heading,
            `${body}${before}*${w.cut[0]}*`,
            `${body}*${w.letter}${w.cut[1]}*${behind}${larger}`,
        ]);
        await keys(page, 'Backspace', 'Backspace');
        await step('Backspace joins the lines again', [heading, text + larger]);

        const joined = heading + text.slice(body.length) + larger;
        await click(0, w.title, w.title, 'behind');
        await keys(page, 'Delete');
        await step('Delete at the end of the title', [joined]);
        await keys(page, 'Control+z');
        await step('and back', [heading, text + larger]);
        await click(1, all, all, 'before');
        await keys(page, 'Backspace');
        await step('Backspace at the start of the text', [joined]);
        await keys(page, 'Control+z');
        await step('and back', [heading, text + larger]);

        const piece = all.slice(all.indexOf(w.words[0]!), all.indexOf(w.words[1]!));
        await click(1, all, w.words[0]!, 'before');
        await click(1, all, piece, 'behind', { modifiers: 'Shift' });
        expect.soft(await at(page, all), 'Shift+click').toBe(all.replace(piece, `[${piece}]`));

        const from = await place(page, 1, all, w.words[0]!);
        const to = await place(page, 1, all, w.words[1]!);
        const a = await client(page, (from.left + from.right) / 2, (from.top + from.bottom) / 2);
        const z = await client(page, (to.left + to.right) / 2, (to.top + to.bottom) / 2);
        await page.mouse.click(a.x, a.y);
        await page.mouse.down({ clickCount: 2 });
        await page.mouse.move((a.x + z.x) / 2, (a.y + z.y) / 2, { steps: 3 });
        await page.mouse.move(z.x, z.y, { steps: 3 });
        await page.mouse.up({ clickCount: 2 });
        await settle(page);
        const words = piece + w.words[1];
        expect.soft(await at(page, all), 'a double click and a drag take whole words').toBe(
            all.replace(words, `[${words}]`),
        );

        await click(1, all, w.words[0]!, 'behind', { clickCount: 3 });
        expect.soft(await at(page, all), 'a triple click').toBe(`[${all}]`);
        await type(page, w.letter);
        await step('typed over the line', [heading, body + w.letter]);
        await keys(page, 'Control+z');
        await step('and back', [heading, text + larger]);
        await sameAfterReopening(page);
    });
}
