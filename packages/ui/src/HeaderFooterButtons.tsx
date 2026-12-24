/**
 * Header and footer (Phase 3 #39, issues #70 / #74 / #863).
 *
 * `HeaderFooterButtons` — Insert > Header, Footer: the discoverable sibling of
 * the double-click in the margin, for the caret's page
 * (`Command::EnterHeaderFooter`; page 1 before the first paginated paint).
 * Entering resolves the band through §17.10.3 inheritance and edits the
 * resolved part in place; a part is only made when the whole chain is empty.
 *
 * `HeaderFooterTools` — the Header & Footer tab, while a band is edited:
 *   - "Link to previous" (`editingStory().linked`, Word's "Same as Previous"):
 *     unlinking forks a private part, relinking clears the slot. The first
 *     section has nothing in front of it;
 *   - "Different first page": the section's `<w:titlePg/>`; it may move the
 *     story to the first page's own part;
 *   - "Different odd & even": the document's `<w:evenAndOddHeaders/>`;
 *   - "Close" (Esc and a double-click in the dimmed body do the same).
 */
import { type Component } from 'solid-js';
import {
    bandOf,
    createEditorCommands,
    createEditorState,
    type EditorState,
    type HeaderFooterArea,
} from '@nge/core';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './HeaderFooterButtons.css';

/** The header or footer being edited, in one of its text boxes too (issue
 *  #162); a note and a text box of the body are stories as well (issue #80). */
export function editedBand(state: Pick<EditorState, 'editingStory'>) {
    const story = state.editingStory();
    const area = bandOf(story);
    return story && area ? { ...story, area } : undefined;
}

export const HeaderFooterButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const disabled = () => state.selection() === undefined;
    const enter = (area: HeaderFooterArea) =>
        void cmd.enterHeaderFooter((state.caretPage() ?? 1) - 1, area);

    return (
        <>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Edit header')}
                title={t("Edit the header of the caret's section (or double-click the top margin)")}
                disabled={disabled()}
                onClick={() => enter('Header')}
            >
                <Icon name="header" />
                <span class="nge-btn__word">{t('Header')}</span>
            </button>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Edit footer')}
                title={t(
                    "Edit the footer of the caret's section (or double-click the bottom margin)",
                )}
                disabled={disabled()}
                onClick={() => enter('Footer')}
            >
                <Icon name="footer" />
                <span class="nge-btn__word">{t('Footer')}</span>
            </button>
        </>
    );
};

export const HeaderFooterTools: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - opening a band to LOOK at it is exempt from protection, but
       its settings are refused by every mode. */
    const linkGate = protectionGate(state, 'setHeaderFooterLink');
    const titlePgGate = protectionGate(state, 'setTitlePage');
    const evenOddGate = protectionGate(state, 'setEvenOddHeaders');
    const band = () => editedBand(state);
    const linked = () => band()?.linked === true;
    const firstSection = () => band()?.section_index === 0;

    return (
        <>
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Link to previous section')}
                aria-pressed={linked()}
                data-active={linked()}
                title={linkGate.title(
                    t(firstSection()
                        ? 'The first section has no previous section to link to'
                        : linked()
                          ? 'The same as in the previous section: click to give this section its own'
                          : 'This section has its own: click to use the previous section’s'),
                )}
                disabled={!band() || (firstSection() && !linked()) || linkGate.locked()}
                onClick={() => void cmd.setHeaderFooterLink(!linked())}
            >
                <Icon name="link" />
                <span class="nge-btn__word">{t('Link to Previous')}</span>
            </button>
            <label
                class="nge-hf__check"
                title={titlePgGate.title(
                    t('The first page of this section has its own header and footer'),
                )}
            >
                <input
                    type="checkbox"
                    checked={state.sectionGeometry()?.title_pg === true}
                    disabled={titlePgGate.locked()}
                    onChange={(e) => void cmd.setTitlePage(e.currentTarget.checked)}
                />
                {t('Different first page')}
            </label>
            <label
                class="nge-hf__check"
                title={evenOddGate.title(
                    t('Odd and even pages have headers and footers of their own (whole document)'),
                )}
            >
                <input
                    type="checkbox"
                    checked={state.sectionGeometry()?.even_odd_headers === true}
                    disabled={evenOddGate.locked()}
                    onChange={(e) => void cmd.setEvenOddHeaders(e.currentTarget.checked)}
                />
                {t('Different odd & even')}
            </label>
        </>
    );
};

export const CloseHeaderFooterButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    return (
        <button
            class="nge-btn"
            type="button"
            aria-label={t('Close header/footer editing')}
            title={t('Return to the document (Esc)')}
            disabled={!editedBand(state)}
            onClick={() => void cmd.exitHeaderFooter()}
        >
            <Icon name="close" />
            <span class="nge-btn__word">
                {t(editedBand(state)?.area === 'Footer' ? 'Close Footer' : 'Close Header')}
            </span>
        </button>
    );
};
