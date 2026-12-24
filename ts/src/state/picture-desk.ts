/* Issue #853 — the page's half of the picture tools (`@nge/ui`
 * `pictureToolsFor`): which picture they work on, and when a crop ends.
 *
 * Word's ways to finish a crop are Escape and a click outside the picture.
 * Enter finishes it too, and so does any other key or tool, which then does
 * what it always does: a crop is never left behind half done. */
import { createMemo, onCleanup } from 'solid-js';
import { pictureToolsFor, type ToolPicture } from '@nge/ui/picture-tools';
import type { EngineClient } from '../engine/engine-client';
import { sameImageAddr, type EngineStore, type ImageRectCss } from './engine-store';
import { createCropMode, type CropMode } from './picture-crop-mode';

/** The same for the same picture, whatever changed about it. */
export const pictureKey = (im: ImageRectCss): string =>
    JSON.stringify([im.storyArea, im.storyRid, im.story, im.path, im.at]);

export const emuPerPx = (im: ImageRectCss): number => im.widthEmu / Math.max(1, im.rect.w);

const asToolPicture = (im: ImageRectCss): ToolPicture => {
    const per = emuPerPx(im);
    return {
        key: pictureKey(im),
        path: im.path,
        at: im.at,
        story: im.story,
        hasFile: im.mediaKey !== '',
        canTurn: im.canTurn,
        canReplace: im.canReplace,
        textBox: im.textBox,
        look: im.look,
        chart: im.chart,
        line: im.line,
        floating: im.floating,
        canFloat: im.canFloat,
        wrap: im.wrap,
        framing: im.framing,
        size: { width_emu: im.widthEmu, height_emu: im.heightEmu },
        offset: {
            h_emu: Math.round((im.rect.x - im.frameX) * per),
            v_emu: Math.round((im.rect.y - im.frameY) * per),
        },
        alignedH: im.alignedH,
        alignedV: im.alignedV,
    };
};

/** Keys that are only on the way to a chord. */
const MODIFIERS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock']);

/** The handles on the page, and the button that switches them off itself. */
const CROP = '.image-crop';
const CROP_BUTTON = '[data-nge-crop]';

/** A press on the page's scroll bar: the user looks at another part of the
 *  picture. */
const onScrollBar = (t: Element, e: PointerEvent): boolean => {
    if (!t.matches('.editor-viewport')) return false;
    const r = t.getBoundingClientRect();
    return (
        e.clientX >= r.left + t.clientLeft + t.clientWidth ||
        e.clientY >= r.top + t.clientTop + t.clientHeight
    );
};

/** Plugs the page into the tools. Call it before anything else listens on
 *  `window`: a shortcut that is taken there (Ctrl+S) must find the crop
 *  finished. */
export function createPictureDesk(store: EngineStore, client: EngineClient): CropMode {
    const tools = pictureToolsFor(client);
    const picture = createMemo(() => {
        const sel = store.selectedImage();
        const im = sel && store.imageRects().find((r) => sameImageAddr(r, sel));
        return im ? asToolPicture(im) : undefined;
    });

    const crop = createCropMode({
        tools,
        place: (key) => {
            const im = store.imageRects().find((r) => pictureKey(r) === key);
            return im && { frame: im.rect, degrees: im.rotationDeg, emuPerPx: emuPerPx(im) };
        },
        load: async (p) => {
            const evt = await client.dispatch({
                type: 'GET_PICTURE_DETAILS',
                path: p.path,
                at: p.at,
                data: true,
                story: p.story ?? [],
            });
            const file = evt.type === 'PICTURE_DETAILS' ? evt.details?.data : undefined;
            if (!file) return undefined;
            return URL.createObjectURL(new Blob([file.bytes as BlobPart], { type: file.mime }));
        },
        release: (url) => URL.revokeObjectURL(url),
    });
    const cropping = (): boolean => crop.session()?.closing() === false;

    tools.attach({
        picture,
        refresh: store.refreshImageRects,
        cropping,
        startCrop: crop.start,
        finishCrop: crop.finish,
    });

    const onPointerDown = (e: PointerEvent): void => {
        if (!cropping() || !(e.target instanceof Element)) return;
        if (e.target.closest(`${CROP}, ${CROP_BUTTON}`) || onScrollBar(e.target, e)) return;
        crop.finish();
    };
    const onKeyDown = (e: KeyboardEvent): void => {
        if (!cropping() || e.isComposing || MODIFIERS.has(e.key)) return;
        const ends = e.key === 'Escape' || e.key === 'Enter';
        /* Enter and Space press the button that has the focus. */
        const onButton = e.target instanceof Element && e.target.closest(CROP_BUTTON);
        if (e.key !== 'Escape' && onButton) return;
        crop.finish();
        if (ends) {
            e.preventDefault();
            e.stopImmediatePropagation();
        }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    onCleanup(() => {
        window.removeEventListener('pointerdown', onPointerDown, true);
        window.removeEventListener('keydown', onKeyDown, true);
    });

    return crop;
}
