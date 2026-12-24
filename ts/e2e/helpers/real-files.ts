import type { Page } from '@playwright/test';
import { readZipEntry } from './docx';

/* The user's files with the browser's own handles (issue #1058).
 *
 * `disk.ts` is a disk of our own that fails when it is told to. What Chrome
 * itself does when a file changes under a page is seen here: its time stamps, a
 * handle whose file is gone, a stream that replaces the file only when it is
 * closed, one file in two tabs. The boxes, which nothing can drive, answer with
 * files of the origin's private file system; their handles are the same class
 * as those of the user's own files. All pages of a context share them. */

interface Boxes {
    answers: string[];
    asked: string[];
}

type Where = Window & { __boxes: Boxes };

/** Call before `boot`. */
export async function useRealFiles(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const boxes: Boxes = { answers: [], asked: [] };
        const file = async (asked: string, options?: { create: boolean }) => {
            boxes.asked.push(asked);
            if (!navigator.userActivation.isActive) {
                throw new DOMException('Must be handling a user gesture', 'SecurityError');
            }
            const name = boxes.answers.shift();
            if (name === undefined) throw new DOMException('Cancelled', 'AbortError');
            return (await navigator.storage.getDirectory()).getFileHandle(name, options);
        };
        Object.assign(window, {
            __boxes: boxes,
            showOpenFilePicker: async () => [await file('open')],
            showSaveFilePicker: ({
                suggestedName,
                startIn,
            }: {
                suggestedName: string;
                startIn?: FileSystemHandle;
            }) =>
                file(`save ${suggestedName}${startIn ? ` beside ${startIn.name}` : ''}`, {
                    create: true,
                }),
        });
    });
}

/** The files the next boxes are answered with, in order; a box without an
 *  answer is cancelled. */
export const answerBoxes = (page: Page, ...names: string[]): Promise<void> =>
    page.evaluate((names) => {
        (window as unknown as Where).__boxes.answers = names;
    }, names);

/** The boxes shown so far, in order. */
export const asked = (page: Page): Promise<string[]> =>
    page.evaluate(() => [...(window as unknown as Where).__boxes.asked]);

/** Another program writes a file. Call these after `boot`: the disk is the
 *  origin's. */
export const writeFile = (page: Page, name: string, content: Uint8Array): Promise<void> =>
    page.evaluate(
        async ([name, b64]) => {
            const folder = await navigator.storage.getDirectory();
            const out = await (await folder.getFileHandle(name, { create: true })).createWritable();
            await out.write(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
            await out.close();
        },
        [name, Buffer.from(content).toString('base64')] as const,
    );

export const removeFile = (page: Page, name: string): Promise<void> =>
    page.evaluate(async (name) => {
        await (await navigator.storage.getDirectory()).removeEntry(name);
    }, name);

export async function readFile(page: Page, name: string): Promise<Buffer> {
    const b64 = await page.evaluate(async (name) => {
        const folder = await navigator.storage.getDirectory();
        const file = await (await folder.getFileHandle(name)).getFile();
        let text = '';
        for (const byte of new Uint8Array(await file.arrayBuffer())) text += String.fromCharCode(byte);
        return btoa(text);
    }, name);
    return Buffer.from(b64, 'base64');
}

/** The names of all files. */
export const files = (page: Page): Promise<string[]> =>
    page.evaluate(async () => {
        const folder = await navigator.storage.getDirectory();
        const names: string[] = [];
        for await (const name of (
            folder as unknown as { keys(): AsyncIterable<string> }
        ).keys()) {
            names.push(name);
        }
        return names.sort();
    });

/** The text of a Word file's body. */
export async function textInFile(page: Page, name: string): Promise<string> {
    const xml = readZipEntry(await readFile(page, name), 'word/document.xml');
    return xml.replace(/<\/w:p>/g, '\n').replace(/<[^>]+>/g, '').trim();
}
