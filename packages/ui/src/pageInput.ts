/**
 * Issue #850 - what the user typed into the "Go to page" box: a page to go
 * to, or a sentence saying why it is none. Pure, unit-tested; `PageCounter.tsx`
 * shows the box.
 *
 * Whatever can be answered here is answered here. Only a number past the
 * pages laid out SO FAR has to go to the engine: it lays the rest out and then
 * knows (`cmd.goToPage`).
 */
import type { PageCount } from '@nge/core';

export type PageInput = { page: number } | { refusal: string };

/** Far more pages than any document has; past it the number is not sent. */
const PAGE_LIMIT = 1_000_000;

/** The digits a person types: Western, Arabic (٣) or Persian / Urdu (۳). */
function toWesternDigits(text: string): string {
    return text.replace(/[\u0660-\u0669\u06F0-\u06F9]/g, (d) =>
        String((d.codePointAt(0) ?? 0) & 0xf),
    );
}

function pagesText(n: number): string {
    return n === 1 ? '1 page' : `${n} pages`;
}

/** Why page `page` is not in the document. `count` as far as it is known. */
export function noSuchPage(page: number, count: PageCount | undefined): string {
    return count?.complete
        ? `This document has ${pagesText(count.laid)}.`
        : `This document has no page ${page}.`;
}

export function parsePageInput(raw: string, count: PageCount | undefined): PageInput {
    const text = toWesternDigits(raw).trim();
    if (text === '') return { refusal: 'Type a page number.' };
    if (!/^\d+$/.test(text)) return { refusal: 'Type the page as a number, for example 3.' };
    const page = Number(text);
    if (page === 0) return { refusal: 'Page numbers start at 1.' };
    if (page > PAGE_LIMIT || (count?.complete === true && page > count.laid)) {
        return { refusal: noSuchPage(page, count) };
    }
    return { page };
}
