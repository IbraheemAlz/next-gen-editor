import { createRoot, createSignal } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, EngineHandle, Event } from '@nge/core';
import { UNFRAMED, turnedBy } from './pictureModel';
import { pictureToolsFor, type PictureTools, type ToolPicture } from './pictureToolsState';

/* Issue #853 — the picture tools against an engine that answers when the test
 * says so. */

const PICTURE: ToolPicture = {
    key: 'a',
    path: { steps: [{ kind: 'BLOCK', idx: 2 }] },
    at: 3,
    hasFile: true,
    canTurn: true,
    canReplace: true,
    textBox: false,
    look: undefined,
    chart: false,
    line: false,
    floating: true,
    canFloat: true,
    wrap: 'square',
    framing: UNFRAMED,
    size: { width_emu: 1_000, height_emu: 500 },
    offset: { h_emu: 10, v_emu: 20 },
    alignedH: true,
    alignedV: false,
};

describe('pictureToolsFor', () => {
    let sent: { cmd: Command; answer(evt: Partial<Event>): Promise<void> }[];
    let tools: PictureTools;
    let setPicture: (p: ToolPicture | undefined) => void;
    let refreshes: number;
    let dispose: () => void;

    beforeEach(() => {
        sent = [];
        refreshes = 0;
        const engine = {
            dispatch: (cmd: Command) =>
                new Promise<Event>((resolve) => {
                    sent.push({
                        cmd,
                        answer: async (evt) => {
                            resolve(evt as Event);
                            await Promise.resolve();
                            await Promise.resolve();
                            await Promise.resolve();
                        },
                    });
                }),
        } as unknown as EngineHandle;
        createRoot((d) => {
            dispose = d;
            const [picture, set] = createSignal<ToolPicture | undefined>(PICTURE);
            setPicture = set;
            tools = pictureToolsFor(engine);
            tools.attach({
                picture,
                refresh: async () => {
                    refreshes += 1;
                },
                cropping: () => false,
                startCrop: () => undefined,
                finishCrop: () => undefined,
            });
        });
        expect(pictureToolsFor(engine)).toBe(tools);
    });
    afterEach(() => dispose());

    it('sends one command for a change and none for no change', async () => {
        await tools.change({ framing: { ...UNFRAMED }, size: { ...PICTURE.size } });
        expect(sent).toHaveLength(0);
        void tools.change({ framing: turnedBy(UNFRAMED, 90), offset: { v_emu: 5 } });
        expect(sent.map((s) => s.cmd)).toEqual([
            {
                type: 'SET_IMAGE_FRAMING',
                path: PICTURE.path,
                at: 3,
                framing: turnedBy(UNFRAMED, 90),
                offset: { v_emu: 5 },
                story: [],
            },
        ]);
    });

    it('builds on what was sent before the engine has answered', async () => {
        const turn = (): void => {
            void tools.change({ framing: turnedBy(tools.picture()!.framing, 90) });
        };
        turn();
        turn();
        void tools.change({ size: { width_emu: 2_000, height_emu: 1_000 } });
        const rotations = sent.map((s) => s.cmd.type === 'SET_IMAGE_FRAMING' && s.cmd.framing);
        expect(rotations).toEqual([
            turnedBy(UNFRAMED, 90),
            turnedBy(UNFRAMED, 180),
            turnedBy(UNFRAMED, 180),
        ]);
        /* The first answers and the picture says so: still the newest wins. */
        setPicture({ ...PICTURE, framing: turnedBy(UNFRAMED, 90) });
        await sent[0]!.answer({ type: 'SELECTION_CHANGED' });
        expect(refreshes).toBe(1);
        expect(tools.picture()!.framing).toEqual(turnedBy(UNFRAMED, 180));
        expect(tools.picture()!.size.width_emu).toBe(2_000);
        await sent[1]!.answer({ type: 'SELECTION_CHANGED' });
        await sent[2]!.answer({ type: 'SELECTION_CHANGED' });
        /* Now the engine has the last word. */
        expect(tools.picture()!.framing).toEqual(turnedBy(UNFRAMED, 90));
    });

    it('places an aligned axis even where it stands, and only that one', () => {
        void tools.change({ offset: { h_emu: 10, v_emu: 20 } });
        const cmd = sent[0]!.cmd;
        expect(cmd.type === 'SET_IMAGE_FRAMING' && cmd.offset).toEqual({ h_emu: 10 });
        expect(tools.picture()).toMatchObject({ alignedH: false, alignedV: false });
        /* The next one finds it placed. */
        void tools.change({ offset: { h_emu: 10 } });
        expect(sent).toHaveLength(1);
    });

    it('forgets what the engine refused, or never answered', async () => {
        void tools.change({ framing: turnedBy(UNFRAMED, 90) });
        await sent[0]!.answer({ type: 'ERROR' });
        expect(refreshes).toBe(0);
        expect(tools.picture()!.framing).toEqual(UNFRAMED);

        const log = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const engine = {
            dispatch: () => Promise.reject(new Error('worker gone')),
        } as unknown as EngineHandle;
        const other = pictureToolsFor(engine);
        other.attach({
            picture: () => PICTURE,
            refresh: async () => undefined,
            cropping: () => false,
            startCrop: () => undefined,
            finishCrop: () => undefined,
        });
        await other.change({ framing: turnedBy(UNFRAMED, 90) });
        expect(other.picture()!.framing).toEqual(UNFRAMED);
        expect(log).toHaveBeenCalledOnce();
    });

    it('says nothing about another picture', () => {
        void tools.change({ framing: turnedBy(UNFRAMED, 90) });
        setPicture({ ...PICTURE, key: 'b' });
        expect(tools.picture()!.framing).toEqual(UNFRAMED);
        setPicture(undefined);
        expect(tools.picture()).toBeUndefined();
        void tools.change({ framing: turnedBy(UNFRAMED, 90) });
        expect(sent).toHaveLength(1);
    });
});
