import { test, type Page } from '@playwright/test';
import { makeBook, type Book, type BookOptions } from './book';
import { readZipEntry } from './docx';
import { boot, settle } from './editor';
import { openFile } from './files';
import { DOCX_MIME } from './tables';

/* The book of `book.ts` open in the editor, for `book-*.spec.ts`: whether
 * things are RIGHT in a document of 300 pages. How long they take is
 * `tools/perf/run.mjs --book`. */

/** A book is three hundred letters: a test of one has the time of several (more
 *  with `--timeout`), and what it expects of the whole of it has some, too. */
const BOOK_TIMEOUT = 300_000;
export const LONG = { timeout: 120_000 };

/** The editor with the book open, and its `word/document.xml`. */
export async function openBook(
    page: Page,
    options: BookOptions = {},
): Promise<Book & { source: string }> {
    test.info().setTimeout(Math.max(test.info().timeout, BOOK_TIMEOUT));
    /* A step that never comes says which one it is, before the test is over. */
    page.setDefaultTimeout(LONG.timeout);
    const book = makeBook(options);
    await boot(page);
    const buffer = Buffer.from(book.bytes);
    await openFile(page, { name: 'book.docx', mimeType: DOCX_MIME, buffer });
    return { ...book, source: readZipEntry(book.bytes, 'word/document.xml') };
}

/** The text of every paragraph of a part, those in tables too. A tab is a tab,
 *  what is deleted in review mode is no text. */
export function paragraphs(xml: string): string[] {
    const text = (paragraph: string): string =>
        [...paragraph.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>|<w:tab\/>/g)]
            .map(([token, words]) => (token === '<w:tab/>' ? '\t' : words))
            .join('');
    return xml.split('</w:p>').slice(0, -1).map(text);
}

/** The first line in which two texts differ, for a message one can read. */
export function difference(now: string[], then: string[]): string | undefined {
    const at = now.findIndex((line, i) => line !== then[i]);
    if (at < 0 && now.length === then.length) return undefined;
    const i = at < 0 ? now.length : at;
    const short = (line: string | undefined): string => JSON.stringify(line?.slice(0, 160));
    return `paragraph ${i} of ${now.length} (${then.length}): ${short(now[i])} instead of ${short(then[i])}`;
}

/** The caret behind `word`, which stands in the document once: the end of the
 *  match, whichever way its paragraph reads. */
export async function goBehind(page: Page, word: string): Promise<void> {
    await page.evaluate(async (text) => {
        const d = (window as any).__dispatch;
        const query = { text, match_case: true, whole_words: false };
        const found = await d({ type: 'GO_TO_MATCH', query, to: { type: 'NEXT' } });
        if (found.type !== 'SELECTION_CHANGED') throw new Error(`${text}: ${found.type}`);
        const { end } = found.range;
        await d({ type: 'SET_SELECTION', range: { start: end, end }, caret: end });
        (document.querySelector('textarea[data-nge-hidden-input]') as HTMLElement).focus();
    }, word);
    await settle(page);
}

export interface Heading {
    level: number;
    /** "3.2", as the page shows it; "" when it has none. */
    number: string;
    text: string;
}

/** The headings as the engine lists them, for the Navigation pane too. */
export async function headings(page: Page): Promise<Heading[]> {
    return page.evaluate(async () => {
        const reply = await (window as any).__dispatch({ type: 'GET_DOCUMENT_OUTLINE' });
        return reply.headings.map(({ level, number, text }: any) => ({
            level,
            number: number ?? '',
            text,
        }));
    });
}

/** The headings down to `deepest`, each with the page it stands on, counted
 *  from 1. The caret goes through all of them. */
export async function placedHeadings(
    page: Page,
    deepest = 9,
): Promise<(Heading & { page: number })[]> {
    return page.evaluate(async (deepest) => {
        const w = window as any;
        /* All pages are there, and say where they begin. */
        const painted = await w.__dispatch({ type: 'EXPAND_LAYOUT', target_y: 1e9 });
        const tops: number[] = painted.page_tops;
        const outline = await w.__dispatch({ type: 'GET_DOCUMENT_OUTLINE' });
        const wanted: any[] = outline.headings.filter((h: any) => h.level <= deepest);
        /* All at once: the engine answers them one after the other. */
        const told = await Promise.all(
            wanted.map(({ path }) => {
                const at = { path, offset: 0 };
                return w.__dispatch({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
            }),
        );
        return wanted.map(({ level, number, text }, n) => {
            const above = tops.filter((top) => top <= told[n].caret.y + 1);
            return { level, number: number ?? '', text, page: above.length };
        });
    }, deepest);
}
