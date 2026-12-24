/* Issue #449 - "no control may be left enabled that only produces a refusal
 * toast". A static audit of the `@nge/ui` shelf: every facade member a
 * component calls (`cmd.<member>(`) whose commands the engine's protection
 * gate does not always admit (`protection` class other than `exempt`) must
 * be named in a `protectionGate(state, ...)` / `protectionRefusal(...)`
 * call of the same component - or the component is a dialog whose OPENER
 * names it. A new control that dispatches a gated command without asking
 * the one protection query fails here, not in a user's toast.
 *
 * Source scan on purpose (the vitest harness has no DOM): the shelf's JSX
 * is the thing under audit. */
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { commandMeta, PROTECTION_ADMITS, protectionAdmits } from '@nge/core/command-meta';
/* The facade map is types-only at runtime (no Solid), so it loads under the
   node-environment harness; `@nge/core`'s index would pull the JSX in. */
import { FACADE_METHOD_COMMANDS } from '../../packages/core/src/facadeMap';

const UI_DIR = fileURLToPath(new URL('../../packages/ui/src/', import.meta.url));

const read = (file: string): string => readFileSync(`${UI_DIR}${file}`, 'utf8');

/** Components whose controls are reached only through an OPENER that is
 *  itself gated: the dialog is the opener's, so the opener must name every
 *  member the dialog calls. */
const OPENED_BY: Record<string, string> = {
    'AltTextDialog.tsx': 'PictureTabTools.tsx',
    'CellPropertiesDialog.tsx': 'TableContextMenu.tsx',
    'ChartDataDialog.tsx': 'ChartDataButton.tsx',
    'ColumnsDialog.tsx': 'ColumnsMenu.tsx',
    'ConvertNotesDialog.tsx': 'NoteOptionsButton.tsx',
    'DropCapDialog.tsx': 'DropCapMenu.tsx',
    'FontDialog.tsx': 'FontPickers.tsx',
    'InsertTableDialog.tsx': 'InsertTableButton.tsx',
    'LineNumbersDialog.tsx': 'LineNumbersMenu.tsx',
    'LinkDialog.tsx': 'LinkButton.tsx',
    'ListStartBox.tsx': 'ListFormatMenus.tsx',
    'NewStyleDialog.tsx': 'StylesDropdown.tsx',
    'NoteOptionsDialog.tsx': 'NoteOptionsButton.tsx',
    'PageNumberingDialog.tsx': 'PageNumbersMenu.tsx',
    'PageSetupDialog.tsx': 'LayoutControls.tsx',
    'ParagraphBordersDialog.tsx': 'LayoutControls.tsx',
    'SortDialog.tsx': 'SortButton.tsx',
    'SplitCellsDialog.tsx': 'TableLayoutButton.tsx',
    'StyleEditDialog.tsx': 'StyleRow.tsx',
    'TablePropertiesDialog.tsx': 'TableLayoutButton.tsx',
    'TableToTextDialog.tsx': 'TableLayoutButton.tsx',
    'TextToTableDialog.tsx': 'InsertTableButton.tsx',
};

/** The facade members a component calls through `cmd.<member>(`. */
function calledMembers(source: string): string[] {
    const found = new Set<string>();
    for (const m of source.matchAll(/\bcmd\.([A-Za-z]+)\(/g)) {
        if (m[1] !== undefined) found.add(m[1]);
    }
    return [...found].sort();
}

/** The members each protection query in `source` asks about. */
function queries(source: string): string[][] {
    return [...source.matchAll(/protection(?:Gate|Refusal)\(([^)]*)\)/g)].map((call) =>
        [...(call[1] ?? '').matchAll(/['"]([A-Za-z]+)['"]/g)].map((name) => name[1] ?? ''),
    );
}

/** Does `source` name `member` as an argument of a protection query? */
function asksAbout(source: string, member: string): boolean {
    return queries(source).some((members) => members.includes(member));
}

/** Does a document protected in `mode` refuse one of the commands of `member`? */
function isRefused(mode: string, member: string): boolean {
    const target = (FACADE_METHOD_COMMANDS as Record<string, unknown>)[member];
    if (!Array.isArray(target)) return false;
    return target.some((type: unknown) => !protectionAdmits(mode, String(type)));
}

/** A member is gated when ANY of its commands is not always admitted. */
function isGated(member: string): boolean {
    const target = (FACADE_METHOD_COMMANDS as Record<string, unknown>)[member];
    if (!Array.isArray(target)) return false;
    return target.some((type: unknown) => commandMeta(String(type)).protection !== 'exempt');
}

const files = readdirSync(UI_DIR).filter((f) => f.endsWith('.tsx'));

describe('the @nge/ui shelf asks the protection query for every gated command (#449)', () => {
    it('finds the shelf', () => {
        expect(files.length).toBeGreaterThan(30);
        expect(files).toContain('FormatToggle.tsx');
    });

    it('every cmd.<member>() a component calls is exempt, or named in its protection query', () => {
        const missing: string[] = [];
        for (const file of files) {
            const source = read(file);
            const owner = OPENED_BY[file];
            const asker = owner === undefined ? source : read(owner);
            for (const member of calledMembers(source)) {
                if (!(member in FACADE_METHOD_COMMANDS)) continue;
                if (!isGated(member)) continue;
                if (!asksAbout(asker, member)) {
                    missing.push(
                        `${file}: cmd.${member}() is refused by some protection modes but ` +
                            `${owner ?? file} never passes '${member}' to protectionGate / protectionRefusal`,
                    );
                }
            }
        }
        expect(missing).toEqual([]);
    });

    /* A query with several members is refused as soon as one of them is: one
       command that nothing records locked the whole menu of breaks and the
       table button in a document for tracked changes (#814). */
    it('no command is locked because of another one of its control', () => {
        const mixed: string[] = [];
        let several = 0;
        for (const file of files) {
            for (const members of queries(read(file)).filter((m) => m.length > 1)) {
                several += 1;
                for (const mode of Object.keys(PROTECTION_ADMITS)) {
                    const refused = members.filter((member) => isRefused(mode, member));
                    if (refused.length === 0 || refused.length === members.length) continue;
                    mixed.push(
                        `${file}: ${mode} refuses ${refused.join(', ')}, and with it the rest of ` +
                            `protectionGate(${members.join(', ')}); ask about it on its own`,
                    );
                }
            }
        }
        expect(mixed).toEqual([]);
        expect(several).toBeGreaterThan(10);
    });

    it('knows which members are gated (the audit is not vacuous)', () => {
        for (const member of [
            'toggleFormatting',
            'setFontSize',
            'insertTableAtCaret',
            'insertImageAtCaret',
            'insertComment',
            'setParagraphAlign',
        ]) {
            expect(isGated(member), member).toBe(true);
        }
        for (const member of ['undo', 'setZoom', 'saveDocument', 'setSelection', 'exitHeaderFooter']) {
            expect(isGated(member), member).toBe(false);
        }
        /* The scan sees the controls the issue names. */
        expect(calledMembers(read('FormatToggle.tsx'))).toContain('toggleFormatting');
        expect(calledMembers(read('FontPickers.tsx'))).toContain('setFontSize');
        expect(calledMembers(read('InsertTableButton.tsx'))).toContain('insertTableAtCaret');
        expect(calledMembers(read('InsertImageButton.tsx'))).toContain('insertImageAtCaret');
    });

    it('every dialog opener is itself a gated component', () => {
        for (const [dialog, opener] of Object.entries(OPENED_BY)) {
            expect(files, dialog).toContain(dialog);
            expect(read(opener), `${opener} opens ${dialog}`).toMatch(/protectionGate\(/);
        }
    });
});
