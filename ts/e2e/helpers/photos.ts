import { expect, type Page } from '@playwright/test';
import { pixels, type Img } from './images';

/* A photo as a phone writes it (issue #1097): a real JPEG of 160 x 100 pixels
 * whose EXIF data says how the phone was held. What is stored: red top left,
 * green top right, blue bottom left, yellow bottom right. */

const RED = [208, 32, 32];
const GREEN = [32, 176, 64];
const BLUE = [32, 64, 208];
const YELLOW = [240, 200, 32];

/** What is seen top left, top right, bottom left and bottom right. */
type Corners = [number[], number[], number[], number[]];
/** … of the pixels as they are stored. */
export const STORED: Corners = [RED, GREEN, BLUE, YELLOW];
/** … of a photo whose mark is 6: the phone was held upright. */
export const UPRIGHT: Corners = [BLUE, RED, YELLOW, GREEN];
/** … whose mark is 3: it was upside down. */
export const TURNED_ROUND: Corners = [YELLOW, BLUE, GREEN, RED];

/** The file of a photo with `mark` (1: as stored … 8). */
export async function photo(page: Page, mark: number): Promise<number[]> {
    return page.evaluate(
        async ({ mark, colours }) => {
            const canvas = document.createElement('canvas');
            [canvas.width, canvas.height] = [160, 100];
            const g = canvas.getContext('2d')!;
            colours.forEach((c, i) => {
                g.fillStyle = `rgb(${c.join()})`;
                g.fillRect((i % 2) * 80, i < 2 ? 0 : 50, 80, 50);
            });
            const blob: Blob = await new Promise((resolve, reject) =>
                canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('toBlob'))), 'image/jpeg', 1),
            );
            const jpeg = [...new Uint8Array(await blob.arrayBuffer())];
            const exif = [
                ...[0xff, 0xe1, 0, 34, ...[...'Exif'].map((c) => c.charCodeAt(0)), 0, 0],
                ...[0x4d, 0x4d, 0, 0x2a, 0, 0, 0, 8, 0, 1],
                ...[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, mark, 0, 0, 0, 0, 0, 0],
            ];
            /* Behind the start mark. */
            return [...jpeg.slice(0, 2), ...exif, ...jpeg.slice(2)];
        },
        { mark, colours: STORED },
    );
}

/** The picture shows `corners` where it is seen: `turned`, its frame lies on
 *  its side. */
export async function expectSeen(
    page: Page,
    img: Img,
    corners: Corners,
    turned: boolean,
): Promise<void> {
    const { x, y, w, h } = img.rect;
    const [sw, sh] = turned ? [h, w] : [w, h];
    const [cx, cy] = [x + w / 2, y + h / 2];
    const points = [-1, 1].flatMap((v) =>
        [-1, 1].map((u) => ({ x: cx + (u * sw) / 4, y: cy + (v * sh) / 4 })),
    );
    await expect
        .poll(async () => {
            const got = await pixels(page, points);
            return got.map((px, i) =>
                px !== null && corners[i]!.every((c, k) => Math.abs(px[k]! - c) <= 14)
                    ? 'as it should be'
                    : `${px}, not ${corners[i]}`,
            );
        }, { timeout: 15_000 })
        .toEqual(Array(4).fill('as it should be'));
}
