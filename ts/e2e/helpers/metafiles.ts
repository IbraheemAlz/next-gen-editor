/* Windows metafiles built in the test, call by call (issue #1082): no binary
 * in the tree. Record numbers and layouts: [MS-EMF] 2.3, [MS-WMF] 2.3. */

type Rgb = [number, number, number];

const bytes = (size: 1 | 2 | 4, values: number[]): number[] =>
    values.flatMap((v) => Array.from({ length: size }, (_, i) => (v >> (8 * i)) & 255));

/** A colour as the calls take it: red in the lowest byte. */
export const colorref = ([r, g, b]: Rgb): number => r | (g << 8) | (b << 16);

/** An EMF, `w` x `h` pixels of a screen with four pixels a millimetre. */
export function emf(w: number, h: number, calls: Array<[kind: number, parameters: number[]]>): Uint8Array {
    const record = (kind: number, parameters: number[]): number[] => {
        const padded = [...parameters, ...bytes(1, Array(-parameters.length & 3).fill(0))];
        return [...bytes(4, [kind, 8 + padded.length]), ...padded];
    };
    const frame = [0, 0, w - 1, h - 1, 0, 0, w * 25, h * 25];
    const header = record(1, [
        ...bytes(4, frame),
        ...[0x20, 0x45, 0x4d, 0x46],
        ...bytes(4, [0x10000, 0, calls.length + 2, 1, 0, 0, 0, 1000, 800, 250, 200]),
    ]);
    return new Uint8Array([
        ...header,
        ...calls.flatMap(([kind, parameters]) => record(kind, parameters)),
        ...record(14, bytes(4, [0, 16, 20])),
    ]);
}

/** The calls of an EMF: a rectangle of one colour without an outline, … */
export const filled = (color: Rgb, box: number[]): Array<[number, number[]]> => [
    [39, bytes(4, [1, 0, colorref(color), 0])],
    [37, bytes(4, [1])],
    [37, bytes(4, [0x80000008 | 0])],
    [43, bytes(4, box)],
];

/** … a text whose letters are `step` wide, … */
export const written = (text: string, color: Rgb, x: number, y: number, step: number): Array<[number, number[]]> => {
    const units = Array.from({ length: text.length }, (_, i) => text.charCodeAt(i));
    const letters = [...bytes(2, units), ...(units.length % 2 ? [0, 0] : [])];
    const font = Array<number>(332).fill(0);
    font.splice(0, 8, ...bytes(4, [2, -2 * step]));
    return [
        [82, font],
        [37, bytes(4, [2])],
        [18, bytes(4, [1])],
        [24, bytes(4, [colorref(color)])],
        [
            84,
            [
                ...bytes(4, [0, 0, 0, 0, 1, 0, 0, x, y, units.length, 76, 0, 0, 0, 0, 0]),
                ...bytes(4, [76 + letters.length]),
                ...letters,
                ...bytes(4, units.map(() => step)),
            ],
        ],
    ];
};

/** … and a bitmap of one pixel, drawn over `x`, `y`, `w`, `h`. */
export const pixel = ([r, g, b]: Rgb, [x, y, w, h]: Rgb | number[]): [number, number[]] => [
    81,
    [
        ...bytes(4, [0, 0, 0, 0, x ?? 0, y ?? 0, 0, 0, 1, 1, 80, 40, 120, 4, 0, 0x00cc0020]),
        ...bytes(4, [w ?? 0, h ?? 0]),
        ...bytes(4, [40, 1, 1]),
        ...bytes(2, [1, 24]),
        ...bytes(4, [0, 4, 0, 0, 0, 0]),
        ...[b, g, r, 0],
    ],
];

/** A WMF with the header that says its size, and one ellipse as large. */
export function wmfEllipse(w: number, h: number, color: Rgb): Uint8Array {
    const record = (call: number, parameters: number[]): number[] => [
        ...bytes(4, [3 + parameters.length / 2]),
        ...bytes(2, [call]),
        ...parameters,
    ];
    return new Uint8Array([
        ...bytes(4, [0x9ac6cdd7]),
        ...bytes(2, [0, 0, 0, w, h, 1440, 0, 0, 0]),
        ...bytes(2, [1, 9, 0x300, 0, 0, 2, 0, 0, 0]),
        ...record(0x02fc, [...bytes(2, [0]), ...bytes(4, [colorref(color)]), 0, 0]),
        ...record(0x012d, bytes(2, [0])),
        ...record(0x0418, bytes(2, [h, w, 0, 0])),
        ...record(0, []),
    ]);
}
