---
description: SDK / UI architecture rules — Monaco Standard pnpm workspace, Solid.js primitives, .nge-* CSS, honest UX.
paths:
  - "packages/**"
  - "ts/src/sdk-bridge.tsx"
  - "ts/src/components/**"
  - "pnpm-workspace.yaml"
---

# SDK + UI architecture rules

Load whenever touching `packages/core`, `packages/ui`, the migration
anchor `ts/src/sdk-bridge.tsx`, or the workspace manifest. These rules
formalize the post-`beta.3` "Monaco Standard" split + the Honest UX
discipline.

## Monorepo

- **`pnpm` workspace** rooted at the repo. `pnpm-workspace.yaml` globs
  `packages/*`, `ts`, `tools/*`. Use `workspace:*` for inter-package
  dependencies. Run `pnpm install` after any new package; run
  `pnpm -r tsc` for a full type-check sweep.
- **Build order** when both halves change: Rust → `wasm-pack build` →
  `pnpm -r tsc`. The wasm-pack output (`crates/engine-wasm/pkg/`)
  carries the generated TS types that `@nge/core` re-exports.

## `@nge/core` — the Locked Surface + Headless API

- **Files** (current):
  - `src/EditorSurface.tsx` — owns `<canvas>` + hidden `<textarea>` and the
    `transferControlToOffscreen` lifecycle. `src/surfaceStart.ts` (#1272) says
    which start is `init()` and which `recover()`, mounts a fresh canvas for
    each (`<For>` over its number: a keyed `<Show>` over a comparison never
    makes a new one) and tells the host `onStarted` / `onStartFailed`. The
    shell has its own canvas (`EditorCanvas`); the page that runs this one is
    `?test=editor-surface` (`ts/src/harness/surface-host.tsx`).
  - `src/EngineProvider.tsx` — Solid context + `useEngine()`.
  - `src/createEditorCommands.ts` — typed facade over `Engine.dispatch`.
    Every method maps 1:1 onto a `Command` variant in
    `crates/bridge/src/command.rs`. A place (`at`, `range`) goes on
    the wire only when the caller names one: without it the engine acts
    at its own live caret / selection (issue #964).
  - `src/createEditorState.ts` — Solid signals fed by a single
    `engine.subscribe(...)`. Exposes `selection`, `caret`, `rects`,
    `attrsAtCaret`, `attrsMixed`, `paragraphAlignment`,
    `paragraphDirection`, `selectionKind`, `canUndo`, `canRedo`,
    `stats`, `lastPaintMs`, `paintVersion`,
    `estimatedDocumentHeight`, `renderer`; the recovery / honesty
    signals `lastRecovery` + `recoveryNotices()` / `recoveryDegraded()`
    (issue #315), `checkpointState` (`Event::CheckpointState`, #390),
    `lastError` (every `Event::Error`, #364), `lastSaveNotes` (the writer's
    repairs on `Event::DocumentSaved.notes`, #485 — worded by
    `saveNotices()` / `describeSaveNote()`, shown by `RecoveryBanner` as a
    `save-notes` notice, mirrored in the Dev HUD "Last save" row),
    `lastExportNotes` (what a PDF export or print left out, #190, worded by
    `exportNotices()`); the page counter's `pageCount` (`laid`, and whether
    that is all of them) + `caretPage` (#850: the ENGINE says it,
    `SELECTION_CHANGED.caret_page`; worked out here from a rectangle and the
    pages of the last paint it was wrong for a moment at every zoom); `paragraphSpacing` (#815: the
    selected paragraphs' own space before / after in pt, a side `undefined`
    when they differ); and the font read-back
    `resolvedFonts` / `fontSource` / `slotFormats` / `caretFontSlot`
    (#423, #420); `caretRevealSeq` (bumps on a keyboard / programmatic
    caret move — `SELECTION_CHANGED.reveal_caret`, classified by
    `bridge::CommandMeta::reveals_caret`, never a pointer gesture) and
    the shared `commentHighlights` (`Event::CommentHighlights`, #387);
    `documentRevision` (#845: moves whenever the document's text may have
    changed, another document or a recovery included: what a pane that
    shows something derived from the document asks again on);
    the shared `styleGallery` (issue #658: the reply to
    `cmd.getStyleGallery()`, cleared when a document opens / closes / is
    recovered; `@nge/ui` `StylesDropdown` renders it through the pure
    `styleMenuModel.ts` — the ENGINE orders, filters and names the
    styles, `engine::style_gallery`).
    What a user is told of `pageCount` goes through `documentPages` (#1475):
    a zoom lays out less of the document and changes no page, so the engine
    goes on to say how many there are (`total`); `complete` is about what is
    laid out now.
    A new engine event field lands here as one more signal, never as a
    second `subscribe`.
  - `src/createCaretReveal.ts` + `src/caretReveal.ts` — issue #387:
    scroll the host viewport minimally (with a margin) so the caret
    stays visible after keyboard navigation and typing; the host maps
    the device-px caret to its scroll content (`EditorSurface` does it
    for its one canvas, the reference shell's `CaretReveal` per page
    card). Issue #486: the reveal is a *consequence* of an earlier input
    and must never undo a later user scroll — it scrolls in the same
    task as the selection event when `caretBox` can place the caret (a
    frame/timer pass only re-checks a late-settled layout or places a
    caret that had no geometry yet), and stands down when
    `src/revealIntent.ts` (`ScrollIntentLedger`, DOM-free) saw a user
    scroll intent after the command was SENT (`wheel`, `touchmove`, a
    scrollbar press, a key on the scroller; the client's optional
    `EngineClientLike.lastSelectionMoveSentAt` says when) or a `scroll`
    event that is not the echo of the reveal's own write (its write is
    marked, never mistaken for the user's). A pointer click is
    `reveals_caret: false` — a race spec for this needs a keyboard /
    `SET_SELECTION` move (`ts/e2e/caret-reveal-intent.spec.ts`).
    Issue #557: `createEditorState` bumps `caretRevealSeq` only when the
    caret MOVED (`caretReveal.ts` `caretMoved`: another rect or story, or
    a new `document_revision`), so a key that leaves the caret in place
    never scrolls (`ts/e2e/caret-extent.spec.ts`).
    Issue #845: `caretBox` marks its answer `estimated` while the caret's
    own page card is not mounted (a jump past the laid-out pages is
    answered before its cards exist, and every card in between rounds), and
    the reveal is repeated after each paint until it is not
    (`ts/e2e/find-replace.spec.ts`, the slowed-down "far below" case).
    Issue #1092: **a jump to a place shows it near the top**
    (`placeTopScroll`, measured in Word for the web), wherever it stood
    before. Whoever sends `GO_TO_PLACE` does it with `goToPlace(engine, …)`
    (`cmd.goToPlace` is that), which tells the reveal; a comment, a note, a
    change and a match of Find are looked at, not read on from: they keep
    the smallest scroll. e2e: `ts/e2e/jump-near-top.spec.ts`.
    Issue #1451: text that an EDIT leaves selected (`revealsSelection`: an
    Undo after Ctrl+A and Bold, a sort) is shown as a selection, not by its
    far end: a view that shows a line of it stays (`selectionBox`). A key
    that selects goes to the caret.
  - `src/createZoomAnchor.ts` + `src/zoomAnchor.ts` — issue #312: a zoom
    keeps the caret (when its centre is in view, else the viewport centre)
    where it is. ONE trigger: `createEditorCommands().setZoom` calls
    `beginZoomAnchor(engine, scale)` before it dispatches, so every zoom
    control, the Fit-width mode and a host's own widget anchor alike (a raw
    `SET_ZOOM` dispatch is a test hook and does not). A host that scrolls
    mounts `createZoomAnchor({ viewport, caretBox, pages })` once (the
    shell's `ts/src/components/ZoomAnchor.tsx`; `caretBox` is the same
    mapping the caret reveal uses, `pages` the MEASURED page cards in
    scroll-content px). `EditorSurface` mounts its own (#622,
    `surfaceMap.ts`; `anchorZoom={false}` turns it off). The anchor is a document position - page card +
    distance below it at 100 % + viewport offset (`zoomAnchor.ts`, pure,
    unit-tested) - and is put back after the zoom's repaint, told by the
    page geometry on `PAINTED` (a zoom repaint keeps `PAINTED.version`), then
    once more a frame later; a chain of requests shares one anchor until
    the last zoom asked for has painted. A time limit on a paint counts from
    the engine's REPLY (#1112): it lays the pages out before it answers.
    `SET_ZOOM` is a `VIEW` command
    (`reveals_caret: false`), so the #387 / #557 caret reveal never fires
    for a zoom. e2e: `ts/e2e/zoom-anchor.spec.ts`.
  - `src/pageWidth.ts` — issue #737: `createEditorState().pageWidthAt100()`
    is page 0's width in CSS px at 100 % zoom (A4 portrait 793.73),
    `PAINTED.page_widths[0]` (device px) over the scale of THAT paint
    (`deviceRatioFor(zoom at receipt, dpr) × zoom`; the zoom reply fans out
    before its repaint's `PAINTED`, like the shell's `PageGeometry.ratio`).
    A host that needs "how wide is the page at 100 %" (the Fit-width mode)
    reads it - never `page card width ÷ zoom`: the card and the zoom signal
    are updated by different events and disagree for a moment after every
    zoom (the old Fit latched 162 % instead of 128 % that way). `@nge/ui`
    `fitWidth.ts` holds the pure fit (`fitZoomFor(viewportWidth,
    pageWidthAt100)`) and `FitRequestLedger` (the asks really in flight: each
    is dropped when its zoom lands or its dispatch settles, a new fit is
    compared with the zoom the engine will END on, a zoom nobody asked for
    ends the mode). What the other controls ask for goes out one by one
    (`zoomAsks.ts`, #1366): "+" and "-" count from the zoom asked for last, not
    from the one shown. e2e: `ts/e2e/zoom-sync.spec.ts` holds every `PAINTED`
    (wrap `__engineClient.subscribers`) to open the stale window on purpose.
  - `src/types.ts` — re-exports every bridge type from the wasm-pack
    output plus the `EngineClientLike` + `EngineClientSnapshots`
    interface contracts. **Single point of coupling** to
    `crates/engine-wasm/pkg/engine_wasm.js`.
- **Framework:** Solid.js (`createSignal`, `createEffect`, `onCleanup`,
  `<Show>`, `<For>`, `<Portal>`). No React patterns.
- **Surface discipline:**
  - Add a new bridge variant → extend `createEditorCommands` with a
    typed method. Do not let downstream UI assemble raw `Command`
    objects (the escape hatch `cmd.raw(...)` exists for emergencies).
  - Add a new event field → extend `createEditorState` with a signal.
    UI never calls `engine.subscribe` directly.
  - Never read `state.selection()` to say where a command goes: it is one
    reply behind the engine.

## `@nge/ui` — default UI components

- **Strict CSS namespace:** every selector starts with `.nge-`. Theme
  variables on `:root` / `.nge-root` (e.g. `--nge-color-bg`,
  `--nge-color-text`, `--nge-color-primary`, `--nge-color-danger`,
  `--nge-color-warning`, `--nge-space-1..5`, `--nge-radius-sm/md/lg`,
  `--nge-shadow-sm/md/lg`, `--nge-z-overlay/popover/hud`,
  `--nge-toolbar-height`, `--nge-sidebar-width`).
- **Per-component `.css` sibling** imported from the `.tsx`. Component
  CSS extends the theme — never hard-codes colours, radii, or font
  stacks.
- **`theme.css` is loaded by `@nge/ui` itself, before every component**
  (`src/index.ts`): the shared looks (`Shell.css`, `Menu.css`) come first,
  a component's sheet after them. The ribbon and its rules:
  `.claude/rules/ribbon.md`.
- **Zero Tailwind. Zero Shadcn. Zero MUI / Chakra / Mantine / Radix.**
  Native HTML elements + scoped CSS only. Modals via
  `solid-js/web` `<Portal>` to escape the canvas z-index context.
- **Component pattern:**
  ```tsx
  import { createEditorCommands, createEditorState } from '@nge/core';
  import './MyControl.css';
  export const MyControl: Component = () => {
      const cmd = createEditorCommands();
      const state = createEditorState();
      const ready = () => state.selection() !== undefined;
      return (
          <button class="nge-btn nge-my-control"
                  disabled={!ready()}
                  onClick={() => void cmd.someAction()}>...</button>
      );
  };
  ```
- **Menus have ONE primitive (issue #682).** A `role="menu"` popup is built
  on `createMenu()` (`packages/ui/src/createMenu.ts`; the key decisions are the
  pure, unit-tested `menuNav.ts`): spread `menu.trigger` on the trigger button
  and `menu.list` on the list, render the list under `<Show when={menu.open()}>`,
  and close from an item with `menu.close()`. It owns `aria-haspopup` /
  `aria-expanded` / `aria-controls`, focus into the list on open (checked item,
  else the first enabled one), the roving `tabindex`, Up / Down / Home / End
  (disabled items skipped, and a button beside an item, `data-nge-beside`, whose
  list the forward arrow opens from the item: `StyleRow`), Escape (this menu; focus back to who had it: the trigger, or the
  document when the mouse opened it, #1155), Tab
  (whole tree, focus to the root trigger, Tab continues), submenus
  (`createMenu({ parent })`: forward / back arrow, mirrored in RTL) and the
  outside-press dismissal. Never re-add `onMouseLeave` or a `focusout` close
  (the shell's hidden input re-grabs focus on `pointerup`, before an item's
  click) and never hand-roll `aria-expanded` / Escape on a menu. A popover of
  mixed controls is not a menu: `createPopover()` (`role="dialog"`, an
  `aria-label` of yours).
  A menu that no button opens says `free` (its name, who gets the keys back);
  `place` puts a list anywhere but under its button.
  A modal's focus trap is `createFocusTrap` (`focusTrap.ts`), shared by
  `Dialog` and `TrapOverlay` (issue #683: focus seeds on "Reload engine", no
  Escape binding on a crash overlay). A group of radio buttons is one stop
  there, entered at the chosen one (#1371). When it closes, the keys are the
  document's, whoever opened it (#1444); only a box somebody was writing in and a
  dialog below get them back (`getsKeysBack`). e2e: `ts/e2e/menu-keyboard.spec.ts`.
  An OK that waits for the engine goes through `createAnswer` (`dialogAnswer.ts`):
  from the press on the keys are the document's already (`lendKeys`), and what is
  typed goes behind what OK said, or to nobody when the dialog has to stay
  (#1493). e2e: `ts/e2e/typing-behind-dialog.spec.ts`.
  A press beside a `Dialog` closes it only until something was entered in it
  (issue #1164).
- **A number is typed into one of four boxes (issues #979 / #1346):**
  `NumberField` (the dialog hears every number), `CountField` (a whole number
  as text, read at OK), `MeasureField` (a length, read when the box is left),
  `ToolbarNumber` (the ribbon). What is typed stays as it is until it is read,
  and what is none gets a sentence: never `value` with `onInput` on a number
  box, and always `data-nge-typed` (`ts/src/number-boxes.test.ts`).
- **The menu of the page (issues #1185 / #1167)** is `PageMenu.tsx`: the right
  button, the Menu key, Shift+F10 and a held finger. Which rows a place has is
  the pure `pageMenuModel.ts`; a row is a `MenuRow` whose `why()` is the reason it is
  grey, never one that does nothing. It opens behind the engine's answer to the
  press, so its rows are about the place one sees; keys typed before it is there
  are replayed into it, not into the document, and a press elsewhere takes it
  back. Outside a page and in every box one types into the browser's own menu
  stays. A new kind of place is a name in `PageMenuRow`, a row, and a case in
  `ts/e2e/page-menu.spec.ts`. The rows about a note ask for the marks beside the
  caret (`marksBesideCaret.ts`), as their commands do; a press on the second of
  two marks puts the caret behind it (#1340).
- **Colour tokens that carry text are text-grade (issue #684).**
  `--nge-color-warning` / `-success` / `-accent-ins` are fill and border
  colours (about 3.2 : 1 on white). Text uses `--nge-color-warning-text` /
  `--nge-color-success-text`, a solid amber fill under white text uses
  `--nge-color-warning-solid`, and a badge background is
  `--nge-color-warning-tint`. `ts/src/theme-contrast.test.ts` computes
  the WCAG ratio of every pair from the hex values in `theme.css`, requires a
  declared role for every `--nge-color-*` token, and fails when a stylesheet
  sets `color` / `background` from a decor-only token.
- **Logical CSS properties only (issue #685).** Shelf stylesheets use
  `inset-inline-start/end`, `margin-/padding-inline-*`, `border-inline-*`,
  `border-start-end-radius`, `text-align: start/end`, so a `dir="rtl"` host
  mirrors them. `left: 50%` centring and the Ruler's page-coordinate offsets
  are direction-neutral and stay physical.
- **Disabled states** must not visually disappear — `disabled` + reduced
  opacity + accessible `title` tooltip explaining why.
- **Review mode (issue #865).** A control whose change the engine refuses to
  make unrecorded (`CannotTrackChange`: a drop cap, a page number's line,
  #967) is closed while Track Changes is on, with `untrackedReason(state)`
  (`packages/ui/src/reviewGate.ts`) as its `title`, beside the
  `protectionGate`.
- **Document protection (issue #449).** A control that dispatches a command
  the open document's enforced `w:documentProtection` would refuse renders
  `disabled` with the reason as its `title`, never a live button that only
  answers with a `Protected` toast. ONE query decides:
  `createEditorState().protectionRefusal(...methods)` (`@nge/core`
  `protection.ts`) names the FACADE members the control calls and answers
  with the first refusal among the commands they dispatch
  (`FACADE_METHOD_COMMANDS`), asked of the generated `protectionAdmits`
  table (`bridge::ProtectionClass::admitted_by`) plus the one refinement a
  control can see (every non-exempt command is refused while a header /
  footer / note / text-box story is edited). Never restate the class table
  in TS. In `@nge/ui` wrap it with `protectionGate(state, 'member', ...)`
  (`packages/ui/src/protectionGate.ts`: `locked()` / `title(base)` /
  `refusal()`). `ts/src/protection-coverage.test.ts` fails when a shelf
  component calls a gated `cmd.<member>()` without naming it in a
  `protectionGate(` / `protectionRefusal(` call (a dialog is covered by its
  opener: `OPENED_BY` there). Keyboard paths (typing, shortcuts) still get
  the engine's refusal toast - they have no control to disable. e2e:
  `ts/e2e/protection-controls.spec.ts` (fixtures `readonly_protected.docx`,
  `comments_protected.docx`, `tracked_protected.docx`, from
  `format_docx::test_fixtures::protected_text_docx`).

## Honest UX — never ship Phantom UI

A control whose engine path is stubbed, missing, or partial must
visibly gate itself. The canonical pattern:

```tsx
<button
    class="nge-btn nge-feature__btn nge-feature__btn--disabled"
    type="button"
    disabled
    title="<Feature>: engine pending (<short reason>) — see backlog"
    onClick={() => void cmd.someAction()}  // still dispatches so the
                                            // ERROR banner / FileMenu
                                            // toast surfaces the gap
>
    <span>Label</span>
    <span
        class="nge-feature__badge"
        data-nge-command="SOME_COMMAND"
        data-nge-pending-issue="123"
    >
        Engine pending
    </span>
</button>
```

Issue #342 — the two `data-nge-*` attributes are mandatory on every badge:
`tools/parity` checks them against `crates/bridge/src/meta.rs` (the command
must be `Partial { issue: 123 }` or `Stub { issue: 123 }` there) and fails
CI on a bare "Engine pending" text, a stale badge, or a stub exposed
without one.

The matching CSS chip:

```css
.nge-feature__badge {
    padding: 2px 6px;
    background: var(--nge-color-warning-tint);
    border: 1px solid var(--nge-color-warning);
    color: var(--nge-color-warning-text); /* >= 4.5 : 1 - issue #684 */
    border-radius: 999px;
    font-size: 10px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
}
```

Every "engine pending" badge **must** have a matching GitHub issue
filed via the `gh-issue-logger` skill. JSDoc on the component
references the issue by number or title.

## Reference implementations

When unsure, copy the existing shape:

- **Ribbon button with a list:** `UnderlineStyleDropdown.tsx`,
  `OrientationMenu.tsx`; **with a box of controls:** `SymbolPicker.tsx`,
  `WordCountButton.tsx` (`createPopover.ts`).
- **A group of ribbon buttons:** `ParagraphControls.tsx`,
  `ReviewControls.tsx`; its place is `EditorRibbon.tsx`.
- **Right-rail read-only data view:** `TrackChangesSidebar.tsx`,
  `CommentsRail.tsx`.
- **Modal dialog:** `Dialog.tsx` (the primitive) +
  `CellPropertiesDialog.tsx`, `PageSetupDialog.tsx`.
- **Engine-pending pattern:** the inline snippet in "Honest UX" above; no
  control needs it at the moment.
- **Pinned bottom strip:** `StatusBar.tsx`.
- **Crash overlay via Portal:** `TrapOverlay.tsx` (focus-trapped, issue #683).
- **Pane with a conversation of its own with the engine:** `findSession.ts`
  (the state machine, no DOM, unit-tested against a scripted port) +
  `NavigationPane.tsx` (the DOM) + `navigationModel.ts` (its words). A
  per-page overlay reads the session, never `createEditorState()`: a long
  document has hundreds of them (`FindHighlights.tsx`, issue #845).
- **Menu / submenu / menu-button keyboard model:** `createMenu.ts`
  (`StylesDropdown.tsx`, `FileMenu.tsx` for nested submenus).

## Migration anchor — `ts/src/sdk-bridge.tsx`

The concrete `EngineClient` (worker spawn + RPC + IndexedDB event log)
still lives at `ts/src/engine/engine-client.ts`. `sdk-bridge.tsx`
casts it to `EngineHandle` and wires it into `EngineProvider`. New
components mount inside the `SdkShelf` JSX. The eventual move of
`EngineClient` into `@nge/core` is a separate refactor — until then,
treat `sdk-bridge.tsx` as the single integration seam.
