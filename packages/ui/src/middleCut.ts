/**
 * middleCut — a file's name in a room too narrow for it. The beginning says
 * what it is, the end which one ("… 2026.docx"), so the middle goes. Pure: the
 * caller says what fits.
 */

const segments = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

/** `text`, or as much of its two ends as fits, a "…" between them. */
export function middleCut(text: string, fits: (shown: string) => boolean): string {
    if (fits(text)) return text;
    const letters = Array.from(segments.segment(text), (s) => s.segment);
    const cut = (keep: number): string => {
        const tail = Math.floor(keep / 2);
        const head = letters.slice(0, keep - tail).join('').trimEnd();
        return `${head}…${letters.slice(letters.length - tail).join('').trimStart()}`;
    };
    let least = 0;
    let most = letters.length - 1;
    while (least < most) {
        const keep = Math.ceil((least + most) / 2);
        if (fits(cut(keep))) least = keep;
        else most = keep - 1;
    }
    return cut(least);
}
