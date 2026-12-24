/**
 * Issue #846 — what a person typed or pasted into an address box, as the
 * `target` of `setLink`: `example.com` is `https://example.com`,
 * `name@example.com` is `mailto:…`, `#Budget` is a bookmark of the document.
 *
 * Which schemes an editor opens is the ENGINE's rule
 * (`engine::html::safe_link_target`), checked again when the link is made and
 * when it is followed; {@link LINK_SCHEMES} only words the refusal before the
 * dialog closes.
 *
 * Pure, so it is unit-tested.
 */
import { t } from './i18n';
import type { LinkAddress } from './types';

const LINK_SCHEMES = ['http', 'https', 'mailto', 'ftp', 'tel'];

export type TypedLinkAddress =
    | { ok: true; target: LinkAddress }
    /** `empty`: nothing typed yet. `reason` is for the user. */
    | { ok: false; empty: boolean; reason: string };

const refuse = (reason: string): TypedLinkAddress => ({
    ok: false,
    empty: false,
    reason,
});

/* eslint-disable-next-line no-control-regex -- the point of the test */
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

/** `true` when `rest` (what follows `word:`) makes `word` a host, not a
 *  scheme: `localhost:8080/x`, `example.com:443`. */
function isPort(word: string, rest: string): boolean {
    return /^\d{1,5}(?:[/?#]|$)/.test(rest) && !LINK_SCHEMES.includes(word.toLowerCase());
}

export function normalizeLinkAddress(raw: string): TypedLinkAddress {
    const typed = raw.trim();
    if (typed === '') return { ok: false, empty: true, reason: '' };
    if (CONTROL.test(typed)) {
        return refuse(t('This address contains characters that are not allowed.'));
    }
    if (typed.startsWith('#')) {
        const name = typed.slice(1);
        if (name === '') return refuse(t('Type the name of a bookmark after #.'));
        return { ok: true, target: { type: 'PLACE', place: { type: 'BOOKMARK', name } } };
    }
    /* A space inside an address would end it in most readers. */
    const address = typed.replace(/\s/gu, '%20');
    const url = (full: string): TypedLinkAddress => ({
        ok: true,
        target: { type: 'URL', url: full },
    });

    const scheme = /^([a-z][a-z0-9+.-]*):(.*)$/i.exec(address);
    if (scheme?.[1] !== undefined && !isPort(scheme[1], scheme[2] ?? '')) {
        if (!LINK_SCHEMES.includes(scheme[1].toLowerCase())) {
            return refuse(
                t(
                    'Only web (https://), e-mail (mailto:), ftp and phone (tel:) addresses can be linked.',
                ),
            );
        }
        const rest = (scheme[2] ?? '').replace(/^\/\//, '');
        return rest === '' ? refuse(t('This address is not complete.')) : url(address);
    }
    if (address.startsWith('//')) return url(`https:${address}`);
    if (/^[/\\.?]/.test(address)) {
        return refuse(t('Type a full address, such as https://example.com.'));
    }
    if (/^[^/?#]+@[^/?#@]+$/.test(address)) return url(`mailto:${address}`);
    return url(`https://${address}`);
}

/** The characters that change the order the text around them is drawn in
 *  (Unicode `Bidi_Control`). */
const BIDI_CONTROL = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;

/** `address` as it may be shown to a person deciding whether to follow it.
 *  With an override character in it, one that leads to `evil.example` can be
 *  drawn as `https://bank.com/…`; each is spelled the way a browser sends it. */
export function shownAddress(address: string): string {
    return address.replace(BIDI_CONTROL, encodeURIComponent);
}

/** Open a followed link's `url` (`LinkDestination.URL`) beside the editor:
 *  never in its own tab, and without a handle back to it. */
export function openExternalLink(url: string): void {
    window.open(url, '_blank', 'noopener,noreferrer');
}
