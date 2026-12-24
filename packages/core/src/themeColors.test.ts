/* Issue #938 - the theme's colours are asked for once per document. */
import { describe, expect, it } from 'vitest';
import type { EngineHandle } from './EngineProvider';
import { themeColorsOf } from './themeColors';
import type { Command, Event, ThemeSwatch } from './types';

function engine() {
    const posted: string[] = [];
    const listeners: ((e: Event) => void)[] = [];
    const up = { yes: true };
    const handle = {
        dispatch: (cmd: Command) => {
            posted.push(cmd.type);
            if (!up.yes) return Promise.reject(new Error('the engine is not there yet'));
            return Promise.resolve({ type: 'PONG' } as unknown as Event);
        },
        subscribe: (listener: (e: Event) => void) => {
            listeners.push(listener);
            return () => {};
        },
    } as unknown as EngineHandle;
    const say = (evt: unknown) => listeners.forEach((l) => l(evt as Event));
    return { handle, posted, say, up };
}

const swatch = (r: number): ThemeSwatch => ({
    theme: { slot: 'Accent1', shade: 0 },
    color: { r, g: 0, b: 0, a: 255 },
});

describe('themeColorsOf', () => {
    it('asks once, whoever shows them', () => {
        const { handle, posted, say } = engine();
        const first = themeColorsOf(handle);
        expect(themeColorsOf(handle)).toBe(first);
        expect(posted).toEqual(['GET_THEME_COLORS']);
        expect(first()).toEqual([]);
        say({ type: 'THEME_COLORS', swatches: [swatch(1)] });
        expect(first()).toEqual([swatch(1)]);
    });

    it('another document is asked for its own, the old ones stay until then', () => {
        const { handle, posted, say } = engine();
        const colors = themeColorsOf(handle);
        say({ type: 'THEME_COLORS', swatches: [swatch(1)] });
        say({ type: 'SELECTION_CHANGED' });
        expect(posted).toHaveLength(1);
        say({ type: 'DOCUMENT_LOADED' });
        expect(posted).toHaveLength(2);
        expect(colors()).toEqual([swatch(1)]);
        say({ type: 'THEME_COLORS', swatches: [swatch(2)] });
        expect(colors()).toEqual([swatch(2)]);
        say({ type: 'DOCUMENT_CLOSED' });
        say({ type: 'RECOVERED' });
        expect(posted).toHaveLength(4);
    });

    it('an ask the engine was not there for is made again at its first word', async () => {
        const { handle, posted, say, up } = engine();
        up.yes = false;
        const colors = themeColorsOf(handle);
        await Promise.resolve();
        expect(posted).toHaveLength(1);
        up.yes = true;
        say({ type: 'PAINTED' });
        expect(posted).toHaveLength(2);
        say({ type: 'THEME_COLORS', swatches: [swatch(1)] });
        expect(colors()).toEqual([swatch(1)]);
        await Promise.resolve();
        say({ type: 'PAINTED' });
        expect(posted).toHaveLength(2);
    });
});
