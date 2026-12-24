import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { attachUnloadGuard, type UnloadGuardClient } from './unload-guard';

/* Issues #388, #1370, #1436 - whether the browser asks before the page goes. */

beforeEach(() => vi.stubGlobal('window', new EventTarget()));
afterEach(() => vi.unstubAllGlobals());

/** Whether the browser asks when the page of `client` is closed. */
function asks(client: UnloadGuardClient, enabled = true): boolean {
    const detach = attachUnloadGuard(client, { enabled });
    /* In a browser the answer can be written, in Node it cannot. */
    const closing = Object.defineProperty(
        new Event('beforeunload', { cancelable: true }),
        'returnValue',
        { writable: true },
    );
    window.dispatchEvent(closing);
    detach();
    return closing.defaultPrevented;
}

it('asks when something would be lost, and only then', () => {
    expect(asks({ hasUnsavedChanges: false })).toBe(false);
    expect(asks({ hasUnsavedChanges: true })).toBe(true);
    expect(asks({ hasUnsavedChanges: false, changesUnderWay: true })).toBe(true);
    expect(asks({ hasUnsavedChanges: true }, false), 'the host saves by itself').toBe(false);
});

it('asks about what was typed for a file that is still being read', () => {
    const client = { hasUnsavedChanges: false, typedForNext: () => 0 };
    expect(asks(client)).toBe(false);
    expect(asks({ ...client, typedForNext: () => 3 })).toBe(true);
});
