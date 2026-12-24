/* Issue #914 — what a copy leaves out of the clipboard and this page keeps.
 *
 * Hidden text is on no flavour a copy hands out (#857): nobody else is given
 * what the user does not see. A cut takes it out of the document all the
 * same, so the engine answers such a copy with a second HTML that has it
 * (`CLIPBOARD_PAYLOAD.own_html`). It stays here, in this page's memory, and
 * the HTML on the clipboard only carries its name: the paste of that very
 * copy, in this page, inserts it whole. Anywhere else the name says nothing.
 */

const NAME = 'data-nge-copy';

let kept: { name: string; html: string } | null = null;

/** The HTML to put on the clipboard for a copy; `own` is kept back. */
export function keepBack(html: string, own: string | undefined): string {
    if (own === undefined) return html;
    const name = crypto.randomUUID();
    const named = html.replace(/^<[a-z][a-z0-9]*/i, (tag) => `${tag} ${NAME}="${name}"`);
    /* Nothing to name it on: the copy is what everyone gets. */
    if (named === html) return html;
    kept = { name, html: own };
    return named;
}

/** The HTML a paste inserts: `html`, or all of the copy it names. */
export function wholeCopy(html: string): string {
    /* No "<" behind the first: a text of nothing else is read once, not once
     * for each of them. */
    const name = new RegExp(`<[^<>]*\\b${NAME}="([0-9a-f-]+)"`).exec(html)?.[1];
    return kept !== null && name === kept.name ? kept.html : html;
}
