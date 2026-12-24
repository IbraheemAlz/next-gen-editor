/* Issue #853 — a crop under way: the whole picture, dimmed where it will be
 * cut away, and Word's black handles around the part that stays.
 *
 * The page keeps painting the picture as the document has it, so this layer
 * lays paper over that as soon as it can show the picture itself.
 * Everything lies in the frame the crop began with, turned as the picture is:
 * positions are fractions of it (`input/picture-crop.ts`), so a zoom moves
 * nothing out of place. */
import { For, Show, createMemo, createSignal } from 'solid-js';
import {
    CROP_HANDLES,
    around,
    cropLimits,
    dragWindow,
    movePicture,
    percentOf,
    type Crop,
    type CropBox,
} from '../input/picture-crop';
import { alongFrame, handleCursor, type FrameRect } from '../input/picture-frame';
import type { EngineStore } from '../state/engine-store';
import type { CropMode, CropSession } from '../state/picture-crop-mode';
import { boxStyle, onPage } from './overlay-box';

/** What is outside `window`, as a CSS clip of `picture`. */
const clipTo = (window: CropBox, picture: CropBox): string => {
    const [w, h] = [picture.r - picture.l, picture.b - picture.t];
    const cut = (d: number, of: number): string => `${(d / of) * 100}%`;
    return `inset(${cut(window.t - picture.t, h)} ${cut(picture.r - window.r, w)} ${cut(
        picture.b - window.b,
        h,
    )} ${cut(window.l - picture.l, w)})`;
};

export function CropOverlay(props: { mode: CropMode; store: EngineStore; pageIdx: number }) {
    const frame = (): FrameRect | undefined => props.mode.session()?.place()?.frame;
    const here = createMemo((): CropSession | undefined => {
        const f = frame();
        return f && onPage(props.store, props.pageIdx, f) ? props.mode.session() : undefined;
    });
    return (
        <Show when={here()} keyed>
            {(session) => (
                <Show when={frame()}>
                    {(f) => (
                        <CropLayer
                            session={session}
                            frame={{ ...f(), y: f().y - props.store.pageTopCss(props.pageIdx) }}
                        />
                    )}
                </Show>
            )}
        </Show>
    );
}

function CropLayer(props: { session: CropSession; frame: FrameRect }) {
    /* The file is there but not drawn yet, or cannot be drawn: the page's own
       picture stays in view. */
    const [drawn, setDrawn] = createSignal(false);
    const crop = (): Crop => props.session.crop();
    const mirror = (): string | undefined => {
        const { flip_h, flip_v } = props.session.picture.framing;
        return flip_h || flip_v ? `scale(${flip_h ? -1 : 1}, ${flip_v ? -1 : 1})` : undefined;
    };

    const drag = (e: PointerEvent, step: (dx: number, dy: number, both: boolean) => Crop): void => {
        if (e.button !== 0) return;
        e.preventDefault();
        const s = props.session;
        const { w, h } = props.frame;
        const target = e.currentTarget as HTMLElement;
        try {
            target.setPointerCapture(e.pointerId);
        } catch {
            /* non-fatal — the window listeners below still fire */
        }
        const onMove = (ev: PointerEvent): void => {
            /* Escape ends a crop in the middle of a drag, too. */
            if (s.closing()) return;
            const d = alongFrame(ev.clientX - e.clientX, ev.clientY - e.clientY, s.degrees);
            s.setDragging(true);
            s.setCrop(step(d.dx / w, d.dy / h, ev.ctrlKey || ev.metaKey));
        };
        const onEnd = (): void => {
            window.removeEventListener('pointermove', onMove);
            window.removeEventListener('pointerup', onEnd);
            window.removeEventListener('pointercancel', onEnd);
            s.setDragging(false);
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onEnd);
        window.addEventListener('pointercancel', onEnd);
    };
    const limits = () => cropLimits(props.frame, props.session.picture.size);

    return (
        <div
            class="image-crop"
            data-closing={props.session.closing() ? 'true' : undefined}
            style={{
                ...boxStyle(props.frame),
                transform:
                    props.session.degrees === 0 ? undefined : `rotate(${props.session.degrees}deg)`,
            }}
        >
            <Show when={drawn()}>
                <div class="image-crop__paper" />
            </Show>
            <div
                class="image-crop__picture"
                style={{
                    ...percentOf(crop().picture),
                    'clip-path': props.session.closing()
                        ? clipTo(crop().window, crop().picture)
                        : undefined,
                }}
            >
                <Show when={props.session.source()}>
                    {(src) => (
                        <img
                            src={src()}
                            alt=""
                            draggable={false}
                            style={{
                                transform: mirror(),
                                visibility: drawn() ? 'visible' : 'hidden',
                            }}
                            onLoad={() => setDrawn(true)}
                        />
                    )}
                </Show>
                <div
                    class="image-crop__shade"
                    style={percentOf(crop().window, crop().picture)}
                />
            </div>
            <Show when={!props.session.closing()}>
                <div
                    class="image-crop__surface"
                    style={percentOf(around(crop()))}
                    onPointerDown={(e) => {
                        const from = crop();
                        const l = limits();
                        drag(e, (dx, dy) => movePicture(from, dx, dy, l));
                    }}
                />
                <div class="image-crop__window" style={percentOf(crop().window)}>
                    <For each={CROP_HANDLES}>
                        {(handle) => {
                            const [fx, fy] = [(handle.x + 1) / 2, (handle.y + 1) / 2];
                            return (
                                <div
                                    class={`image-crop__handle image-crop__handle--${handle.id}`}
                                    style={{
                                        left: `${fx * 100}%`,
                                        top: `${fy * 100}%`,
                                        cursor: handleCursor(fx, fy, props.session.degrees),
                                    }}
                                    onPointerDown={(e) => {
                                        const from = crop();
                                        const l = limits();
                                        drag(e, (dx, dy, both) =>
                                            dragWindow(from, handle, dx, dy, both, l),
                                        );
                                    }}
                                />
                            );
                        }}
                    </For>
                </div>
            </Show>
        </div>
    );
}
