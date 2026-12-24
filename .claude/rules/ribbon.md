---
description: The ribbon (issue #863) - where a control goes, how it fits, menus and boxes, colours, specs.
paths:
  - "packages/ui/**"
  - "ts/src/components/EditorRibbon.tsx"
  - "ts/src/sdk-bridge.tsx"
  - "ts/e2e/**"
---

# Ribbon rules

- **Which control stands where is ONE file, `ts/src/components/EditorRibbon.tsx`**, after Word for the web. A new control is a component of its own beside its nearest relative: in the group when it is used daily, in the group's `more` (behind "…") when it is not; `keep` says which group stays whole the longest. Never a row, a bar or a floating button beside the ribbon.
- **Widths are measured, there are no breakpoints** (`ribbonModel.fitGroups`): a group's `more` goes behind "…" first, then the words of all buttons, then whole groups behind one button each, lowest `keep` first; then a second line. A group's DOM never moves and closed tabs stay mounted, so a component keeps its keys, dialogs and state wherever its button is.
- A button is `nge-btn` with `<Icon name>` and, where Word has a word, `<span class="nge-btn__word">` (when it is dropped it stays the name). A button without a word needs an `aria-label`; a tooltip with a key takes it from `withShortcut`. Icons are `icons.tsx` (a box of 20, `currentColor`), no emoji and no letters as icons.
- **A click never takes the focus or the selection from the document.** `Ribbon` prevents it for everything but boxes one types into and the buttons of a box that has the focus already. A control hands the focus back with `focusEditorInput()`. What stands in a box applies on the press that leaves it (`leaveOnPress.ts`; `ToolbarNumber` has it built in), or the paragraph clicked would get it.
- **Two kinds of popups, one primitive each:** a list of commands is `createMenu()` (`role="menu"`), a box of mixed controls `createPopover()` (`role="dialog"` + `aria-label`). Both stay inside the window (`keepInWindow`), and Escape closes the innermost open one wherever the focus is, before it means anything to the document. Their looks are shared (`Menu.css`: `nge-menu*`, `nge-popover`, `nge-split`); a component's own sheet holds only what is special.
- A group's "…" box closes after a command and stays for a switch (`aria-pressed`), a button with a list of its own and one with `data-nge-again` (pressed again and again, like the indent steps).
- **A contextual tab** (`<RibbonTab when>`) appears without opening itself; when its selection ends, Home opens. The host's object selection (picture, shape) is passed in; there is no copy of it in `@nge/ui`.
- **Only the tabs (issue #1065):** the switch at the end of the row (on a phone, in the line of File), Ctrl+F1 or a double click on a tab. Then a tab brings its row over the page, and it goes with a command, a press or a key in the document, or Escape (`ribbonRow.ts`); what keeps a "…" box open (a switch, a list, a box) keeps the row too. `aria-selected` is the tab whose row SHOWS: none in this state, so `openTab` works in both. A popup closes with the row it hangs from (`popupHost.ts`).
- **What the browser keeps** goes through `browserStore.ts` (`nge.theme`, `nge.ruler`, `nge.ribbon` local; `nge.review-pane` for the session). The column with comments and changes follows `reviewPane.ts`: closed until it holds something, then the user's choice; its lists `report()` how much they hold.
- **A notice about the document is a bar of its own under the ribbon** (`Shell.css`, grid area `notice`), never a box over the page or over a button: the `RecoveryBanner` lay over the header area and took its double-click. It has no `z-index`, so the ribbon's menus open over it.
- **Two sets of colours, `theme.css`** (`data-nge-theme`); the page stays white. Never a literal colour: text on a solid primary / danger / warning fill is `--nge-color-on-primary`. `ts/src/theme-contrast.test.ts` checks both sets; a new token needs a role there.
- **In a right-to-left host the interface mirrors, its English words do not** (`theme.css`, `:dir(rtl)`): each text takes the direction of its own letters ("48 words"), lines begin at the host's side (`--nge-text-start`). Words of the document name their `dir`, a message of the host page `dir="auto"`. The rule is on `.nge-root` and on what a `Portal` puts beside it; `rtl-host-texts.spec.ts` measures whatever opens. Look at it with the direction set BEFORE the boot and in a real window: headless Chrome hides scroll bars.
- `index.ts` loads `theme.css` (and with it `Shell.css`, `Menu.css`) FIRST, so a component's sheet wins at equal weight. The ribbon's own rules for "every button in a row" are written with `:where()` for the same reason.
- The status bar is for a writer: page, section (when there are several), words, protection, language, settings, the ONE zoom control. What changes while one types is `aria-live="off"`. The renderer and debugging values are shown only with the dev hooks (`useDebugSurfaces`).
- **A Playwright spec reaches a control through its tab:** `await openTab(page, 'Layout')`, or `await (await ribbonTool(page, 'Home', 'Superscript')).click()` for one that may stand behind "…" at the spec's width; never a click on a control whose tab nobody opened. `ribbon.spec.ts` checks every tab from 1440 to 360 px, both directions: nothing cut off, on top of another or out of reach.
- A control that names its command (`data-nge-command`) does so literally where it is used: `tools/parity` reads the source.
- `emoji.json` and `symbols.json` offer only what the shipped faces draw (`tools/harness-fonts/tests/{emoji,symbols}.rs`).
