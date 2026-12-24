import { createRoot, createSignal } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEGREE, UNFRAMED, type Framing } from '@nge/ui/picture-model';
import type { PictureChange, ToolPicture } from '@nge/ui/picture-tools';
import { CROP_HANDLES, dragWindow, type CropLimits } from '../input/picture-crop';
import { createCropMode, type CropMode, type PicturePlace } from './picture-crop-mode';

/* Issue #853 — a 200 x 100 px picture of 2 x 1 in at (100, 50). */
const LIMITS: CropLimits = { minX: 0.05, minY: 0.05, maxX: 10, maxY: 10 };

const picture = (part: Partial<ToolPicture> = {}, framing: Partial<Framing> = {}): ToolPicture => ({
    key: 'a',
    path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    at: 0,
    hasFile: true,
    canTurn: true,
    canReplace: true,
    textBox: false,
    look: undefined,
    chart: false,
    line: false,
    floating: false,
    canFloat: true,
    wrap: undefined,
    framing: { ...UNFRAMED, ...framing },
    size: { width_emu: 1_828_800, height_emu: 914_400 },
    offset: { h_emu: 1_000, v_emu: 2_000 },
    alignedH: false,
    alignedV: false,
    ...part,
});

describe('createCropMode', () => {
    let mode: CropMode;
    let sent: { change: PictureChange; answer(): Promise<void> }[];
    let released: string[];
    let loaded: (url: string | undefined) => Promise<void>;
    let select: (p: ToolPicture | undefined) => void;
    let put: (p: PicturePlace) => void;
    let dispose: () => void;

    beforeEach(() => {
        sent = [];
        released = [];
        createRoot((d) => {
            dispose = d;
            const [selected, setSelected] = createSignal<ToolPicture | undefined>(picture());
            const [place, setPlace] = createSignal<PicturePlace>({
                frame: { x: 100, y: 50, w: 200, h: 100 },
                degrees: 0,
                emuPerPx: 9_144,
            });
            select = setSelected;
            put = setPlace;
            mode = createCropMode({
                tools: {
                    picture: selected,
                    change: (change) =>
                        new Promise((resolve) => {
                            sent.push({
                                change,
                                answer: async () => {
                                    resolve(undefined);
                                    await new Promise((r) => setTimeout(r, 0));
                                },
                            });
                        }),
                },
                place: () => place(),
                load: () =>
                    new Promise((resolve) => {
                        loaded = async (url) => {
                            resolve(url);
                            await new Promise((r) => setTimeout(r, 0));
                        };
                    }),
                release: (url) => released.push(url),
            });
        });
    });
    afterEach(() => dispose());

    const drag = (id: string, dx: number, dy: number): void => {
        const s = mode.session()!;
        const handle = CROP_HANDLES.find((h) => h.id === id)!;
        s.setCrop(dragWindow(s.crop(), handle, dx, dy, false, LIMITS));
    };

    it('sends everything that was dragged as one change, and goes when it is answered', async () => {
        mode.start();
        await loaded('blob:1');
        expect(mode.session()!.source()).toBe('blob:1');
        drag('w', 0.25, 0);
        drag('s', 0, -0.2);
        mode.finish();
        mode.finish();
        expect(sent.map((s) => s.change)).toEqual([
            {
                framing: { ...UNFRAMED, crop_left: 25_000, crop_bottom: 20_000 },
                size: { width_emu: 1_371_600, height_emu: 731_520 },
            },
        ]);
        /* The page moves on; what is shown of the crop does not. */
        put({ frame: { x: 0, y: 0, w: 1, h: 1 }, degrees: 0, emuPerPx: 1 });
        expect(mode.session()!.closing()).toBe(true);
        expect(mode.session()!.place()!.frame).toEqual({ x: 100, y: 50, w: 200, h: 100 });
        await sent[0]!.answer();
        expect(mode.session()).toBeUndefined();
        expect(released).toEqual(['blob:1']);
    });

    it('leaves a floating picture where it stands on the page', () => {
        select(picture({ floating: true, wrap: 'square' }));
        mode.start();
        drag('w', 0.25, 0);
        mode.finish();
        /* 50 px to the right. */
        expect(sent[0]!.change.offset).toEqual({ h_emu: 458_200 });
        dispose();
    });

    it('keeps an alignment', () => {
        select(picture({ floating: true, wrap: 'square', alignedH: true }));
        mode.start();
        drag('nw', 0.25, 0.1);
        mode.finish();
        expect(sent[0]!.change.offset).toEqual({ v_emu: 93_440 });
    });

    it('sends nothing for a crop that ends where it began', () => {
        mode.start();
        drag('w', 0.25, 0);
        drag('w', -0.25, 0);
        mode.finish();
        /* Nothing of this one is left, so its numbers do not say where it
           stands: no reason to change them. */
        select(picture({}, { crop_left: 100_000 }));
        mode.start();
        expect(mode.session()).toBeDefined();
        mode.finish();
        expect(sent).toEqual([]);
        expect(mode.session()).toBeUndefined();
    });

    it('is over without a change once another picture is selected', async () => {
        mode.start();
        drag('w', 0.25, 0);
        select(picture({ key: 'b' }));
        expect(mode.session()).toBeUndefined();
        expect(sent).toEqual([]);
        await loaded('blob:late');
        expect(released).toEqual(['blob:late']);
    });

    it('stays on the picture while the zoom changes', () => {
        mode.start();
        drag('w', 0.5, 0);
        put({ frame: { x: 200, y: 100, w: 400, h: 200 }, degrees: 0, emuPerPx: 4_572 });
        expect(mode.session()!.place()!.frame.w).toBe(400);
        mode.finish();
        expect(sent[0]!.change.size).toEqual({ width_emu: 914_400, height_emu: 914_400 });
    });

    it('lies on the picture as it is seen, which turned text turns as well', () => {
        put({ frame: { x: 100, y: 50, w: 200, h: 100 }, degrees: 300, emuPerPx: 9_144 });
        select(picture({}, { rotation: 30 * DEGREE }));
        mode.start();
        expect(mode.session()!.degrees).toBe(300);
        drag('e', -0.5, 0);
        mode.finish();
        expect(sent[0]!.change.framing).toMatchObject({ rotation: 30 * DEGREE, crop_right: 50_000 });
    });

    it('crops only what has a picture file', () => {
        select(picture({ hasFile: false }));
        mode.start();
        expect(mode.session()).toBeUndefined();
    });

    it('says when the file could not be had, and goes on', async () => {
        const log = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        mode.start();
        await loaded(undefined);
        expect(mode.session()!.source()).toBeUndefined();
        drag('e', -0.5, 0);
        mode.finish();
        expect(sent).toHaveLength(1);
        log.mockRestore();
    });
});
