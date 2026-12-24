/**
 * untrackedReason — why a control is closed while Track Changes is on: its
 * change is one the engine cannot record yet (a drop cap, issue #967; the
 * code of a table of contents, issue #1095; a table's columns, merged and
 * split cells, issue #488), so the engine refuses it
 * (`CannotTrackChange`) rather than let an edit slip past the reviewer. The
 * control says so before the click. Reactive: call it in JSX.
 */
import type { EditorState } from '@nge/core';
import { t } from './language';

export function untrackedReason(
    state: Pick<EditorState, 'isTrackingChanges'>,
): string | undefined {
    return state.isTrackingChanges()
        ? t('This change cannot be tracked yet: turn off Track Changes first')
        : undefined;
}
