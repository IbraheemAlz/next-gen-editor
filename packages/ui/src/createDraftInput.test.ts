/* Issue #838 — the rules of a box the user types in while the engine answers. */
import { describe, expect, it } from 'vitest';
import { createDraftInput } from './createDraftInput';

/** An `apply` whose commands settle when the test says so, in any order. */
function deferred() {
    const calls: Array<{ raw: string; ok: () => void; fail: (e: Error) => void }> = [];
    const apply = (raw: string) =>
        new Promise<void>((ok, fail) => {
            calls.push({ raw, ok, fail });
        });
    return { apply, calls };
}
const turn = () => new Promise<void>((r) => setTimeout(r, 0));

describe('createDraftInput', () => {
    it('is the engine\'s box until the first keystroke, then the user\'s', () => {
        const d = createDraftInput(() => {});
        expect(d.editing()).toBe(false);
        d.typed();
        expect(d.editing()).toBe(true);
    });

    it('stays the user\'s until the committed command has settled', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        d.typed();
        void d.commit('28');
        d.left();
        await turn();
        expect(calls.map((c) => c.raw)).toEqual(['28']);
        expect(d.editing(), 'the old size must not flash back').toBe(true);
        calls[0]!.ok();
        await turn();
        expect(d.editing()).toBe(false);
    });

    it('commits an unchanged text too (#609)', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        void d.commit('8');
        calls[0]!.ok();
        await turn();
        expect(calls).toHaveLength(1);
        expect(d.editing()).toBe(false);
    });

    it('keeps what is typed while an earlier commit is still on its way', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        d.typed();
        void d.commit('25');
        d.typed();
        calls[0]!.ok();
        await turn();
        expect(d.editing(), 'the newer text is not overwritten').toBe(true);
        void d.commit('26');
        calls[1]!.ok();
        await turn();
        expect(d.editing()).toBe(false);
    });

    it('does not keep a text that was typed on and then left uncommitted', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        d.typed();
        void d.commit('25');
        d.typed();
        d.left();
        expect(d.editing(), 'the commit is still on its way').toBe(true);
        calls[0]!.ok();
        await turn();
        expect(d.editing()).toBe(false);
    });

    it('a first commit settling does not uncover the box before the second', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        d.typed();
        void d.commit('25');
        d.typed();
        void d.commit('26');
        d.left();
        calls[0]!.ok();
        await turn();
        expect(d.editing(), '26 is still on its way').toBe(true);
        calls[1]!.ok();
        await turn();
        expect(d.editing()).toBe(false);
    });

    it('forgets uncommitted text when the focus leaves, and on Escape', () => {
        const d = createDraftInput(() => {});
        d.typed();
        d.left();
        expect(d.editing()).toBe(false);
        d.typed();
        d.drop();
        expect(d.editing()).toBe(false);
    });

    it('gives the box back when the command fails', async () => {
        const { apply, calls } = deferred();
        const d = createDraftInput(apply);
        d.typed();
        const done = d.commit('28');
        calls[0]!.fail(new Error('refused'));
        await expect(done).rejects.toThrow('refused');
        expect(d.editing()).toBe(false);
    });
});
