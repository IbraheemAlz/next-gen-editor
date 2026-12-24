/**
 * Issues #861 / #763 / #908 — which face to fetch for a character no loaded
 * face draws. Pure: `createFontRegistry` does the fetching.
 *
 * The engine names such characters (`MISSING_GLYPHS`); the manifest's
 * `on_demand` rows say, per face, exactly which characters it has. A face is
 * asked for at most once per engine, so a face that turns out not to help
 * (a damaged file) cannot start a request loop: the engine names the
 * character again after the load, and the next candidate — or nobody — is
 * asked.
 *
 * The emoji face comes in parts (`tools/emoji-font`), and an emoji is one
 * picture only when ONE of them has all its characters: a family out of two
 * parts is three people side by side.
 */
import type { Event } from './types';

/** A face that is loaded only when the document needs it. */
export interface OnDemandFont {
    id: string;
    /** `.ttf` URL, resolved like {@link FontDescriptor.url}. */
    url: string;
    /** The characters it draws, in CSS `unicode-range` syntax. */
    ranges: string;
    /** A part of the colour-emoji face: asked first for emoji, last for plain
     *  text. */
    color?: boolean;
}

export type MissingGlyphs = Extract<Event, { type: 'MISSING_GLYPHS' }>;

/** What to do about a {@link MissingGlyphs} report. */
export interface OnDemandPlan {
    /** Face ids to fetch, in manifest order. */
    load: string[];
    /** Characters no face left to ask has, in report order. */
    unavailable: string;
}

/** `U+2190-21FF,U+2714` as inclusive code point pairs; junk is skipped. */
export function parseUnicodeRanges(ranges: string): [number, number][] {
    const out: [number, number][] = [];
    for (const part of ranges.split(',')) {
        const m = /^\s*U\+([0-9A-F]{1,6})(?:-([0-9A-F]{1,6}))?\s*$/i.exec(part);
        if (!m?.[1]) continue;
        const from = parseInt(m[1], 16);
        const to = m[2] === undefined ? from : parseInt(m[2], 16);
        if (from <= to) out.push([from, to]);
    }
    return out;
}

/** Choose the faces for `report` among the `faces` not in `asked`: for text
 *  character by character, for an emoji the first that has all of it, else what
 *  its parts need.
 *
 *  `standIns` are the loaded faces of last resort: a colour one, the one for
 *  formulas (#1029). The engine names what only they draw as well, because a
 *  face made for text may have it; when none is left to ask, the reader still
 *  sees no box. */
export function planOnDemand(
    report: Pick<MissingGlyphs, 'text' | 'emoji' | 'emoji_clusters'>,
    faces: readonly OnDemandFont[],
    asked: ReadonlySet<string>,
    standIns: ReadonlySet<string> = new Set(),
): OnDemandPlan {
    const all = faces.map((f) => {
        const ranges = parseUnicodeRanges(f.ranges);
        const has = (c: number): boolean => ranges.some(([from, to]) => from <= c && c <= to);
        return { id: f.id, color: f.color === true, has };
    });
    const open = all.filter((f) => !asked.has(f.id));
    const loaded = all.filter((f) => standIns.has(f.id));
    const load = new Set<string>();
    let unavailable = '';
    const choose = (chars: string, emoji: boolean): void => {
        /* Stable sort: manifest order within each half. */
        const order = [...open].sort((a, b) => Number(b.color === emoji) - Number(a.color === emoji));
        for (const ch of chars) {
            const c = ch.codePointAt(0) ?? 0;
            const shown = loaded.filter((f) => f.has(c));
            /* A second picture of it is no better. */
            const pictured = shown.some((f) => f.color);
            if (emoji && pictured) continue;
            const face = order.find((f) => f.has(c) && !(f.color && pictured));
            if (face) load.add(face.id);
            else if (shown.length === 0 && !unavailable.includes(ch)) unavailable += ch;
        }
    };
    choose(report.text, false);
    /* The longest first: the part with a couple has the woman alone as well. */
    const pictures = report.emoji_clusters ?? [...report.emoji];
    for (const emoji of [...pictures].sort((a, b) => b.length - a.length)) {
        const chars = [...emoji].map((ch) => ch.codePointAt(0) ?? 0);
        const whole = open.filter((f) => f.color && chars.every(f.has));
        const face = whole.find((f) => load.has(f.id)) ?? whole[0];
        if (face) load.add(face.id);
        else choose(emoji, true);
    }
    return { load: open.filter((f) => load.has(f.id)).map((f) => f.id), unavailable };
}
