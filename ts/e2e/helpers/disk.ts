import type { Page } from '@playwright/test';
import { readZipEntry } from './docx';

/* The user's own files (issue #895), as a spec drives them.
 *
 * Nothing can drive the browser's file boxes, so `playwright.config.ts`
 * switches the File System Access API off, and every other spec saves by a
 * download and opens through a file input. `useDisk` puts another one in its
 * place: a few files, boxes that answer what the spec says, writes that fail
 * or wait on demand. Like Chrome it shows a box only right after a real click
 * or key, asks before a page changes a file that was only opened, and empties
 * the file chosen in "Save as" at once. */

interface FakeDisk {
    files: Map<string, Uint8Array>;
    answers: string[];
    asked: string[];
    written: string[];
    fail: { at: string; error: string } | undefined;
    wait: Promise<void> | undefined;
    release: (() => void) | undefined;
    handle(name: string): unknown;
}

type Where = Window & { __disk: FakeDisk };

/** Call before `boot`. */
export async function useDisk(page: Page, files: Record<string, Uint8Array> = {}): Promise<void> {
    const given = Object.entries(files).map(
        ([name, bytes]) => [name, Buffer.from(bytes).toString('base64')] as const,
    );
    await page.addInitScript((given) => {
        const allowed = new Set<string>();
        const disk: FakeDisk = {
            files: new Map(
                given.map(([name, b64]) => [
                    name,
                    Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)),
                ]),
            ),
            answers: [],
            asked: [],
            written: [],
            fail: undefined,
            wait: undefined,
            release: undefined,
            handle: (name) => ({
                kind: 'file',
                name,
                queryPermission: async () => (allowed.has(name) ? 'granted' : 'prompt'),
                requestPermission: async () => {
                    disk.asked.push(`change ${name}?`);
                    if (disk.fail?.at === 'permission') return 'denied';
                    allowed.add(name);
                    return 'granted';
                },
                getFile: async () => new File([disk.files.get(name)!.slice()], name),
                createWritable: async () => {
                    failAt('create');
                    let data = new Uint8Array();
                    return {
                        write: async (bytes: Uint8Array) => {
                            failAt('write');
                            data = bytes.slice();
                        },
                        close: async () => {
                            await disk.wait;
                            failAt('close');
                            disk.files.set(name, data);
                            disk.written.push(name);
                        },
                        abort: async () => {},
                    };
                },
            }),
        };
        const failAt = (at: string) => {
            if (disk.fail?.at === at) throw new DOMException(`fake: ${at}`, disk.fail.error);
        };
        const box = async (asked: string): Promise<string> => {
            disk.asked.push(asked);
            if (!navigator.userActivation.isActive) {
                throw new DOMException('Must be handling a user gesture', 'SecurityError');
            }
            const answer = disk.answers.shift();
            if (answer === undefined) throw new DOMException('Cancelled', 'AbortError');
            return answer;
        };
        Object.assign(window, {
            __disk: disk,
            showOpenFilePicker: async () => [disk.handle(await box('open'))],
            showSaveFilePicker: async (options: { suggestedName: string }) => {
                const name = await box(`save ${options.suggestedName}`);
                allowed.add(name);
                disk.files.set(name, new Uint8Array());
                return disk.handle(name);
            },
        });
    }, given);
}

/** The files the next boxes are answered with, in order; a box without an
 *  answer is cancelled. */
export const answerBoxes = (page: Page, ...names: string[]): Promise<void> =>
    page.evaluate((names) => {
        (window as unknown as Where).__disk.answers = names;
    }, names);

/** The boxes and permission questions shown so far, in order. */
export const asked = (page: Page): Promise<string[]> =>
    page.evaluate(() => [...(window as unknown as Where).__disk.asked]);

/** The files written so far, in order. */
export const written = (page: Page): Promise<string[]> =>
    page.evaluate(() => [...(window as unknown as Where).__disk.written]);

/** What is in a file. */
export async function onDisk(page: Page, name: string): Promise<Buffer> {
    const b64 = await page.evaluate((name) => {
        const bytes = (window as unknown as Where).__disk.files.get(name)!;
        let text = '';
        for (const byte of bytes) text += String.fromCharCode(byte);
        return btoa(text);
    }, name);
    return Buffer.from(b64, 'base64');
}

/** The text of a Word file's body. */
export async function textOnDisk(page: Page, name: string): Promise<string> {
    const xml = readZipEntry(await onDisk(page, name), 'word/document.xml');
    return xml.replace(/<\/w:p>/g, '\n').replace(/<[^>]+>/g, '').trim();
}

/** Refuse the permission, or fail every write at a step with one of the
 *  browser's error names; without arguments everything works again. */
export const failWrites = (
    page: Page,
    at?: 'permission' | 'create' | 'write' | 'close',
    error = '',
): Promise<void> =>
    page.evaluate(
        ([at, error]) => {
            (window as unknown as Where).__disk.fail = at ? { at, error: error! } : undefined;
        },
        [at, error] as const,
    );

/** No file is on the disk before `releaseWrites`. */
export const holdWrites = (page: Page): Promise<void> =>
    page.evaluate(() => {
        const { __disk: disk } = window as unknown as Where;
        disk.wait = new Promise((resolve) => (disk.release = resolve));
    });

export const releaseWrites = (page: Page): Promise<void> =>
    page.evaluate(() => {
        const { __disk: disk } = window as unknown as Where;
        disk.release?.();
        disk.wait = undefined;
    });

/** Let go of a file of the disk over the page. */
export const dropFromDisk = (page: Page, name: string): Promise<void> =>
    page.evaluate((name) => {
        const { __disk: disk } = window as unknown as Where;
        const data = new DataTransfer();
        data.items.add(new File([disk.files.get(name)!.slice()], name));
        /* The browser's own list makes new items every time it is read. */
        Object.defineProperty(data, 'items', {
            value: [{ kind: 'file', getAsFileSystemHandle: async () => disk.handle(name) }],
        });
        document
            .querySelector('.editor-viewport')!
            .dispatchEvent(
                new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: data }),
            );
    }, name);
