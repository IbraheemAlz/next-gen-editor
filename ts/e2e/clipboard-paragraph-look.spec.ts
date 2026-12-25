import { test, expect } from '@playwright/test';
import {
    copyKeys,
    editorPage,
    firePaste,
    pasteKeys,
    putOnClipboard,
    savedXml,
} from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { settle } from './helpers/editor';
import { openDocx } from './helpers/tables';

/* Issue #1085 — a copied paragraph lost its indents, spacing, borders and tab
 * stops, and all of the look a style gave it where the style is unknown. Such a
 * style comes along now (issue #1301). */

const OWN =
    '<w:pBdr><w:left w:val="single" w:sz="24" w:space="4" w:color="C00000"/></w:pBdr>' +
    '<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/></w:tabs>' +
    '<w:spacing w:before="240" w:after="60" w:line="480" w:lineRule="auto"/>' +
    '<w:ind w:left="1440" w:right="284" w:hanging="720"/>';

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Warning"><w:name w:val="Warning"/>' +
        '<w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="400"/><w:ind w:left="700"/>' +
        '<w:jc w:val="center"/></w:pPr><w:rPr><w:i/><w:color w:val="C00000"/></w:rPr></w:style>',
);

const DOCUMENT = documentXml(
    `<w:p><w:pPr>${OWN}</w:pPr><w:r><w:t>Formatted here</w:t></w:r></w:p>` +
        `<w:p><w:pPr><w:bidi/>${OWN}</w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>نص منسق</w:t></w:r></w:p>` +
        '<w:p><w:pPr><w:pStyle w:val="Warning"/></w:pPr><w:r><w:t>Mind the gap</w:t></w:r></w:p>' +
        '<w:p><w:r><w:t>end</w:t></w:r></w:p>',
);

/** The `<w:pPr>` of the paragraph that holds `text`. */
function propertiesOf(xml: string, text: string): string {
    const paragraph = (xml.match(/<w:p[ >].*?<\/w:p>/gs) ?? []).find((p) => p.includes(text));
    expect(paragraph, `${text} in ${xml}`).toBeDefined();
    return paragraph!.match(/<w:pPr>.*?<\/w:pPr>/s)?.[0] ?? '';
}

/** The definition of the style called `name`. */
function definitionOf(styles: string, name: string): string {
    const all = styles.match(/<w:style .*?<\/w:style>/gs) ?? [];
    const named = all.filter((xml) => xml.includes(`<w:name w:val="${name}"/>`));
    expect(named, `${name} in ${styles}`).toHaveLength(1);
    return named[0]!;
}

test('a copied paragraph looks the same in another document', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context);
    await openDocx(a, 'look.docx', storedDocx(DOCUMENT, STYLES));
    await a.keyboard.press('Control+a');
    const clip = await copyKeys(a, 'Mind the gap');
    /* Another program reads the same from the CSS. */
    expect(clip['text/html']).toMatch(/margin-left:\s*72pt/);

    const b = await editorPage(context, 'before');
    await b.keyboard.press('Enter');
    await pasteKeys(b);
    const xml = await savedXml(b);
    for (const text of ['Formatted here', 'نص منسق']) {
        const look = propertiesOf(xml, text);
        expect(look).toMatch(/<w:left w:val="single" w:sz="24" w:space="4" w:color="C00000"\/>/);
        expect(look).toMatch(/<w:tab w:val="right" w:leader="dot" w:pos="9000"\/>/);
        expect(look).toMatch(/w:before="240"/);
        expect(look).toMatch(/w:after="60"/);
        expect(look).toMatch(/w:line="480"/);
        expect(look).toMatch(/w:hanging="720"/);
    }
    expect(propertiesOf(xml, 'نص منسق')).toContain('<w:bidi/>');
    /* This document had no "Warning": the style came along with its look, and
       the text says nothing of its own. */
    expect(propertiesOf(xml, 'Mind the gap')).toBe('<w:pPr><w:pStyle w:val="Warning"/></w:pPr>');
    const run = xml.match(/<w:r>(?:(?!<\/w:r>).)*Mind the gap/s)![0];
    expect(run).not.toMatch(/<w:i\/>|C00000/);
    const warning = definitionOf(await savedXml(b, 'word/styles.xml'), 'Warning');
    for (const look of ['<w:jc w:val="center"/>', 'w:after="400"', '<w:i/>', 'C00000']) {
        expect(warning).toContain(look);
    }

    /* One step takes all of it out again. */
    await b.keyboard.press('Control+z');
    await settle(b);
    expect(await savedXml(b)).not.toContain('Formatted here');
    expect(await savedXml(b, 'word/styles.xml')).not.toContain('Warning');
});

test('where the style is known a copied paragraph follows it', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context);
    await openDocx(a, 'look.docx', storedDocx(DOCUMENT, STYLES));
    await a.keyboard.press('Control+a');
    await copyKeys(a, 'Mind the gap');
    await a.keyboard.press('Control+End');
    await a.keyboard.press('Enter');
    await pasteKeys(a);
    const paragraphs = (await savedXml(a)).match(/<w:p[ >].*?<\/w:p>/gs) ?? [];
    const copies = paragraphs.filter((p) => p.includes('Mind the gap'));
    expect(copies).toHaveLength(2);
    expect(copies[1]).toContain('<w:pStyle w:val="Warning"/>');
    expect(copies[1]).not.toMatch(/<w:jc |<w:ind |<w:spacing |<w:color /);
});

const WORD =
    '<html xmlns:w="urn:schemas-microsoft-com:office:word"><head><style>' +
    'p.MsoNormal {margin-top:0in;margin-right:0in;margin-bottom:8.0pt;margin-left:0in;line-height:115%;}' +
    '</style></head><body><!--StartFragment-->' +
    "<p class=MsoNormal style='margin-top:12.0pt;margin-left:1.0in;text-indent:-.5in;" +
    'line-height:200%;tab-stops:right dotted 451.3pt;border:none;' +
    "border-bottom:solid #C00000 1.0pt;mso-border-bottom-alt:solid #C00000 .75pt;padding:0in;" +
    "mso-padding-alt:0in 0in 1.0pt 0in'>From Word<o:p></o:p></p>" +
    '<p class=MsoNormal>As here<o:p></o:p></p><!--EndFragment--></body></html>';

test('a paragraph from Word keeps its indents, spacing, border and tab stop', async ({
    context,
}) => {
    const page = await editorPage(context);
    await firePaste(page, { 'text/html': WORD, 'text/plain': 'From Word\nAs here' });
    await settle(page);
    const xml = await savedXml(page);
    const look = propertiesOf(xml, 'From Word');
    expect(look).toMatch(/w:before="240"/);
    expect(look).toMatch(/w:line="480"/);
    expect(look).toMatch(/w:hanging="720"/);
    expect(look).toMatch(/<w:tab w:val="right" w:leader="dot" w:pos="9026"\/>/);
    expect(look).toMatch(/<w:bottom w:val="single" w:sz="6" w:space="1" w:color="C00000"\/>/);
    expect(propertiesOf(xml, 'As here')).not.toMatch(/<w:ind|<w:pBdr|<w:tabs/);
});

test('a web page keeps its line height and its gaps to itself', async ({ context }) => {
    const page = await editorPage(context);
    await putOnClipboard(
        page,
        '<p style="margin:1em 0 24px;line-height:28px">plain</p>' +
            '<blockquote style="margin:0 0 16px 40px"><p>quoted</p></blockquote>',
        'plain\nquoted',
    );
    await pasteKeys(page);
    const xml = await savedXml(page);
    expect(propertiesOf(xml, 'plain')).not.toMatch(/<w:spacing|<w:ind/);
    expect(propertiesOf(xml, 'quoted')).toMatch(/(w:left|w:start)="600"/);
});
