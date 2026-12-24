/* Issue #1272 - a host without our shell: `EditorSurface` and nothing else, as
 * somebody who embeds `@nge/core` uses it. `/?test=editor-surface` shows it for
 * `e2e/editor-surface.spec.ts`; the program itself has a canvas of its own
 * (`EditorCanvas`), so nothing else runs this component. */
import { createSignal, Show } from 'solid-js';
import { render } from 'solid-js/web';
import {
    createFontRegistry,
    EditorSurface,
    EngineProvider,
    SCREEN_DPI_SCALE,
} from '@nge/core';
import { installDevHook } from '../dev-hooks';
import { EngineClient } from '../engine/engine-client';

function Host() {
    const client = new EngineClient('editor-surface', () => undefined);
    const fonts = createFontRegistry(client);
    installDevHook('__engineClient', client);
    installDevHook('__dispatch', (cmd) => client.dispatch(cmd));
    installDevHook('__fontRegistry', fonts);
    const [retry, setRetry] = createSignal<() => void>();
    const pixels = () => window.devicePixelRatio * SCREEN_DPI_SCALE;

    const started = async (recovered: boolean): Promise<void> => {
        setRetry(undefined);
        fonts.reset();
        await fonts.loadDefaults();
        await fonts.applyScriptDefaults();
        await client.dispatch(
            recovered && client.lastRecovery?.layoutRestored
                ? { type: 'SET_DEVICE_SCALE', scale: pixels() }
                : {
                      type: 'RENDER_PAGE',
                      text: 'A page of its own.',
                      font_id: fonts.seedFace() ?? '',
                      base_direction: 'LTR',
                      px_size: 24,
                      line_height: 36,
                      align: 'START',
                      device_pixel_ratio: pixels(),
                  },
        );
        window.__paintIdle = true;
    };

    return (
        <EngineProvider client={client}>
            <EditorSurface
                width={794}
                height={1123}
                onStarted={(recovered) => void started(recovered).catch(console.error)}
                onStartFailed={(_, again) => setRetry(() => again)}
            />
            <Show when={retry()}>
                {(again) => <button onClick={() => again()()}>Start the editor again</button>}
            </Show>
        </EngineProvider>
    );
}

export function runSurfaceHost(): void {
    render(() => <Host />, document.getElementById('root')!);
}
