/**
 * Issues #848 / #863 — a key or a button asks for something another component
 * owns: a dialog is mounted once and has several doors, the clipboard belongs
 * to the host's hidden input. The one asks here, the mounted owner answers. A
 * request nobody handles (no such component, or its control is disabled) does
 * nothing.
 */
import type { EngineHandle } from './EngineProvider';

export type UiRequest =
    | 'font-dialog'
    | 'paragraph-dialog'
    | 'formatting-marks'
    | 'new-comment'
    /* The card of the link at the caret (issue #891). */
    | 'link-card'
    | 'page-setup'
    | 'caption'
    | 'cross-reference'
    | 'table-of-figures'
    | 'bookmark'
    | 'restrict-editing'
    /* Answered by the host's text input. */
    | 'cut'
    | 'copy'
    | 'paste'
    | 'paste-text';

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
