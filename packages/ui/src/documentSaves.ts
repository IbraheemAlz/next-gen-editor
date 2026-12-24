/**
 * Issue #976 - which file a save's answer becomes.
 *
 * A save as a file of Word's and the HTML and plain-text exports are one engine
 * command, and two can be under way at once (Ctrl+S on a long document, then
 * Export > HTML), so nothing here remembers "the format asked for last":
 *
 * - An export is the answer to its own request, as a PDF is.
 * - A Word file is downloaded whoever asked for it: the menu, Ctrl+S, the box
 *   before New / Close / Open, the host. The answer says which of Word's it is
 *   (issue #1193), with a password or without one. Bytes that go into a file of
 *   the user's own (`saveFlow.ts`, issue #895) never come here.
 *
 * Without a DOM or an engine, so that it is unit-tested.
 */
import { isWordFormat, WORD_FILES, type DocFormat, type Event } from '@nge/core';

type Saved = Extract<Event, { type: 'DOCUMENT_SAVED' }>;

export type ExportFormat = Extract<DocFormat, 'html' | 'plain_text'>;

const EXPORTS: Record<ExportFormat, { mime: string; extension: string }> = {
    html: { mime: 'text/html;charset=utf-8', extension: 'html' },
    plain_text: { mime: 'text/plain;charset=utf-8', extension: 'txt' },
};

export interface DocumentSavesDeps {
    save(format: DocFormat): Promise<Event>;
    download(bytes: Uint8Array, mime: string, filename: string): void;
    /** The document's name without its extension. */
    stem(): string;
}

export interface DocumentSaves {
    /** Any `DOCUMENT_SAVED`: a Word file is downloaded (`true`). */
    onSaved(evt: Saved): boolean;
    /** Export > HTML / Plain Text: the engine's answer, downloaded unless it is
     *  a refusal. Rejects when the editor restarts under it. */
    exportAs(format: ExportFormat): Promise<Event>;
}

export function createDocumentSaves(deps: DocumentSavesDeps): DocumentSaves {
    return {
        onSaved({ bytes, format = 'docx' }) {
            if (!isWordFormat(format)) return false;
            deps.download(bytes, WORD_FILES[format].mime, `${deps.stem()}.${format}`);
            return true;
        },
        async exportAs(format) {
            const { mime, extension } = EXPORTS[format];
            const filename = `${deps.stem()}.${extension}`;
            const evt = await deps.save(format);
            if (evt.type === 'DOCUMENT_SAVED') deps.download(evt.bytes, mime, filename);
            return evt;
        },
    };
}
