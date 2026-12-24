/**
 * Issue #848 — a key that opens a dialog, or (`link-card`, issue #891) shows
 * the card of the link at the caret. What opens belongs to a toolbar
 * component (`@nge/ui`), the key to the host's hidden input: the host asks
 * here, the mounted component answers. A request nobody handles (no such
 * component, or its control is disabled) does nothing.
 */
import type { EngineHandle } from './EngineProvider';

export type UiRequest = 'font-dialog' | 'link-card';

const handlers = new WeakMap<EngineHandle, Map<UiRequest, () => void>>();

/** Answer `request` until the returned function is called. The latest
 *  handler wins. */
export function onUiRequest(
    engine: EngineHandle,
    request: UiRequest,
    handler: () => void,
): () => void {
    const own = handlers.get(engine) ?? new Map<UiRequest, () => void>();
    handlers.set(engine, own);
    own.set(request, handler);
    return () => {
        if (own.get(request) === handler) own.delete(request);
    };
}

export function requestUi(engine: EngineHandle, request: UiRequest): void {
    handlers.get(engine)?.get(request)?.();
}
