import type { Page } from '@playwright/test';

/** The engine's answer to a command. A document's bytes stay in the page. */
export interface Reply {
    type: string;
    kind?: string;
    message?: string;
    [field: string]: unknown;
}

/**
 * Does `act` and waits for the engine's answer to the command it leads to, the
 * next of `commands` (issues #961, #962).
 *
 * An open, a paste, an inserted picture send their command in their own time:
 * the shell reads the file or the clipboard first. A round trip behind the
 * click (`settle`) can overtake that, and a text the page shows already proves
 * nothing. The answer itself does, listened for from before the click.
 */
export async function replyTo(
    page: Page,
    commands: string[],
    act: () => Promise<unknown>,
): Promise<Reply> {
    const asked = await page.evaluateHandle((types) => {
        const client = (window as any).__engineClient;
        const reply = new Promise<Reply>((resolve) => {
            const stop = client.onCommandReply((cmd: { type: string }, evt: Reply) => {
                if (!types.includes(cmd.type)) return;
                stop();
                resolve(evt);
            });
        });
        return { reply };
    }, commands);
    await act();
    const reply = await asked.evaluate(async (handle) => {
        const { bytes: _bytes, ...rest } = await handle.reply;
        return rest as Reply;
    });
    await asked.dispose();
    return reply;
}
