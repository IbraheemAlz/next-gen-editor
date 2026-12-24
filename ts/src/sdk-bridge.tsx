/**
 * sdk-bridge — adapter that wires the existing concrete EngineClient
 * (still living in `ts/src/engine/engine-client.ts`) into the new
 * @nge/core context, and assembles the default `@nge/ui` shell around
 * the editor canvas.
 *
 * The shell is a CSS-Grid frame (see `@nge/ui/Shell.css`): stacked
 * toolbar rows on top, ruler beneath, the editor canvas in the main
 * grid track, the review rails (Track Changes + Comments) pinned to
 * the right, and the StatusBar pinned to the bottom. The host app
 * (`ts/src/App.tsx`) passes the canvas + overlays in as `children`.
 *
 * `engineReady` gates the right-rail snapshot calls so they don't fire
 * before the worker finishes `Command::Init`; otherwise the engine
 * rejects with "engine not initialized" and the rails render a red
 * error banner.
 */
import { Show, type JSX, type Component } from 'solid-js';
import {
    EngineProvider,
    FontRegistryProvider,
    TelemetryProvider,
    type EngineHandle,
    type FontRegistry,
    type LogicalRange,
    type TelemetryConfig,
} from '@nge/core';
import {
    DevHud,
    UnderlineStyleDropdown,
    SuperSubButtons,
    InsertImageButton,
    TrackChangesSidebar,
    CommentsRail,
    CommentConnectors,
    TableContextMenu,
    LayoutControls,
    PageColorMenu,
    WatermarkMenu,
    HorizontalLineButton,
    FileMenu,
    StylesDropdown,
    ListButtons,
    ParagraphControls,
    ReviewControls,
    StatusBar,
    TrapOverlay,
    RecoveryBanner,
    OpenWarningsBanner,
    ErrorToast,
    Ruler,
    ZoomControls,
    TextFormatButtons,
    FontPickers,
    ColorPickers,
    AlignmentButtons,
    InsertTableButton,
    TableDesignButton,
    TableLayoutButton,
    SymbolPicker,
    HeaderFooterButtons,
    PageNumbersMenu,
    FieldButtons,
    ReferencesMenu,
    LinkButton,
    LinkCard,
    NoteButtons,
    TextBoxButton,
    HistoryButtons,
    CapsButtons,
    NavigationPane,
    FindButton,
    focusEditorInput,
} from '@nge/ui';
import type { EngineClient } from './engine/engine-client';
import { devHooksEnabled } from './dev-hooks';
import { dropPictures } from './input/picture-drop';
import { placeCaretForTyping } from './input/typing-caret';

import '@nge/ui/theme.css';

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
    /** Issue #254 — scroll the engine caret into view (the comments rail
     *  just moved the selection onto a comment's text). The host owns the
     *  scrolling viewport. */
    onRevealCaret?: () => void;
    /** Issue #866 — the place of the selected picture in the text. */
    selectedPicture?: (() => LogicalRange | undefined) | undefined;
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

    return (
        <EngineProvider
            client={handle}
            telemetryEndpoint={props.telemetryEndpoint}
            debugSurfaces={devHooksEnabled()}
        >
          <FontRegistryProvider registry={props.fontRegistry}>
          <TelemetryProvider config={props.telemetry}>
            <div class="nge-root nge-shell" inert={!ready()}>
                <header class="nge-shell__topbar">
                    <div class="nge-shell__toolbar-row">
                        <FileMenu
                            acceptDrops
                            onDropPictures={(files, drop) =>
                                /* A failed worker has its own overlay. */
                                void dropPictures(props.client, files, drop)
                                    .catch(() => undefined)
                                    .then(focusEditorInput)
                            }
                        />
                        <StylesDropdown />
                        <HistoryButtons />
                        <FindButton />
                    </div>
                    <div class="nge-shell__toolbar-row">
                        <FontPickers />
                        <TextFormatButtons />
                        <UnderlineStyleDropdown />
                        <SuperSubButtons />
                        <CapsButtons />
                        <ColorPickers />
                    </div>
                    <div class="nge-shell__toolbar-row">
                        <AlignmentButtons />
                        <ListButtons />
                        <ParagraphControls />
                        <InsertImageButton
                            beforeInsert={() => placeCaretForTyping(props.client)}
                        />
                        <InsertTableButton />
                        <TableDesignButton />
                        <TableLayoutButton />
                        <SymbolPicker
                            beforeInsert={() => placeCaretForTyping(props.client)}
                        />
                        <HorizontalLineButton />
                        <HeaderFooterButtons />
                        <PageNumbersMenu />
                        <FieldButtons />
                        <ReferencesMenu selectedPicture={props.selectedPicture} />
                        <LinkButton />
                        <NoteButtons />
                        <TextBoxButton />
                        <LayoutControls
                            beforeInsert={() => placeCaretForTyping(props.client)}
                        />
                        <PageColorMenu />
                        <WatermarkMenu />
                        <ReviewControls />
                    </div>
                </header>
                <div class="nge-shell__ruler">
                    <Ruler />
                </div>
                <main class="nge-shell__main">
                    {/* Issue #845 - headings, find and replace. */}
                    <NavigationPane onReveal={() => props.onRevealCaret?.()} />
                    <div class="nge-shell__canvas">{props.children}</div>
                </main>
                <aside class="nge-shell__rails">
                    <Show when={ready()}>
                        <TrackChangesSidebar />
                        <CommentsRail onNavigate={() => props.onRevealCaret?.()} />
                    </Show>
                </aside>
                {/* Issue #465 - dotted leaders from each anchor to its card. */}
                <Show when={ready()}>
                    <CommentConnectors />
                </Show>
                <footer class="nge-shell__statusbar">
                    <StatusBar pageInView={props.pageInView} />
                    <ZoomControls />
                </footer>
                <TableContextMenu />
                {/* Issue #846 - what a clicked link leads to. */}
                <LinkCard />
                <DevHud pollMs={1000} />
                <TrapOverlay />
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
