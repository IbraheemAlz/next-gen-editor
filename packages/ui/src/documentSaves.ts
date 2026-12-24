/**
 * Issue #976 - which file a save's answer becomes.
 *
 * A save as .docx and the HTML and plain-text exports are one engine command,
 * and its answer (`DOCUMENT_SAVED`) does not say which it was. Two can be
 * under way at once (Ctrl+S on a long document, then Export > HTML), so nothing
 * here remembers "the format asked for last":
 *
 * - An export is the answer to its own request, as a PDF is.
 * - A Word file is saved whoever asked for it: the menu, Ctrl+S, the box before
 *   New / Close / Open, the host. Its first bytes tell it: those of a ZIP
 *   archive, which no HTML or text export starts with.
 *
 * Without a DOM or an engine, so that it is unit-tested.
 */
import type { DocFormat, Event } from '@nge/core';

export type ExportFormat = Extract<DocFormat, 'html' | 'plain_text'>;

const WORD_MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const EXPORTS: Record<ExportFormat, { mime: string; extension: string }> = {
    html: { mime: 'text/html;charset=utf-8', extension: 'html' },
    plain_text: { mime: 'text/plain;charset=utf-8', extension: 'txt' },
};

const ZIP_SIGNATURE = [0x50, 0x4b, 0x03, 0x04];

export interface DocumentSavesDeps {
    save(format: DocFormat): Promise<Event>;
    download(bytes: Uint8Array, mime: string, filename: string): void;
    /** The document's name without its extension. */
    stem(): string;
}

export interface DocumentSaves {
    /** The bytes of any `DOCUMENT_SAVED`: a Word file is handed to the user. */
    onSaved(bytes: Uint8Array): void;
    /** Export > HTML / Plain Text. Rejects when the editor restarts under it;
     *  a refusal reaches every listener by itself. */
    exportAs(format: ExportFormat): Promise<void>;
}

export function createDocumentSaves(deps: DocumentSavesDeps): DocumentSaves {
    return {
        onSaved(bytes) {
            if (!ZIP_SIGNATURE.every((byte, i) => bytes[i] === byte)) return;
            deps.download(bytes, WORD_MIME, `${deps.stem()}.docx`);
        },
        async exportAs(format) {
            const { mime, extension } = EXPORTS[format];
            const filename = `${deps.stem()}.${extension}`;
            const evt = await deps.save(format);
            if (evt.type === 'DOCUMENT_SAVED') deps.download(evt.bytes, mime, filename);
        },
    };
}
