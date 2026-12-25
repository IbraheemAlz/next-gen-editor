#!/usr/bin/env node
/* The bold and italic files the editor's families still lack (issue #474).
 *
 *     node tools/style-fonts/take.mjs /usr/share/fonts
 *     cargo test -p harness-fonts
 *
 * Looks for them under the folders given, copies what it finds beside the
 * regular faces and writes the `styles` rows of `ts/public/fonts.json`. It
 * downloads nothing: what is missing is named, with the place it is published
 * at. The test then holds each file to its family: the name, the weight, the
 * height of a line, every character of the regular face. A file of another
 * version than the regular one fails there; take both from one place then.
 *
 * Say in `THIRD-PARTY-NOTICES.md` ("Bold and italic faces") where a file is
 * from. The licence of each family lies in `ts/public/fonts/licenses/`. */
import { copyFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const PUBLIC = fileURLToPath(new URL('../../ts/public/', import.meta.url));
const three = (name) => ({
    bold: `${name}-Bold.ttf`,
    italic: `${name}-Italic.ttf`,
    bold_italic: `${name}-BoldItalic.ttf`,
});

/** By family: its files, and where they are published. */
const WANTED = {
    carlito: [three('Carlito'), 'https://github.com/googlefonts/carlito, Ubuntu: fonts-crosextra-carlito'],
    caladea: [three('Caladea'), 'https://github.com/huertatipografica/Caladea, Ubuntu: fonts-crosextra-caladea'],
    amiri: [three('Amiri'), 'https://github.com/aliftype/amiri/releases/tag/1.002, Ubuntu: fonts-hosny-amiri'],
    gelasio: [three('Gelasio'), 'https://github.com/SorkinType/Gelasio (fonts/ttf)'],
    /* There is no italic of it. */
    selawik: [{ bold: 'selawkb.ttf' }, 'https://github.com/microsoft/Selawik/releases/tag/1.01'],
    'scheherazade-new': [
        { bold: 'ScheherazadeNew-Bold.ttf' },
        'https://github.com/silnrsi/font-scheherazade/releases/tag/v4.500',
    ],
};

const folders = process.argv.slice(2);
if (folders.length === 0) {
    console.error('usage: node tools/style-fonts/take.mjs <folder with fonts>...');
    process.exit(2);
}
const here = new Map(
    folders
        .flatMap((folder) =>
            readdirSync(folder, { recursive: true, withFileTypes: true })
                .filter((entry) => !entry.isDirectory())
                .map((entry) => join(entry.parentPath, entry.name)),
        )
        .map((path) => [basename(path).toLowerCase(), path]),
);

const manifest = join(PUBLIC, 'fonts.json');
let text = readFileSync(manifest, 'utf8');
for (const [id, [files, from]] of Object.entries(WANTED)) {
    const row = JSON.parse(text).fonts.find((font) => font.id === id);
    if (row.styles) continue;
    const missing = Object.values(files).filter((name) => !here.has(name.toLowerCase()));
    if (missing.length > 0) {
        console.log(`${row.label}: ${missing.join(', ')} not found; published at ${from}`);
        continue;
    }
    const styles = Object.entries(files).map(([style, name]) => {
        copyFileSync(here.get(name.toLowerCase()), join(PUBLIC, 'fonts', name));
        return `"${style}": "fonts/${name}"`;
    });
    const line = text.split('\n').find((l) => l.includes(`{ "id": "${id}",`));
    const end = line.lastIndexOf(' }');
    const added = `${line.slice(0, end)},\n      "styles": { ${styles.join(', ')} }${line.slice(end)}`;
    text = text.replace(line, () => added);
    console.log(`${row.label}: taken`);
}
JSON.parse(text);
writeFileSync(manifest, text);
