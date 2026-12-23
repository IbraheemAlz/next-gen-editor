import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issue #707 — bold text that names no font stays in the script's DECLARED
 * default family (`fonts.json` `defaults_by_script`: Latin -> Liberation
 * Sans, Arabic -> Amiri), through the REAL shell: text typed into the hidden
 * textarea, bolded with Ctrl+B / the toolbar's Bold button.
 *
 * The bug: `FontStack::resolve_detailed` took the first face of the whole
 * walk (declared default, covering faces by id, then EVERY loaded face)
 * whose own metadata was bold, so as soon as any bold file was loaded a
 * bold run jumped to it - another family (different widths, line breaks),
 * and `.notdef` when it lacked the script. The fix resolves the family
 * first, then the family's closest weight, then faux bold on it.
 *
 * Only Regular files ship, so the bold files are made here, at test time:
 * a shipped face fetched from `fonts/` with its `OS/2` weight class set to
 * 700 and its `fsSelection` BOLD bit set (outlines and family name kept),
 * loaded under a new id through `LOAD_FONT` - how a host's JIT bold file
 * arrives. That, opening an empty document and the read-backs are SETUP;
 * the typing and the bold toggle are the behaviour under test.
 *
 * Evidence is engine truth (headless Chrome never composites the
 * interactive canvas, CLAUDE.md):
 *   - the `SELECTION_CHANGED` slot read-back (`slot_formats.*.font_family`:
 *     the face the font stack resolves for the caret run's slot, weight
 *     and slant included), and
 *   - the PDF export's embedded fonts: every `/BaseFont` is `TAG+<font id>`
 *     of a face the laid-out runs SHAPED glyphs with. */

const INPUT = 'textarea[data-nge-hidden-input]';
const ARABIC = 'مرحبا بالعالم';
const LATIN = 'Hello bold world';

/** A loaded bold face of ANOTHER family (covers Arabic and Latin). */
const CAIRO_BOLD = 'test-cairo-bold';
/** Liberation Sans's own bold file (the Latin default's family). */
const LIBERATION_BOLD = 'test-liberation-bold';

/** Setup: load `fonts/<file>` re-flagged bold under `id`. */
async function loadBoldVariant(page: Page, id: string, file: string): Promise<void> {
    const type = await page.evaluate(
        async ({ id, file }) => {
            const res = await fetch(new URL(`fonts/${file}`, document.baseURI));
            const bytes = new Uint8Array(await res.arrayBuffer());
            const view = new DataView(bytes.buffer);
            let patched = false;
            for (let i = 0; i < view.getUint16(4); i++) {
                const rec = 12 + 16 * i;
                if (String.fromCharCode(...bytes.subarray(rec, rec + 4)) !== 'OS/2') continue;
                const os2 = view.getUint32(rec + 8);
                view.setUint16(os2 + 4, 700); // usWeightClass
                const fs = view.getUint16(os2 + 62); // fsSelection: -ITALIC -REGULAR +BOLD
                view.setUint16(os2 + 62, (fs & ~0x41) | 0x20);
                patched = true;
            }
            if (!patched) throw new Error(`${file}: no OS/2 table`);
            const evt = await (window as any).__engineClient.loadFont(id, bytes);
            return evt.type as string;
        },
        { id, file },
    );
    expect(type).toBe('FONT_LOADED');
}

/** Setup: an empty document, every `SELECTION_CHANGED` recorded, the
 *  hidden textarea focused. */
async function emptyDocument(page: Page): Promise<void> {
    const type = await page.evaluate(async () => {
        const w = window as any;
        const evt = await w.__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode(''),
            format: 'plain_text',
            name: 'bold.txt',
        });
        if (!w.__boldSelLog) {
            w.__boldSelLog = true;
            w.__engineClient.subscribe((e: any) => {
                if (e.type === 'SELECTION_CHANGED') w.__boldSel = e;
            });
        }
        return evt.type as string;
    });
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
    await page.locator(INPUT).focus();
}

interface SlotFormat {
    font_family: string;
    bold: boolean;
    italic: boolean;
}

/** The engine's latest selection read-back, after every posted command. */
async function slots(page: Page): Promise<{ latin: SlotFormat; complex_script: SlotFormat }> {
    await settle(page);
    return page.evaluate(() => (window as any).__boldSel.slot_formats);
}

/** The font ids whose glyphs the document's PDF export embeds. */
async function shapedFaces(page: Page): Promise<string[]> {
    return page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'EXPORT_PDF', conformance: 'A2u' });
        if (evt.type !== 'PDF_EXPORTED') throw new Error(`EXPORT_PDF: ${evt.type}`);
        const text = new TextDecoder('latin1').decode(evt.bytes as Uint8Array);
        const ids = new Set<string>();
        for (const m of text.matchAll(/\/BaseFont\s*\/(?:[A-Z]{6}\+)?([A-Za-z0-9._-]+)/g)) {
            ids.add(m[1]!);
        }
        return [...ids].sort();
    });
}

test.beforeEach(async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await loadBoldVariant(page, CAIRO_BOLD, 'Cairo-Regular.ttf');
});

test('#707: bold Arabic with no font keeps the declared Arabic face, not a loaded bold face of another family', async ({
    page,
}) => {
    await emptyDocument(page);
    await page.keyboard.insertText(ARABIC);
    await page.keyboard.press('Shift+Home');
    await page.keyboard.press('Control+b');

    const cs = (await slots(page)).complex_script;
    expect(cs.bold, 'Ctrl+B bolded the Arabic text').toBe(true);
    expect(cs.font_family).toBe('amiri');
    /* The glyphs were shaped with Amiri (synthesized bold), never with the
     * Cairo Bold file. */
    const faces = await shapedFaces(page);
    expect(faces).toContain('amiri');
    expect(faces).not.toContain(CAIRO_BOLD);
});

test("#707: bold Latin with no font takes Liberation Sans's own bold file, never another family's", async ({
    page,
}) => {
    await loadBoldVariant(page, LIBERATION_BOLD, 'LiberationSans-Regular.ttf');
    await emptyDocument(page);
    await page.keyboard.type(LATIN);
    await page.keyboard.press('Shift+Home');
    await page.getByRole('button', { name: 'Bold', exact: true }).click();

    const latin = (await slots(page)).latin;
    expect(latin.bold, 'the toolbar bolded the Latin text').toBe(true);
    expect(latin.font_family).toBe(LIBERATION_BOLD);
    const faces = await shapedFaces(page);
    expect(faces).toContain(LIBERATION_BOLD);
    expect(faces).not.toContain(CAIRO_BOLD);
});
