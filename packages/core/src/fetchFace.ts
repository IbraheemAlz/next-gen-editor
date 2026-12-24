/* The bytes of a font file. An export and a print wait for a face that is on
 * its way (issue #763), so a server that stops answering has to be a failed
 * face at some point, as a 404 is. The limit is on silence, not on the file:
 * the 10 MB of emoji take a minute on a slow line and are worth it. */

/** Long enough for a proxy that reads the whole file before it passes it on. */
export const SILENCE_MS = 60_000;

/** Rejects for an HTTP error and after `SILENCE_MS` without a byte. */
export async function fetchFace(id: string, url: string): Promise<Uint8Array> {
    const failed = (why: string) => new Error(`[@nge/core] font '${id}' fetch ${url}: ${why}`);
    const stop = new AbortController();
    let limit: ReturnType<typeof setTimeout> | undefined;
    const heard = () => {
        clearTimeout(limit);
        limit = setTimeout(() => stop.abort(failed('the server stopped answering')), SILENCE_MS);
    };
    heard();
    try {
        const res = await fetch(url, { signal: stop.signal });
        if (!res.ok) throw failed(`HTTP ${res.status}`);
        const watched = res.body?.pipeThrough(
            new TransformStream<Uint8Array, Uint8Array>({
                transform(chunk, out) {
                    heard();
                    out.enqueue(chunk);
                },
            }),
        );
        return new Uint8Array(await (watched ? new Response(watched) : res).arrayBuffer());
    } finally {
        clearTimeout(limit);
    }
}
