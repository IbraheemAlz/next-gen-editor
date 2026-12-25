---
description: The interface in English and Arabic (issue #454) - which words go through `t`, where, and what mirrors.
paths:
  - "packages/ui/src/**"
  - "packages/core/src/i18n*.ts"
  - "packages/core/src/arabic.ts"
  - "ts/src/components/**"
  - "ts/src/interface-words*"
  - "ts/e2e/arabic-interface.spec.ts"
---

# The language of the interface

- **Every word a person reads goes through `t('the English text')`** (`@nge/core`; in `@nge/ui` from `./language`). The English is the key, `packages/core/src/arabic.ts` the one table. `ts/src/interface-words.test.ts` walks the sources and fails with the list of what goes past `t` and of what has no Arabic. After a merge that brings new words: run it, wrap, add the lines.
- **Whole sentences with `{places}`, never glued pieces**: Arabic orders and inflects differently. `tn` counts (the table has the forms one / two / few / many / other), `tList` joins, `tParts` puts elements into the places, `tEngine` translates what the engine said (`ENGINE_ARABIC`: announcements, refusals, Word's names of styles). An English text with two meanings ("Shape", the noun and the verb) needs two English texts.
- **Translate where the word is drawn.** A component's body, a `For` row and a module's constants run ONCE: `const label = t('…')` there keeps the language of that moment. A table of words stays English and its row is drawn with `t(row.label)`; what a function returns or passes on is translated on the spot. Nothing compares with a translated text.
- **Not translated:** what goes into the document (caption labels, watermarks, the author), names of fonts and paper sizes, keys, `value`s, and what only developers see. An engine message without an entry is shown in English.
- **The words are Microsoft's** (تخطيط, رأس الصفحة, إلغاء الأمر ...), short on buttons; "…" stays "…"; digits are Latin, dates come from `Intl` with `interfaceLocale()`. In an Arabic sentence `t` isolates the values itself (U+2068 / U+2069); the English one never has isolates.
- **Direction:** `language.ts` sets `lang`, `dir` and `data-nge-language` on `<html>`. Style sheets use logical sides (`margin-inline-start`). What is measured on the page (overlays, handles, ruler) is physical, from the page's own corner, in both languages; only words in it follow the interface. An icon that points somewhere joins `MIRRORED` in `icons.tsx`, unless it shows the page or the text. What is called left or right keeps its picture and its side. "Each text takes the direction of its own letters" (`ribbon.md`) is for English words in a right-to-left host: `data-nge-language="ar"` switches it off.
- **Arabic letters reach further below the line than Latin ones.** A line cut at its end says `overflow-x: clip` (with `min-width: 0` in a flex box), never `overflow: hidden`: that turned "عادي" into "عادى".
- **The interface is in Cairo in both languages** (the owner's choice, 2026-12-25): `--nge-font-ui`, set by the shell in `ts/src/styles/editor.css`
  with an own `@font-face` whose line is as high as a system font's; `@nge/ui`'s `theme.css` stays neutral. Never name `system-ui` in a style of the editor.
- `arabic-interface.spec.ts` opens every tab, menu and dialog in Arabic at two widths and names what is English, cut off, covered or outside the window. What opens in another way needs a step there. All other specs run in English.
