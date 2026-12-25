/* Issue #490 — the faces a `?test=` case is set in: the files the shell
   serves (`fonts.json`), under their ids there. */

import type { OnDemandFont } from '@nge/core';

export interface FaceManifest {
    fonts: readonly { id: string; url: string }[];
    on_demand: readonly OnDemandFont[];
}

const MIXED = ['noto-naskh', 'liberation'];
/* What the fixtures' Calibri and Simplified Arabic are drawn in (#329). */
const SUBSTITUTED = ['liberation', 'noto-naskh', 'carlito'];

const CASE_FACES: Readonly<Record<string, readonly string[]>> = {
    'hello-arabic': ['noto-naskh'],
    'editing-arabic': ['noto-naskh'],
    'docx-round-trip': ['noto-naskh'],
    'a4-justified-mixed': MIXED,
    'a4-kashida': MIXED,
    'rich-text': MIXED,
    'rich-text-cs-size': MIXED,
    shading: MIXED,
    'cell-text': MIXED,
    'row-exceptions': MIXED,
    hyphenation: MIXED,
    'hyphenation-off': MIXED,
    'theme-fonts': ['liberation', 'amiri', 'noto-naskh'],
    'font-substitution': SUBSTITUTED,
    charts: SUBSTITUTED,
    'charts-report': SUBSTITUTED,
    'visible-text': ['liberation', 'noto-naskh', 'noto-symbols2'],
    formulas: ['liberation', 'noto-naskh', 'dejavu-math'],
};

/** The faces of `testCase`, in the order they are loaded: Latin text alone,
 *  unless the case is listed. */
export function caseFaces(
    testCase: string,
    { fonts, on_demand }: FaceManifest,
): { id: string; url: string }[] {
    const faces = (CASE_FACES[testCase] ?? ['liberation']).map((id) => {
        const face = [...fonts, ...on_demand].find((f) => f.id === id);
        if (!face) throw new Error(`fonts.json has no face "${id}" (${testCase})`);
        return { id, url: face.url };
    });
    /* Issues #861 / #908 — every part of the emoji face. */
    const emoji = testCase === 'visible-text' ? on_demand.filter((f) => f.color) : [];
    return [...faces, ...emoji.map(({ id, url }) => ({ id, url }))];
}

export const LISTED_CASES: readonly string[] = Object.keys(CASE_FACES);
