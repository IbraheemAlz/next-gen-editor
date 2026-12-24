/**
 * Issue #853 — what the picture tools work on: one state per engine, so the
 * tools take no props and can stand in any toolbar. The host owns the picture
 * selection and the crop mode on the page; it plugs them in with `attach`.
 *
 * A tool reads `picture()` and calls `change`: ONE `SET_IMAGE_FRAMING`, one
 * undo step, posted in the same task. Until the engine has answered,
 * `picture()` already says what was sent, so a second click on "Rotate right"
 * builds on the first and never on the picture as it was.
 */
import { batch, createRoot, createSignal, type Accessor } from 'solid-js';
import type {
    EngineHandle,
    Event,
    ImageWrapMode,
    PictureAddress,
    PictureOffset,
    PictureSize,
    ShapeLook,
} from '@nge/core';
import { sameFraming, type Framing } from './pictureModel';

/** The selected picture, as the tools see it. */
export interface ToolPicture extends PictureAddress {
    /** The same for the same picture, whatever else changed about it. */
    readonly key: string;
    /** It has a picture file: it can be cropped. A drawing, a chart and a
     *  horizontal line have none. */
    readonly hasFile: boolean;
    /** Issue #1099 — it can be turned and mirrored: a picture, a shape, a
     *  line, a group. */
    readonly canTurn: boolean;
    /** Issue #1237 — another file can take its place: a picture, or the frame
     *  of one that is only linked. */
    readonly canReplace: boolean;
    /** Issue #167 — a text box. */
    readonly textBox: boolean;
    /** Issue #1304 — how it is painted; `undefined` for what is not one shape
     *  or one text box: a picture, a chart, a group. */
    readonly look: ShapeLook | undefined;
    /** Issue #947 — a chart: its numbers can be told and changed. */
    readonly chart: boolean;
    /** Word's horizontal line: it has a size and nothing else. */
    readonly line: boolean;
    readonly floating: boolean;
    /** Issue #137 — it can leave the line of text where it stands. */
    readonly canFloat: boolean;
    /** How the text runs around a floating one. */
    readonly wrap: ImageWrapMode | undefined;
    readonly framing: Framing;
    /** The frame before it is turned. */
    readonly size: PictureSize;
    /** A floating picture's distance from what it is placed against, and the
     *  axes on which it is aligned to that instead. */
    readonly offset: { readonly h_emu: number; readonly v_emu: number };
    readonly alignedH: boolean;
    readonly alignedV: boolean;
}

/** What a tool changes; what it leaves out stays. */
export interface PictureChange {
    framing?: Framing;
    size?: PictureSize;
    /** A floating picture only; an axis left out keeps its place. */
    offset?: PictureOffset;
}

/** The host's half. */
export interface PictureHost {
    picture: Accessor<ToolPicture | undefined>;
    /** Asks the engine for the pictures again; resolves once `picture` says
     *  what it answered. */
    refresh(): Promise<void>;
    /** Crop mode on the page. */
    cropping: Accessor<boolean>;
    startCrop(): void;
    finishCrop(): void;
}

export interface PictureTools {
    /** The selected picture with everything sent for it so far. */
    picture: Accessor<ToolPicture | undefined>;
    /** Changes the selected picture's frame. Resolves with the engine's
     *  answer once `picture` says the same; nothing is sent when nothing would
     *  change. */
    change(next: PictureChange): Promise<Event | undefined>;
    cropping: Accessor<boolean>;
    startCrop(): void;
    /** Ends crop mode and sends what was cropped. */
    finishCrop(): void;
    attach(host: PictureHost): void;
}

/** What was sent and not answered yet. */
interface Sent {
    key: string;
    ticket: number;
    change: PictureChange;
}

const sameSize = (a: PictureSize, b: PictureSize): boolean =>
    a.width_emu === b.width_emu && a.height_emu === b.height_emu;

/** `next` without what `now` already is; `undefined` when nothing is left. */
function news(now: ToolPicture, next: PictureChange): PictureChange | undefined {
    const framing =
        next.framing && !sameFraming(next.framing, now.framing) ? next.framing : undefined;
    const size = next.size && !sameSize(next.size, now.size) ? next.size : undefined;
    const h = next.offset?.h_emu;
    const v = next.offset?.v_emu;
    /* An aligned axis is placed even where it already stands. */
    const placeH = h !== undefined && (now.alignedH || h !== now.offset.h_emu);
    const placeV = v !== undefined && (now.alignedV || v !== now.offset.v_emu);
    if (!framing && !size && !placeH && !placeV) return undefined;
    return {
        ...(framing ? { framing } : {}),
        ...(size ? { size } : {}),
        ...(placeH || placeV
            ? {
                  offset: {
                      ...(placeH ? { h_emu: h } : {}),
                      ...(placeV ? { v_emu: v } : {}),
                  },
              }
            : {}),
    };
}

/** `now` once `change` has happened to it. */
function changed(now: ToolPicture, change: PictureChange): ToolPicture {
    const { h_emu, v_emu } = change.offset ?? {};
    return {
        ...now,
        framing: change.framing ?? now.framing,
        size: change.size ?? now.size,
        offset: { h_emu: h_emu ?? now.offset.h_emu, v_emu: v_emu ?? now.offset.v_emu },
        alignedH: now.alignedH && h_emu === undefined,
        alignedV: now.alignedV && v_emu === undefined,
    };
}

function create(engine: EngineHandle): PictureTools {
    const [host, setHost] = createSignal<PictureHost | undefined>(undefined);
    const [sent, setSent] = createSignal<Sent | undefined>(undefined);
    let tickets = 0;

    const picture = (): ToolPicture | undefined => {
        const now = host()?.picture();
        const waiting = sent();
        return now && waiting?.key === now.key ? changed(now, waiting.change) : now;
    };

    return {
        picture,
        change: async (next) => {
            const now = picture();
            if (!now) return undefined;
            const change = news(now, next);
            if (!change) return undefined;
            const ticket = ++tickets;
            const before = sent();
            setSent({
                key: now.key,
                ticket,
                change:
                    before?.key === now.key
                        ? {
                              ...before.change,
                              ...change,
                              ...(before.change.offset || change.offset
                                  ? { offset: { ...before.change.offset, ...change.offset } }
                                  : {}),
                          }
                        : change,
            });
            try {
                const reply = await engine.dispatch({
                    type: 'SET_IMAGE_FRAMING',
                    path: now.path,
                    at: now.at,
                    framing: change.framing ?? now.framing,
                    ...(change.size ? { size: change.size } : {}),
                    ...(change.offset ? { offset: change.offset } : {}),
                    story: now.story ?? [],
                });
                /* A refusal changed nothing; the toast says why. */
                if (reply.type !== 'ERROR') await host()?.refresh();
                return reply;
            } catch (e) {
                console.error('setImageFraming failed', e);
                return undefined;
            } finally {
                if (sent()?.ticket === ticket) setSent(undefined);
            }
        },
        cropping: () => host()?.cropping() ?? false,
        startCrop: () => host()?.startCrop(),
        finishCrop: () => host()?.finishCrop(),
        attach: (next) =>
            batch(() => {
                setHost(next);
                setSent(undefined);
            }),
    };
}

const states = new WeakMap<object, PictureTools>();

export function pictureToolsFor(engine: EngineHandle): PictureTools {
    const existing = states.get(engine);
    if (existing) return existing;
    const state = createRoot(() => create(engine));
    states.set(engine, state);
    return state;
}
