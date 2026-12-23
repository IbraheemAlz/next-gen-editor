/**
 * EngineProvider — Solid context that supplies the EngineClient handle to
 * every descendant. Downstream UI accesses the engine exclusively through
 * `useEngine()` so the concrete client can be swapped (mock in tests,
 * real worker in prod) without changing component code.
 */
import { createContext, useContext, type ParentComponent } from 'solid-js';
import type { EngineClientLike, EngineClientSnapshots } from './types';
import type { DocumentDefaults } from './types';
import { openExternalLink } from './linkAddress';

export type EngineHandle = EngineClientLike & Partial<EngineClientSnapshots>;

const EngineContext = createContext<EngineHandle | undefined>(undefined);

/**
 * Issue #221 — a host-configured fallback for `openDocument`'s `defaults`
 * option (page size / widow control), set once at the app root instead of
 * threading it through every `cmd.openDocument(...)` call site (a
 * Letter-locale product, or one that wants the strict ECMA-376 widow-
 * control reading, sets it here). Separate from `EngineContext` itself so
 * `useEngine()`'s return type is unaffected — `undefined` (no
 * `<EngineProvider documentDefaults={...}>`, or no provider at all) means
 * "no host default", and `createEditorCommands().openDocument` then omits
 * `defaults` entirely: the pre-#221 wire shape.
 */
const DocumentDefaultsContext = createContext<DocumentDefaults | undefined>(undefined);

/**
 * Issue #340 - the host's telemetry collector endpoint. Telemetry has no
 * URL-parameter or global configuration in the SDK: a host passes the
 * endpoint here (or bakes it in at build time) and reads it back with
 * `useTelemetryEndpoint()`. `undefined` = no collector (console only).
 */
const TelemetryEndpointContext = createContext<string | undefined>(undefined);

/**
 * Issue #389 - whether the host opted into debug-only surfaces (URL-driven
 * toggles such as the Settings menu's renderer switch). Off by default:
 * a production embed gets none of them, and the SDK itself never reads
 * the page URL to decide. The reference shell passes its dev-hooks flag.
 */
const DebugSurfacesContext = createContext<boolean>(false);

/** Issue #149 - what opens a link's address for the user. */
const OpenLinkContext = createContext<(url: string) => void>(openExternalLink);

export interface EngineProviderProps {
    client: EngineHandle;
    /** Issue #340 - see [`TelemetryEndpointContext`]. */
    telemetryEndpoint?: string | undefined;
    /** Issue #221 — see [`DocumentDefaultsContext`]'s doc comment above. */
    documentDefaults?: DocumentDefaults;
    /** Issue #389 - see [`DebugSurfacesContext`]. Default `false`. */
    debugSurfaces?: boolean;
    /** Issue #149 - opens a followed link's address in place of a new tab
     *  (`openExternalLink`). The address has passed the engine's safe-scheme
     *  rule. */
    openLink?: (url: string) => void;
}

export const EngineProvider: ParentComponent<EngineProviderProps> = (props) => {
    return (
        <EngineContext.Provider value={props.client}>
            <DocumentDefaultsContext.Provider value={props.documentDefaults}>
                <TelemetryEndpointContext.Provider value={props.telemetryEndpoint}>
                    <DebugSurfacesContext.Provider value={props.debugSurfaces === true}>
                        <OpenLinkContext.Provider value={props.openLink ?? openExternalLink}>
                            {props.children}
                        </OpenLinkContext.Provider>
                    </DebugSurfacesContext.Provider>
                </TelemetryEndpointContext.Provider>
            </DocumentDefaultsContext.Provider>
        </EngineContext.Provider>
    );
};

/**
 * Resolve the EngineClient from context. Throws if used outside
 * EngineProvider — that misuse is a programming error, not a runtime
 * recoverable state.
 */
export function useEngine(): EngineHandle {
    const ctx = useContext(EngineContext);
    if (!ctx) {
        throw new Error(
            '[@nge/core] useEngine() called outside <EngineProvider>. Wrap your app in <EngineProvider client={...}>.',
        );
    }
    return ctx;
}

/**
 * Issue #221 — the host's configured `DocumentDefaults`
 * (`<EngineProvider documentDefaults={...}>`), or `undefined` if none was
 * set. Unlike `useEngine`, this never throws — no configured default
 * (including outside any `<EngineProvider>`, e.g. in a unit test) is a
 * normal, common state, not a wiring error.
 */
export function useDocumentDefaults(): DocumentDefaults | undefined {
    return useContext(DocumentDefaultsContext);
}

/** Issue #340 - the telemetry collector endpoint the host configured on
 *  `<EngineProvider telemetryEndpoint={...}>`; `undefined` when none. */
export function useTelemetryEndpoint(): string | undefined {
    return useContext(TelemetryEndpointContext);
}

/** Issue #389 - whether the host enabled debug-only surfaces
 *  (`<EngineProvider debugSurfaces>`); `false` outside any provider. */
export function useDebugSurfaces(): boolean {
    return useContext(DebugSurfacesContext);
}

/** Issue #149 - how this host opens a link's address
 *  (`<EngineProvider openLink>`, else a new tab). */
export function useOpenLink(): (url: string) => void {
    return useContext(OpenLinkContext);
}
