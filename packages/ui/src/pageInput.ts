/**
 * Issue #850 - the numbers of the page counter, and what the user typed into
 * its "Go to page" box: a page to go to, or a sentence saying why it is none.
 * Pure, unit-tested; `PageCounter.tsx` shows both.
 *
 * Whatever can be answered here is answered here. Only a number past the
 * pages laid out SO FAR has to go to the engine: it lays the rest out and then
 * knows (`cmd.goToPage`).
 */
import type { PageCount } from '@nge/core';
import { t, tn } from './language';
import { toWesternDigits } from './typedNumber';

export type PageInput = { page: number } | { refusal: string };

/** Far more pages than any document has; past it the number is not sent. */
const PAGE_LIMIT = 1_000_000;

/** What "Page 3 of 12" says while the caret is on page `caret`. A jump is
 *  answered before the paint that counts its page: a document that is not laid
 *  out to its end has at least the caret's page, one that is has no more than
 *  were counted until the next paint. */
export function countedPage(caret: number, count: PageCount): { now: number; laid: number } {
    return count.complete
        ? { now: Math.min(caret, count.laid), laid: count.laid }
        : { now: caret, laid: Math.max(caret, count.laid) };
}

/** Why page `page` is not in the document. `count` as far as it is known. */
export function noSuchPage(page: number, count: PageCount | undefined): string {
    return count?.complete
        ? tn(count.laid, 'This document has 1 page.', 'This document has {n} pages.')
        : t('This document has no page {page}.', { page });
}

export function parsePageInput(raw: string, count: PageCount | undefined): PageInput {
    const text = toWesternDigits(raw).trim();
    if (text === '') return { refusal: t('Type a page number.') };
    if (!/^\d+$/.test(text)) return { refusal: t('Type the page as a number, for example 3.') };
    const page = Number(text);
    if (page === 0) return { refusal: t('Page numbers start at 1.') };
    if (page > PAGE_LIMIT || (count?.complete === true && page > count.laid)) {
        return { refusal: noSuchPage(page, count) };
    }
    return { page };
}
