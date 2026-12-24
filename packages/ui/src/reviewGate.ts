/**
 * untrackedReason — why a control is closed while Track Changes is on: its
 * change is one the engine cannot record yet (a section's page borders or
 * line numbers, issue #865), so the engine refuses it (`CannotTrackChange`)
 * rather than let an edit slip past the reviewer. The control says so before
 * the click. Reactive: call it in JSX.
 */
import type { EditorState } from '@nge/core';

export function untrackedReason(
    state: Pick<EditorState, 'isTrackingChanges'>,
): string | undefined {
    return state.isTrackingChanges()
        ? 'This change cannot be tracked yet: turn off Track Changes first'
        : undefined;
}
