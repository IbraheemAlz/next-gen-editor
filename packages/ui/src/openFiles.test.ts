import { describe, expect, it } from 'vitest';
import { createOpenFiles, type SharedFile, type TabChannel } from './openFiles';

/* Issue #1058 - two tabs with the same file open. The channel is one of our
 * own: it delivers to every other tab, in order, as the browser's does. */

function tabs() {
    const channels: (TabChannel & { closed: boolean })[] = [];
    const connect = (): TabChannel => {
        const channel: TabChannel & { closed: boolean } = {
            closed: false,
            onmessage: null,
            postMessage: (data) => {
                for (const other of channels) {
                    if (other !== channel) queueMicrotask(() => other.onmessage?.({ data }));
                }
            },
        };
        channels.push(channel);
        return channel;
    };
    return () => createOpenFiles(connect);
}

/** A handle on the file at `path`; two handles on one path are one file. */
function file(path: string, compare?: () => Promise<void>): SharedFile & { path: string } {
    return {
        path,
        name: path.split('/').at(-1)!,
        isSameEntry: async (other) => {
            await compare?.();
            return (other as SharedFile & { path?: string }).path === path;
        },
    };
}

/** Everything said so far has been heard and answered. */
const quiet = async () => {
    for (let i = 0; i < 5; i++) await new Promise((soon) => setTimeout(soon));
};

describe('the same file in two tabs', () => {
    it('both hear of it, until one lets go', async () => {
        const tab = tabs();
        const [a, b] = [tab(), tab()];
        a.hold(file('/work/Report.docx'));
        await quiet();
        expect(a.elsewhere()).toBeUndefined();
        b.hold(file('/work/Report.docx'));
        await quiet();
        expect(b.elsewhere(), 'the second one').toBe('Report.docx');
        expect(a.elsewhere(), 'and the first').toBe('Report.docx');
        b.hold(undefined);
        expect(b.elsewhere()).toBeUndefined();
        await quiet();
        expect(a.elsewhere()).toBeUndefined();
    });

    it('a file of the same name is another file', async () => {
        const tab = tabs();
        const [a, b] = [tab(), tab()];
        a.hold(file('/work/Report.docx'));
        b.hold(file('/home/Report.docx'));
        await quiet();
        expect([a.elsewhere(), b.elsewhere()]).toEqual([undefined, undefined]);
    });

    it('a tab that goes on to another file has let go of the first', async () => {
        const tab = tabs();
        const [a, b, c] = [tab(), tab(), tab()];
        a.hold(file('/1.docx'));
        b.hold(file('/1.docx'));
        c.hold(file('/2.docx'));
        await quiet();
        b.hold(file('/2.docx'));
        await quiet();
        expect([a.elsewhere(), b.elsewhere(), c.elsewhere()]).toEqual([undefined, '2.docx', '2.docx']);
    });

    it('stays while a third one has it', async () => {
        const tab = tabs();
        const all = [tab(), tab(), tab()];
        for (const one of all) one.hold(file('/1.docx'));
        await quiet();
        all[0]!.hold(undefined);
        await quiet();
        expect(all.map((one) => one.elsewhere())).toEqual([undefined, '1.docx', '1.docx']);
    });

    it('"I let go" is the last word, however long the comparison took', async () => {
        const tab = tabs();
        const [a, b] = [tab(), tab()];
        let compared!: () => void;
        const slow = new Promise<void>((done) => (compared = done));
        a.hold(file('/1.docx', () => slow));
        b.hold(file('/1.docx'));
        b.hold(undefined);
        await quiet();
        compared();
        await quiet();
        expect(a.elsewhere()).toBeUndefined();
    });

    it('says nothing where the browser has no channel or no such handles', async () => {
        const alone = createOpenFiles(() => undefined);
        alone.hold(file('/1.docx'));
        expect(alone.elsewhere()).toBeUndefined();

        const tab = tabs();
        const [a, b] = [tab(), tab()];
        a.hold({ name: '1.docx' });
        b.hold({ name: '1.docx' });
        await quiet();
        expect([a.elsewhere(), b.elsewhere()]).toEqual([undefined, undefined]);
    });

    it('a handle that cannot be sent breaks nothing', async () => {
        const refusing: TabChannel = {
            onmessage: null,
            postMessage: () => {
                throw new DOMException('could not be cloned', 'DataCloneError');
            },
        };
        const one = createOpenFiles(() => refusing);
        expect(() => one.hold(file('/1.docx'))).not.toThrow();
    });
});
