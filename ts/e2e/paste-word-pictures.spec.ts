/* Issue #806 - text with pictures copied in Word. Its HTML names files of the
 * computer it was copied on, which no web page can read; the RTF of the same
 * copy holds them. The clipboard below is written here, in the shapes Word
 * writes, and comes as Ctrl+V brings it: in a `paste` event. */
import { expect, test, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { GREEN, RED, expectPainted, images, textWithPictures, waitForImages } from './helpers/images';
import { firePaste } from './helpers/clipboard';
import { heavyPng } from './helpers/large-pictures';

test.use({ viewport: { width: 1280, height: 1000 } });

type Rgb = [number, number, number];
type Size = [width: number, height: number];
const REDDISH: Rgb = [0xd0, 0x20, 0x20];
const GREENISH: Rgb = [0x20, 0xb0, 0x40];

const EMU = 9525;
const picture = (size: Size, rgb: Rgb, bytes = 100): Buffer => heavyPng(...size, rgb, bytes);

/** A picture of `size` (CSS px) in the line, for new readers and for old ones. */
const inRtf = ([w, h]: Size, png: Buffer): string =>
    '{\\*\\shppict{\\pict{\\*\\picprop\\shplid1025{\\sp{\\sn shapeType}{\\sv 75}}}' +
    '\\picscalex100\\picscaley100\\piccropl0\\piccropr0\\piccropt0\\piccropb0' +
    `\\picwgoal${w * 15}\\pichgoal${h * 15}\\pngblip\\bliptag1` +
    `{\\*\\blipuid 00112233445566778899aabbccddeeff}\r\n${png.toString('hex')}}}` +
    '{\\nonshppict{\\pict\\picscalex100\\wmetafile8 010009000003}}';

const inHtml = ([w, h]: Size, n: number): string => {
    const file = `file:///C:/Users/x/AppData/Local/Temp/msohtmlclip1/01/clip_image00${n}.png`;
    return (
        `<!--[if gte vml 1]><v:shape id="P_${n}" style='width:${w}px;height:${h}px'>` +
        `<v:imagedata src="${file}" o:title=""/></v:shape><![endif]--><![if !vml]>` +
        `<img width=${w} height=${h} src="${file}" v:shapes="P_${n}"><![endif]>`
    );
};

function wordCopy(html: string, rtf: string, plain: string): Record<string, string> {
    return {
        'text/plain': plain,
        'text/html':
            '<html xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w="urn:schemas-microsoft-com:office:word">' +
            '<head><meta name=Generator content="Microsoft Word 15"><style><!-- p.MsoNormal ' +
            '{margin:0cm;font-size:12.0pt;font-family:"Times New Roman",serif;} --></style></head>' +
            `<body lang=EN-US><!--StartFragment-->${html}<!--EndFragment--></body></html>`,
        'text/rtf':
            '{\\rtf1\\adeflang1025\\ansi\\ansicpg1252{\\fonttbl{\\f0\\froman Times New Roman;}}' +
            `{\\stylesheet{\\ql Normal;}}\\pard\\plain ${rtf}}`,
    };
}

const WIDE: Size = [200, 100];
const SMALL: Size = [80, 80];

const twoPictures = wordCopy(
    `<p class=MsoNormal>one ${inHtml(WIDE, 1)} two</p>` +
        `<p class=MsoNormal>${inHtml(SMALL, 2)} three</p>`,
    `one ${inRtf(WIDE, picture(WIDE, REDDISH))} two\\par ${inRtf(SMALL, picture(SMALL, GREENISH))} three`,
    'one  two\n three',
);

const notice = (page: Page) => page.locator('.nge-recovery-banner[data-kinds~="paste-notes"]');

const start = async (page: Page, text: string): Promise<void> => {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type(text);
    await settle(page);
};

test.beforeEach(async ({ page }) => {
    await boot(page);
});

test('the pictures come along, as large as in Word, in one step', async ({ page }) => {
    test.setTimeout(60_000);
    await start(page, 'start ');
    /* What is typed while the pictures are read comes behind them. */
    await firePaste(page, twoPictures);
    await page.keyboard.type('!');
    const [red, green] = await waitForImages(page, 2);
    expect([red!.width_emu, red!.height_emu]).toEqual([200 * EMU, 100 * EMU]);
    expect([green!.width_emu, green!.height_emu]).toEqual([80 * EMU, 80 * EMU]);
    await expectPainted(page, red!.rect, RED);
    await expectPainted(page, green!.rect, GREEN);
    expect(await textWithPictures(page)).toBe('start one \ufffc two\n\ufffc three!');
    await expect(notice(page)).toHaveCount(0);

    /* The log has the pictures, not the RTF: a crash loses nothing. */
    await crash(page);
    const [, back] = await waitForImages(page, 2);
    await expectPainted(page, back!.rect, GREEN);

    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await images(page)).length).toBe(0);
    expect(await documentText(page)).toBe('start ');
});

test('a picture the copy does not hold is told; the others are in their places', async ({
    page,
}) => {
    await start(page, 'x ');
    const copy = wordCopy(
        `<p class=MsoNormal>${inHtml([300, 40], 1)}drawing ${inHtml(SMALL, 2)} picture</p>`,
        `{\\shpgrp{\\*\\shpinst\\shpleft0\\shptop0}}drawing ${inRtf(SMALL, picture(SMALL, GREENISH))} picture`,
        'drawing  picture',
    );
    await firePaste(page, copy);
    const [green] = await waitForImages(page, 1);
    await expectPainted(page, green!.rect, GREEN);
    expect(await textWithPictures(page)).toBe('x drawing \ufffc picture');
    await expect(notice(page)).toContainText('1 picture was not pasted');
});

test('a picture alone is the file of Word, not what the screen showed', async ({ page }) => {
    await start(page, 'x ');
    const [html, rtf] = [inHtml(WIDE, 1), inRtf(WIDE, picture(WIDE, REDDISH))];
    const flavours = wordCopy(`<p class=MsoNormal>${html}</p>`, rtf, '');
    await page.evaluate(async (flavours) => {
        const dt = new DataTransfer();
        for (const [type, value] of Object.entries(flavours)) dt.setData(type, value);
        const canvas = new OffscreenCanvas(20, 10);
        canvas.getContext('2d')!.fillRect(0, 0, 20, 10);
        const blob = await canvas.convertToBlob({ type: 'image/png' });
        dt.items.add(new File([blob], 'image.png', { type: 'image/png' }));
        const init = { clipboardData: dt, bubbles: true, cancelable: true };
        document
            .querySelector('textarea[data-nge-hidden-input]')!
            .dispatchEvent(new ClipboardEvent('paste', init));
    }, flavours);
    const [red] = await waitForImages(page, 1);
    expect([red!.width_emu, red!.height_emu]).toEqual([200 * EMU, 100 * EMU]);
    await expectPainted(page, red!.rect, RED);
});
