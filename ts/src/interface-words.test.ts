/* Issue #454 - the interface speaks Arabic. Every word a source puts on the
 * screen comes through `t` (`@nge/core` `i18n.ts`), and every text that does
 * has its Arabic in `packages/core/src/arabic.ts`. A new control shows English
 * until then, and is listed here: wrap what is `bare`, add the lines printed
 * under "no Arabic" to the table.
 *
 * Source scan on purpose, like `protection-coverage.test.ts`: `interface-words`
 * reads the syntax tree. */
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { setInterfaceLanguage, tEngine } from '@nge/core';
import { ARABIC, ENGINE_ARABIC, type ArabicPlural } from '../../packages/core/src/arabic';
import { wordsOf } from './interface-words';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));

/** Sources nobody reads the words of: tools for developers, what runs without a
 *  window, and names of fonts. */
const NO_INTERFACE =
    /\.test\.|\.generated\.|^ts\/src\/harness\/|\/engine\.worker\.ts$|dev-hooks|interface-words|facadeMap|systemFamilies|\/DevHud\.tsx$|\/arabic(?:Shell)?\.ts$/;

/** What the client of the engine says is for the log, but for whole sentences:
 *  a failure the user is told of. */
const isForTheLog = (word: { file: string; text: string }): boolean =>
    word.file.startsWith('ts/src/engine/') && !/^\p{Lu}.*\.$/su.test(word.text);

/** Words that stay as they are, and why. */
const AS_THEY_ARE: Readonly<Record<string, readonly string[]>> = {
    /* What only the developers' build shows (`useDebugSurfaces`), and the
       languages' own names. */
    'packages/ui/src/SettingsMenu.tsx': [
        'Toggle Dev HUD',
        'English',
        'Vello',
        'Canvas2D',
        'Active renderer:',
        'Vello (WebGPU)',
        'Switch to',
        'Restarts the engine in place; the document, the selection and the undo history are kept. ' +
            'The next start uses the same renderer.',
        'Cross-origin isolated:',
        'yes',
        'no',
        'LANGUAGES',
        'RENDERERS',
    ],
    /* Papers, kinds of PDF and samples of numbers have one name everywhere. */
    'packages/ui/src/SizeMenu.tsx': ['PAGE_SIZES'],
    'packages/ui/src/FileMenu.tsx': ['PDF_CONFORMANCES'],
    'packages/ui/src/CaptionDialog.tsx': ['NUMBERS'],
    /* One letter on a button that says its word in Arabic. */
    'packages/ui/src/ParagraphBorderEditor.tsx': ['MARKS'],
    /* The place of a change in the engine's own terms, for developers too. */
    'packages/ui/src/revisionLocation.ts': ['up to block', 'table depth'],
    /* These go into the document, and faces have one name everywhere. */
    'packages/ui/src/WatermarkMenu.tsx': [
        'DO NOT COPY',
        'ممنوع النسخ',
        'Times New Roman',
        'Noto Naskh Arabic',
        'Scheherazade New',
        'PRESETS',
    ],
    /* What stands on the keys. */
    'packages/core/src/formatShortcuts.ts': ['Page Up', 'Page Down'],
    /* A style of the engine's, drawn through `tEngine`. */
    'packages/ui/src/styleMenuModel.ts': ['Default Paragraph Font'],
    /* Mistakes and faults for the console. */
    'packages/core/src/fetchFace.ts': ['the server stopped answering'],
    'packages/ui/src/documentRows.ts': ['The engine does not list'],
    /* How a colour is written, and the name of a font. */
    'packages/ui/src/CellPropertiesDialog.tsx': ['#RRGGBB'],
    'packages/ui/src/PageColorMenu.tsx': ['#RRGGBB'],
    'ts/src/emojiFaces.ts': ['NGE Emoji'],
    /* The text of the test server's first page. */
    'ts/src/App.tsx': ['Hello world مرحبا بالعالم'],
};

const files = ['packages/ui/src', 'packages/core/src', 'ts/src']
    .flatMap((dir) =>
        readdirSync(`${ROOT}${dir}`, { recursive: true, encoding: 'utf8' }).map(
            (file) => `${dir}/${file}`,
        ),
    )
    .filter((file) => /\.tsx?$/.test(file) && !NO_INTERFACE.test(file))
    .sort();

const said = files
    .flatMap((file) =>
        wordsOf(file, readFileSync(`${ROOT}${file}`, 'utf8')).map((word) => ({ file, ...word })),
    )
    .filter((word) => !isForTheLog(word));

const staysAsItIs = (word: { file: string; text: string }): boolean =>
    AS_THEY_ARE[word.file]?.includes(word.text) === true;

const formsOf = (entry: string | ArabicPlural): string[] =>
    typeof entry === 'string' ? [entry] : Object.values(entry);

const placesIn = (text: string): string[] => (text.match(/\{\w+\}/g) ?? []).sort();

describe('every word of the interface has its Arabic (issue #454)', () => {
    it('reads the sources', () => {
        expect(files.length).toBeGreaterThan(200);
        expect(said.filter((word) => word.how === 'translated').length).toBeGreaterThan(900);
    });

    it('draws no English that did not come through `t`', () => {
        const bare = said.filter((word) => word.how === 'bare' && !staysAsItIs(word));
        expect(bare.map((word) => `${word.file}:${word.line}: ${word.text}`)).toEqual([]);
    });

    it('translates where a text is drawn, not once at the start', () => {
        const frozen = said.filter((word) => word.frozen);
        expect(frozen.map((word) => `${word.file}:${word.line}: ${word.text}`)).toEqual([]);
    });

    it('knows the Arabic for each of them', () => {
        const missing = said.filter(
            (word) => word.how !== 'bare' && !word.one && !staysAsItIs(word) && !(word.text in ARABIC),
        );
        const lines = new Map(missing.map((word) => [word.text, `${word.file}:${word.line}`]));
        expect([...lines].map(([text, at]) => `${JSON.stringify(text)}: '', // ${at}`)).toEqual([]);
    });

    it('knows the Arabic for the names of the equations', () => {
        interface Named {
            name: string;
            title?: string;
            items?: Named[];
        }
        const file = readFileSync(`${ROOT}packages/ui/src/equations.json`, 'utf8');
        const { equations, structures } = JSON.parse(file) as Record<string, Named[]>;
        const names = [...equations!, ...structures!]
            .flatMap((one) => [one, ...(one.items ?? [])])
            .flatMap(({ name, title }) => (title === undefined ? [name] : [name, title]));
        expect(names.length).toBeGreaterThan(70);
        expect(names.filter((name) => !(name in ARABIC))).toEqual([]);
    });

    it('knows the Arabic for what the engine announces', () => {
        const dir = `${ROOT}crates/engine-wasm/src/`;
        const announced = readdirSync(dir)
            .filter((file) => file.endsWith('.rs') && !file.includes('tests'))
            .flatMap((file) =>
                readFileSync(`${dir}${file}`, 'utf8').split(/\.announce(?:_box)?\(/).slice(1),
            )
            /* The whole call: one sentence, or one for each case. */
            .flatMap((call) => [
                ...call.slice(0, call.indexOf(');')).matchAll(/"([A-Z][^"{}]+)"/g),
            ])
            .map((found) => found[1]!);
        expect(announced.length).toBeGreaterThan(50);
        expect(announced.filter((text) => !(text in ENGINE_ARABIC || text in ARABIC))).toEqual([]);
    });

    it('knows the Arabic for why text is not sorted or made a table', () => {
        const file = readFileSync(`${ROOT}crates/engine-wasm/src/text_table_commands.rs`, 'utf8');
        const why = file.slice(file.indexOf('fn refused('), file.indexOf('impl Engine'));
        const reasons = [...why.matchAll(/UnsupportedHere,\s*(?:format!\(\s*)?"([^"]+)"/g)].flatMap(
            ([, text]) => [...new Set(['converted', 'sorted'].map((what) => text!.replace('{what}', what)))],
        );
        expect(reasons).toHaveLength(8);
        expect(reasons.filter((text) => !(text in ENGINE_ARABIC))).toEqual([]);
    });

    it('knows the Arabic for what an old .doc could not give', () => {
        const report = readFileSync(`${ROOT}crates/format-doc/src/report.rs`, 'utf8');
        const [, lines] = /fn describe\([^{]*\{(.*?)\n {4}\}/s.exec(report)!;
        const said = [...lines!.matchAll(/"([^"]+)"/g)].map((found) =>
            found[1]!.replace(/\\\n\s*/g, ''),
        );
        expect(said.length).toBeGreaterThan(10);
        expect(said.filter((text) => !(text in ENGINE_ARABIC))).toEqual([]);
    });

    it('knows the Arabic for what the caret meets', () => {
        const source = readFileSync(`${ROOT}crates/engine-wasm/src/caret_reading.rs`, 'utf8');
        const [names, rest] = [source.slice(source.indexOf('fn haraka(')), source];
        const words = [
            ...[...names.matchAll(/=> "([^"]+)"/g)],
            ...[...rest.matchAll(/(?:words\(|=> )"([^"{}]+)"/g)],
        ].map((found) => found[1]!);
        expect(new Set(words).size).toBeGreaterThan(90);
        expect(words.filter((text) => !(text in ENGINE_ARABIC))).toEqual([]);
        setInterfaceLanguage('ar');
        const said = [
            'table with 1 row and 12 columns',
            'row 2, column 3',
            'heading 2',
            'capital A',
            '4 cells selected',
            '1 word selected',
            '120 words selected',
            '2 words',
        ].map(tEngine);
        setInterfaceLanguage('en');
        expect(said).toEqual([
            'جدول من صف واحد و12 عمودًا',
            'الصف 2، العمود 3',
            'عنوان 2',
            'حرف كبير \u2068A\u2069',
            'تم تحديد 4 خلايا',
            'تم تحديد كلمة واحدة',
            'تم تحديد 120 كلمة',
            'كلمتان',
        ]);
    });

    it('lists no exception that is gone', () => {
        const gone = Object.entries(AS_THEY_ARE).flatMap(([file, texts]) =>
            texts
                .filter((text) => !said.some((word) => word.file === file && word.text === text))
                .map((text) => `${file}: ${text}`),
        );
        expect(gone).toEqual([]);
    });

    it('is written in Arabic, with the places the English has', () => {
        const wrong: string[] = [];
        for (const [english, entry] of [...Object.entries(ARABIC), ...Object.entries(ENGINE_ARABIC)]) {
            const isPlural = typeof entry !== 'string';
            for (const text of formsOf(entry)) {
                /* "One page" and "two pages" need no number. */
                const places = placesIn(english).filter((p) => !isPlural || p !== '{n}');
                const given = placesIn(text).filter((p) => !isPlural || p !== '{n}');
                if (places.join() !== given.join()) wrong.push(`${english}: other places`);
                if (/ {2}/.test(text) || (text.trim() !== text && english.trim() === english)) {
                    wrong.push(`${english}: a space too many`);
                }
                /* The marks of Arabic text, where Latin ones would stand between
                   two of its words. */
                if (/\p{Script=Arabic}[,;?]/u.test(text)) wrong.push(`${english}: a Latin mark`);
                if (text !== english && !/\p{Script_Extensions=Arabic}/u.test(text)) {
                    wrong.push(`${english}: no Arabic in it`);
                }
            }
        }
        expect(wrong).toEqual([]);
    });

    it('has room for the dots under its letters where a line is cut at its end', () => {
        const dir = `${ROOT}packages/ui/src/`;
        const cut = readdirSync(dir)
            .filter((file) => file.endsWith('.css'))
            .flatMap((file) =>
                [...readFileSync(`${dir}${file}`, 'utf8').matchAll(/([^{}]+)\{([^{}]*)\}/g)]
                    .filter(([, , says]) => says!.includes('text-overflow:'))
                    .filter(([, , says]) => /(?<!text-)overflow(-y)?:/.test(says!))
                    .map(([, box]) => `${file}: ${box!.trim().split('\n').at(-1)}`),
            );
        expect(cut, 'say `overflow-x: clip`').toEqual([]);
    });
});
