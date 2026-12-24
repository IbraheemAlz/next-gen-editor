/**
 * language — issue #454: the controls around the document in English or in
 * Arabic, from the right then, as in Word's Arabic interface. The document has
 * its own language and direction, and the page never mirrors.
 *
 * The choice is this browser's (`browserStore`); until there is one, the first
 * of the browser's languages the interface has. A component takes its words
 * from here (`t`), the table is `@nge/core`'s `arabic.ts`.
 */
import { setInterfaceLanguage, type InterfaceLanguage } from '@nge/core';
import { keep, kept } from './browserStore';

export { interfaceLanguage, t, tn, tParts } from '@nge/core';

const KEY = 'nge.language';

/** The stored text, read; else what the browser asks for. */
export function languageFor(stored: string | null, browser: readonly string[]): InterfaceLanguage {
    if (stored === 'ar' || stored === 'en') return stored;
    const first = browser.find((tag) => /^(?:ar|en)\b/i.test(tag));
    return first !== undefined && /^ar/i.test(first) ? 'ar' : 'en';
}

/** What the page's root said before: English leaves it as the host has it. */
let host: { readonly lang: string; readonly dir: string } | undefined;

function apply(next: InterfaceLanguage): void {
    const root = document.documentElement;
    host ??= { lang: root.lang, dir: root.dir };
    root.lang = next === 'ar' ? 'ar' : host.lang;
    root.dir = next === 'ar' ? 'rtl' : host.dir;
    root.dataset['ngeLanguage'] = next;
    /* The words last: what measures itself for them finds the new side. */
    setInterfaceLanguage(next);
}

/** Take up the stored choice. A host calls it before it renders, so the first
 *  picture has the right words, on the right side. */
export function startLanguage(): void {
    apply(languageFor(kept('local', KEY), navigator.languages));
}

export function chooseLanguage(next: InterfaceLanguage): void {
    keep('local', KEY, next);
    apply(next);
}
