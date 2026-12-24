import type { FontManifest } from '@nge/core';

/** Issues #863 / #908 — the family `--nge-font-emoji` names
 *  (`styles/editor.css`): Insert > Emoji on a system without emoji shows them
 *  in the face the page paints them with. It comes in parts, and the browser
 *  fetches those it shows a character of. What two parts have comes from the
 *  one declared last, so the first part, with the most used emoji, is. */
export function declareEmojiFaces(manifest: FontManifest): void {
    const parts = (manifest.on_demand ?? []).filter((face) => face.color);
    for (const { url, ranges } of parts.reverse()) {
        const source = `url("${import.meta.env.BASE_URL}${url}")`;
        const how = { unicodeRange: ranges, display: 'swap' } as const;
        document.fonts.add(new FontFace('NGE Emoji', source, how));
    }
}
