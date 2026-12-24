/**
 * sdk-bridge — adapter that wires the existing concrete EngineClient
 * (still living in `ts/src/engine/engine-client.ts`) into the new
 * @nge/core context, and assembles the default `@nge/ui` shell around
 * the editor canvas.
 *
 * The shell is a CSS-Grid frame (see `@nge/ui/Shell.css`): the ribbon
 * (`components/EditorRibbon.tsx` says what stands on which tab), the
 * ruler, the editor canvas in the main grid track, the review column
 * (Track Changes + Comments) at its far side while it is open, and the
 * StatusBar at the bottom. The host app (`ts/src/App.tsx`) passes the
 * canvas + overlays in as `children`.
 *
 * `engineReady` gates the right-rail snapshot calls so they don't fire
 * before the worker finishes `Command::Init`; otherwise the engine
 * rejects with "engine not initialized" and the rails render a red
 * error banner.
 */
import { createMemo, Show, type JSX, type Component } from 'solid-js';
import {
    EngineProvider,
    FontRegistryProvider,
    TelemetryProvider,
    type EngineHandle,
    type FontRegistry,
    type TelemetryConfig,
} from '@nge/core';
import {
    CaretReading,
    CommentConnectors,
    CommentsRail,
    DevHud,
    ErrorToast,
    focusEditorInput,
    LinkCard,
    NavigationPane,
    OpenWarningsBanner,
    PageMenu,
    RecoveryBanner,
    ReferenceDialogs,
    RestrictEditingDialog,
    ReviewColumn,
    ReviewIdentity,
    Ruler,
    rulerShown,
    StatusBar,
    TrackChangesSidebar,
    TrapOverlay,
} from '@nge/ui';
import type { EngineClient } from './engine/engine-client';
import { devHooksEnabled } from './dev-hooks';
import { EditorRibbon } from './components/EditorRibbon';
import { dropPictures } from './input/picture-drop';
import { deviceRatio, headerFooterZoneAt, type ImageRectCss } from './state/engine-store';

export interface SdkShelfProps {
    client: EngineClient;
    /** Data-driven font registry — supplies the FontPickers dropdown and
     *  the JIT loader. Shared with App's boot sequence so the resident-font
     *  cache is one instance across boot + toolbar. */
    fontRegistry: FontRegistry;
    /** Issue #86 — the D5.7 telemetry opt-in flag, shared with App's boot
     *  sequence (`startTelemetry(client, { enabled: telemetry.enabled, ... })`)
     *  so `SettingsMenu`'s toggle and the actual collector agree. */
    telemetry: TelemetryConfig;
    /** Issue #340 - the resolved telemetry collector endpoint, handed to
     *  `EngineProvider` so SDK consumers read it from context. */
    telemetryEndpoint?: string | undefined;
    /** Editor canvas + overlays mount here, inside the main grid track. */
    children: JSX.Element;
    /** True once the worker has finished INIT and the first page is up.
     *  Defaults to true if omitted so callers without a boot signal still
     *  mount the rails. Issue #906 — until then the whole shell is `inert`:
     *  the loading screen covers it, and a control the user cannot see must
     *  not take a key press. */
    engineReady?: () => boolean;
    /** Issue #98 — the engine starts AGAIN, after a crash: the keyboard stays
     *  where it is, and what is typed waits (`HiddenInput`). */
    engineRestarting?: () => boolean;
    /** Issue #1265 — the engine that is starting brings another document (a
     *  session of the banner's), not the one that was here. */
    anotherDocument?: () => boolean;
    /** Issue #1135 — the engine could not be started (again): the host's own
     *  screen says so, in place of the crash overlay, which says that the
     *  document is being restored. */
    startFailed?: () => boolean;
    /** Issue #254 — scroll the engine caret into view (the comments rail
     *  just moved the selection onto a comment's text). The host owns the
     *  scrolling viewport. */
    onRevealCaret?: () => void;
    /** Issue #863 — the picture or shape that is selected in the page, for
     *  the tabs of the ribbon that are about it. */
    selectedObject?: (() => ImageRectCss | undefined) | undefined;
    /** Issue #850 — the page the user is looking at, 1-based, for the
     *  status bar's page counter (the host owns the scrolling viewport). */
    pageInView?: () => number | undefined;
}

export const SdkShelf: Component<SdkShelfProps> = (props) => {
    /* The concrete EngineClient already implements the EngineHandle
     * contract (dispatch + subscribe + init + recover + crossOriginIsolated
     * + renderer + revisionsSnapshot + commentsSnapshot). Cast is safe. */
    const handle = props.client as unknown as EngineHandle;
    const ready = () => (props.engineReady ? props.engineReady() : true);
    /* Issue #1265 - the next engine brings the same document back: its cards
       stay, and with them what somebody is writing in one. */
    const listed = createMemo<boolean>(
        (before) => ready() || (before && !props.anotherDocument?.()),
        false,
    );

    return (
        <EngineProvider
            client={handle}
            telemetryEndpoint={props.telemetryEndpoint}
            debugSurfaces={devHooksEnabled()}
        >
          <FontRegistryProvider registry={props.fontRegistry}>
          <TelemetryProvider config={props.telemetry}>
            <div class="nge-root nge-shell" inert={!ready() && !props.engineRestarting?.()}>
                <header class="nge-shell__topbar">
                    <EditorRibbon
                        selectedObject={() => props.selectedObject?.()}
                        onDropPictures={(files, drop) =>
                            /* A failed worker has its own overlay. */
                            void dropPictures(props.client, files, drop)
                                .catch(() => undefined)
                                .then(focusEditorInput)
                        }
                    />
                </header>
                <Show when={rulerShown()}>
                    <div class="nge-shell__ruler">
                        <Ruler />
                    </div>
                </Show>
                <main class="nge-shell__main">
                    {/* Issue #845 - headings, find and replace. */}
                    <NavigationPane onReveal={() => props.onRevealCaret?.()} />
                    <div class="nge-shell__canvas">{props.children}</div>
                </main>
                <ReviewColumn engineUp={ready()}>
                    <Show when={listed()}>
                        <TrackChangesSidebar />
                        <CommentsRail onNavigate={() => props.onRevealCaret?.()} />
                    </Show>
                </ReviewColumn>
                {/* Issue #465 - dotted leaders from each anchor to its card. */}
                <Show when={listed()}>
                    <CommentConnectors />
                </Show>
                <footer class="nge-shell__statusbar">
                    <StatusBar pageInView={props.pageInView} />
                </footer>
                {/* Issue #863 - what the ribbon's buttons ask for. */}
                <ReviewIdentity />
                <CaretReading />
                <ReferenceDialogs />
                <RestrictEditingDialog />
                {/* Issue #1185 - the right mouse button and the Menu key. */}
                <PageMenu
                    bandAt={(page, at) =>
                        headerFooterZoneAt(page, {
                            x: at.x * deviceRatio(),
                            y: at.y * deviceRatio(),
                        }) ?? undefined
                    }
                    objectBox={() =>
                        document.querySelector('.image-handles')?.getBoundingClientRect()
                    }
                />
                {/* Issue #846 - what a clicked link leads to. */}
                <LinkCard />
                <DevHud pollMs={1000} />
                <Show when={!props.startFailed?.()}>
                    <TrapOverlay />
                </Show>
                {/* Issue #315 — a degraded crash recovery says what was
                    lost and what to do; a normal one stays silent. */}
                <RecoveryBanner />
                {/* Issue #406 - a document that opened degraded (clamped
                    margins, a normalised part, ...) says so; a clean open
                    stays silent. */}
                <OpenWarningsBanner />
                {/* Issue #364 - a visible, transient refusal for an engine
                    error the user's key press caused (tracked deletion across
                    a table cell, ...). */}
                <ErrorToast />
            </div>
          </TelemetryProvider>
          </FontRegistryProvider>
        </EngineProvider>
    );
};
