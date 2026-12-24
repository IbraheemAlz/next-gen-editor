import { randomUUID } from 'node:crypto';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Page } from '@playwright/test';
import { telemetrySinkPort } from '../../../tools/lib/port.mjs';

/** `tools/telemetry-sink`, which `playwright.config.ts` starts. */
export const SINK_ORIGIN = `http://localhost:${telemetrySinkPort(
    resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..'),
)}`;

export interface Batch {
    events: { kind: { type: string; [field: string]: any } }[];
}

/** A box in the sink that only this test's page writes to: `query` boots the
 *  editor with its telemetry going there, `batches` is what has arrived. */
export function telemetryBox(page: Page): { query: string; batches(): Promise<Batch[]> } {
    const box = randomUUID();
    return {
        query: `?telemetryEndpoint=${encodeURIComponent(`${SINK_ORIGIN}/telemetry/${box}`)}`,
        batches: async () => {
            const res = await page.request.get(`${SINK_ORIGIN}/received/${box}`);
            if (!res.ok()) throw new Error(`the telemetry sink answers ${res.status()}`);
            return (await res.json()) as Batch[];
        },
    };
}
