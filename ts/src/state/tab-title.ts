/* Issue #1186 - the browser's tab is called after the document, as a window of
 * Word is. The page's own title is the program's name. Not in `@nge/ui`: the
 * title belongs to the host, and an embedded editor leaves it alone. */
import { createEffect, onCleanup } from 'solid-js';
import { t, type EngineHandle } from '@nge/core';
import { documentNameFor, tabTitle } from '@nge/ui';

export function followDocumentName(engine: EngineHandle): void {
    const app = document.title;
    const doc = documentNameFor(engine);
    createEffect(() => {
        const name = doc.name() ?? t('Untitled document');
        document.title = tabTitle({ name, unsaved: doc.unsaved(), app });
    });
    onCleanup(() => (document.title = app));
}
