/* Issue #853 — crop mode: which picture is being cropped and how far.
 *
 * Until it is finished a crop is the shell's alone: the handles move a window
 * over the picture and nothing is sent. The finish is ONE command, one undo
 * step, and none when the crop ends where it began.
 *
 * No DOM here (`picture-desk.ts` listens, `CropOverlay` draws); unit-tested. */
import { createEffect, createSignal, type Accessor } from 'solid-js';
import { DEGREE } from '@nge/ui/picture-model';
import type { PictureTools, ToolPicture } from '@nge/ui/picture-tools';
import { cropOf, cropResult, windowFrame, type Crop, type CropBox } from '../input/picture-crop';
import { offsetAfter, type FrameRect } from '../input/picture-frame';

/** Where a picture stands on the page (document CSS px, before it is turned),
 *  how far it is turned there (in turned text that is more than its own turn)
 *  and how much of the document a pixel is. */
export interface PicturePlace {
    frame: FrameRect;
    degrees: number;
    emuPerPx: number;
}

export interface CropSession {
    /** The picture as the crop began; `crop` is measured in its frame. */
    readonly picture: ToolPicture;
    readonly degrees: number;
    readonly crop: Accessor<Crop>;
    setCrop(crop: Crop): void;
    /** The frame the crop began with, in today's zoom. `undefined` when the
     *  picture is gone from the page. */
    readonly place: Accessor<PicturePlace | undefined>;
    /** The picture's file, once it is there. */
    readonly source: Accessor<string | undefined>;
    /** A handle is being dragged. */
    readonly dragging: Accessor<boolean>;
    setDragging(on: boolean): void;
    /** Finished; it stays in view until the page shows the picture cropped. */
    readonly closing: Accessor<boolean>;
}

export interface CropMode {
    session: Accessor<CropSession | undefined>;
    start(): void;
    finish(): void;
}

export interface CropDeps {
    tools: Pick<PictureTools, 'picture' | 'change'>;
    place(key: string): PicturePlace | undefined;
    /** A URL the picture's file can be shown from. */
    load(picture: ToolPicture): Promise<string | undefined>;
    release(url: string): void;
}

const sameBox = (a: CropBox, b: CropBox): boolean =>
    (['l', 't', 'r', 'b'] as const).every((side) => Math.abs(a[side] - b[side]) < 1e-9);

export function createCropMode(deps: CropDeps): CropMode {
    const [session, setSession] = createSignal<CropSession | undefined>(undefined);
    let end: (() => void) | undefined;
    let close: (() => void) | undefined;

    const start = (): void => {
        const picture = deps.tools.picture();
        if (!picture?.hasFile) return;
        const running = session();
        if (running && !running.closing()) return;
        end?.();

        const { key } = picture;
        const from = cropOf(picture.framing);
        const [crop, setCrop] = createSignal(from);
        const [source, setSource] = createSignal<string | undefined>(undefined);
        const [dragging, setDragging] = createSignal(false);
        /* The page's picture gets its new frame while the reply is under way:
           from the finish on, the crop is measured in the old one. */
        const [last, setLast] = createSignal<PicturePlace | undefined>(undefined);
        const [closing, setClosing] = createSignal(false);
        const place = (): PicturePlace | undefined => (closing() ? last() : deps.place(key));
        const mine: CropSession = {
            picture,
            degrees: deps.place(key)?.degrees ?? picture.framing.rotation / DEGREE,
            crop,
            setCrop,
            place,
            source,
            dragging,
            setDragging,
            closing,
        };

        let over = false;
        end = () => {
            if (over) return;
            over = true;
            const url = source();
            if (url !== undefined) deps.release(url);
            if (session() === mine) setSession(undefined);
        };
        const finished = end;
        close = () => {
            const at = place();
            const done = crop();
            setLast(at);
            setClosing(true);
            if (!at || (sameBox(done.window, from.window) && sameBox(done.picture, from.picture))) {
                finished();
                return;
            }
            const now = windowFrame(at.frame, mine.degrees, done.window);
            const offset = picture.floating
                ? offsetAfter(picture, at.emuPerPx, at.frame, now)
                : undefined;
            void deps.tools
                .change({
                    ...cropResult(done, picture.framing, picture.size),
                    ...(offset ? { offset } : {}),
                })
                .finally(finished);
        };

        setSession(mine);
        void deps
            .load(picture)
            .then((url) => {
                if (url === undefined) return;
                if (over) deps.release(url);
                else setSource(url);
            })
            .catch((e: unknown) => console.error('cropped picture not loaded', e));
    };

    /* Another picture was selected, or none: there is nothing to crop. */
    createEffect(() => {
        const s = session();
        if (s && !s.closing() && deps.tools.picture()?.key !== s.picture.key) end?.();
    });

    return {
        session,
        start,
        finish: () => {
            const s = session();
            if (s && !s.closing()) close?.();
        },
    };
}
