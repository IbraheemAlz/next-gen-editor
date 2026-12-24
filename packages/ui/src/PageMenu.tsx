/**
 * PageMenu — the menu of the right mouse button on a page, of the Menu key and
 * of Shift+F10 (issue #1185): the clipboard, the text, and what stands there.
 * `pageMenuModel.ts` says which rows a place has; here is what each one does.
 *
 * The press comes first: it moves the caret, or keeps the selection it fell in
 * (the host's pointer code). The menu opens behind the engine's answer to it,
 * so its rows are about the place one sees (issue #1167). Outside a page, in a
 * dialog and in a box one types into, the browser's own menu stays.
 *
 * Mount it once.
 */
import { For, Show, createSignal, onCleanup, onMount, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    forMenu,
    openExternalLink,
    requestUi,
    useEngine,
    type LinkInfo,
} from '@nge/core';
import { AltTextDialog } from './AltTextDialog';
import { changeHere, type ChangeHere } from './changeHere';
import { createPictureChange } from './ChangePicture';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import { linkDialogFor } from './linkDialogState';
import { deadLink, linkBox, onBox, pageOf } from './linkPlace';
import { numberingHere, type NumberingHere } from './listNumbers';
import type { MenuEdge } from './menuNav';
import { beside, placeList, under, type Anchor } from './menuPlace';
import { MenuRowItem, type MenuRow } from './MenuRow';
import { marksBesideCaret } from './marksBesideCaret';
import {
    noteKind,
    pageMenu,
    rowKeys,
    type PageMenuRow,
    type PagePlace,
} from './pageMenuModel';
import { PictureSizeDialog } from './PictureSizeDialog';
import { WrapChoices } from './PictureTabTools';
import { pictureToolsFor } from './pictureToolsState';
import { protectionGate, type ProtectionGate } from './protectionGate';
import { createNewComment } from './ReviewControls';
import { createTableMenu } from './TableContextMenu';
import './PageMenu.css';

export interface PageMenuProps {
    /** The margin band at a point of the page card `page`, CSS px from its top
     *  left corner. */
    bandAt?: (page: number, at: { x: number; y: number }) => 'Header' | 'Footer' | undefined;
    /** Where the selected object is in the window: a key opens the menu there. */
    objectBox?: () => DOMRect | undefined;
}

/** What the rows are about, as it was when the menu opened. */
interface Here extends PagePlace {
    readonly anchor: Anchor;
    readonly page: number;
    readonly info?: LinkInfo | undefined;
    readonly decide?: ChangeHere | undefined;
}

const HIDDEN_INPUT = '#nge-hidden-input, textarea[data-nge-hidden-input]';
/** How far beside the mark of a note a press still means it, in CSS px. */
const NEAR = 3;

const at = (x: number, y: number): Anchor => ({ left: x, right: x, top: y, bottom: y });

export const PageMenu: Component<PageMenuProps> = (props) => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const pictures = pictureToolsFor(engine);
    const table = createTableMenu();
    const changePicture = createPictureChange();
    const [here, setHere] = createSignal<Here>();
    /** What can be done to the numbers of the list; not known: anything. */
    const [numbers, setNumbers] = createSignal<NumberingHere>();
    const [dialog, setDialog] = createSignal<'alt-text' | 'size'>();

    const menu = createMenu({
        free: { label: () => t('Page menu'), returnFocus: focusEditorInput },
        place: (list) => placeList(list, here()!.anchor, under),
    });
    const wrapMenu = createMenu({
        parent: menu,
        place: (list) => placeList(list, list.parentElement!.getBoundingClientRect(), beside),
    });
    const comment = createNewComment((box) => placeList(box, here()!.anchor, under));

    /** A caret: nothing is selected. */
    const justCaret = (): boolean => {
        const range = state.selection();
        return (
            state.selectionKind()?.kind === 'LINEAR' &&
            JSON.stringify(range?.start) === JSON.stringify(range?.end)
        );
    };
    /** The kind of the note beside the caret; after a press of the one whose mark
     *  it was on, or a hair beside: an "i" is two pixels wide. */
    const noteHere = async (at: Anchor, page?: number): Promise<PagePlace['note']> => {
        const marks = await marksBesideCaret(cmd, state);
        let mark = marks[0];
        if (page !== undefined) {
            const card = document.querySelector<HTMLElement>(`[data-page-index="${page}"]`);
            if (!card) return undefined;
            const { left, top } = card.getBoundingClientRect();
            const pressed = (room: number) =>
                marks.find(({ note }) => {
                    const box = linkBox(state, card, note);
                    const wide = box && { ...box, x: box.x - room, w: box.w + 2 * room };
                    return wide && onBox(wide, at.left - left, at.top - top);
                });
            mark = pressed(0) ?? pressed(NEAR);
            /* Of two side by side the commands take the one in front. */
            if (mark && mark !== marks[0]) {
                await cmd.setSelection({ start: mark.end, end: mark.end }, mark.end);
            }
        }
        return mark && (mark.note.endnote ? 'Endnote' : 'Footnote');
    };

    /** What is selected, and what stands there. */
    const placeNow = (link: LinkInfo | undefined): PagePlace => {
        const object = state.selectionKind()?.kind === 'OBJECT' ? pictures.picture() : undefined;
        const field = state.fieldAtCaret()?.keyword;
        return {
            object: object && (object.line ? 'line' : object.hasFile ? 'picture' : 'drawing'),
            replace: object?.canReplace,
            /* The entries of a table of contents are made anew at each update. */
            link:
                link &&
                (field === 'TOC' || ('reference' in link && link.reference) ? 'reference' : 'link'),
            numbered: state.listKind() === 'Number',
            /* A link may be a field too; its rows are the link's. */
            field:
                field === undefined || field === 'HYPERLINK'
                    ? undefined
                    : field === 'TOC'
                      ? 'contents'
                      : 'other',
            story: state.editingStory()?.area,
            table: table.inTable(),
        };
    };

    let asked = 0;
    /** What was typed since a menu was asked for that is not there yet. It is
     *  the menu's: in the document it would replace the selected text. */
    let early: string[] | undefined;
    const typeEarly = (typed: readonly string[]): void => {
        for (const key of typed) {
            const on = document.activeElement;
            if (!menu.open() || !(on instanceof HTMLElement)) return;
            if (key === 'Enter' || key === ' ') on.click();
            else on.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
        }
    };

    /** Opens behind the answers to everything done so far, unless the user goes
     *  on to something else meanwhile. */
    const openAt = async (
        anchor: () => Anchor,
        edge: MenuEdge,
        pressed?: { page: number; band: PagePlace['band'] },
    ): Promise<void> => {
        const ask = ++asked;
        early = [];
        const evt = await cmd.getLinkContext();
        const changes = state.hasChanges() ? ((await engine.revisionsSnapshot?.()) ?? []) : [];
        const inText = justCaret() && state.editingStory() === undefined;
        const note = inText ? await noteHere(anchor(), pressed?.page) : undefined;
        const range = state.selection();
        const kind = state.selectionKind();
        if (ask !== asked) return;
        const typed = early ?? [];
        early = undefined;
        if (!range || !kind) return;
        const info = evt.type === 'LINK_CONTEXT' ? evt.link : undefined;
        const decide = changeHere(changes, { range, kind, story: state.editingStory()?.rid });
        const place = placeNow(info);
        setNumbers(undefined);
        setHere({
            ...place,
            band: pressed?.band,
            page: pressed?.page ?? 0,
            change: decide !== undefined,
            note,
            anchor: anchor(),
            info,
            decide,
        });
        menu.openMenu(edge);
        typeEarly(typed);
        if (place.table) void table.read();
        if (place.numbered) {
            const list = await cmd.getReferenceTargets();
            if (ask === asked && list.type === 'REFERENCE_TARGETS') {
                setNumbers(numberingHere(list.targets, range.start.path));
            }
        }
    };
    /* A worker that stops answers nothing; its overlay says so. */
    const open = (...how: Parameters<typeof openAt>): void =>
        void openAt(...how).catch((e: unknown) => {
            early = undefined;
            console.error('page menu failed', e);
        });

    /** Where a key opens it: at the selected object, else at the caret. */
    const caretAnchor = (input: Element) => (): Anchor => {
        const object = state.selectionKind()?.kind === 'OBJECT' ? props.objectBox?.() : undefined;
        if (object) return at(object.left + object.width / 2, object.top + object.height / 2);
        return input.getBoundingClientRect();
    };

    onMount(() => {
        let byKey = false;
        const onContext = (e: MouseEvent): void => {
            const target = e.target;
            if (!(target instanceof Element)) return;
            if (target.closest('.nge-page-menu')) {
                e.preventDefault();
                return;
            }
            const page = pageOf(target);
            const input = target.closest(HIDDEN_INPUT);
            if (!page && !input) return;
            if (!input && target.closest('[role="dialog"], [role="menu"], input, textarea, select')) {
                return;
            }
            e.preventDefault();
            /* The Menu key again, now as the event the browser makes of it. */
            if (input && (byKey || menu.open())) return;
            if (input) {
                open(caretAnchor(input), 'first');
                return;
            }
            const index = Number(page!.dataset['pageIndex']);
            const { left, top } = page!.getBoundingClientRect();
            const { clientX, clientY } = e;
            open(() => at(clientX, clientY), 'list', {
                page: index,
                band: props.bandAt?.(index, { x: clientX - left, y: clientY - top }),
            });
        };
        const onKeyDown = (e: KeyboardEvent): void => {
            byKey = false;
            const menuKey = e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey);
            if (!menuKey || e.ctrlKey || e.altKey || e.metaKey || e.defaultPrevented) return;
            const input = e.target instanceof Element ? e.target.closest(HIDDEN_INPUT) : null;
            if (!input) return;
            e.preventDefault();
            byKey = true;
            open(caretAnchor(input), 'first');
        };
        const onEarlyKey = (e: KeyboardEvent): void => {
            const typed = e.key.length === 1 || /^(Arrow|Enter$|Escape$|Home$|End$|Tab$)/.test(e.key);
            if (!early || !typed || e.ctrlKey || e.altKey || e.metaKey) return;
            e.preventDefault();
            e.stopImmediatePropagation();
            early.push(e.key);
        };
        const onPress = (): void => {
            byKey = false;
            early = undefined;
            asked += 1;
        };
        /* On Linux and Mac the menu is there while the button is still down,
           everywhere while a finger still rests on the page, and the release
           gives the keys back to the document. */
        const onRelease = (e: PointerEvent): void => {
            if (!menu.open()) return;
            const onList = e.target instanceof Element && e.target.closest('.nge-page-menu');
            if (forMenu(e) || (e.pointerType === 'touch' && !onList)) menu.openMenu('list');
        };
        /* It belongs to the place it was opened at. */
        const leave = (e: globalThis.Event): void => {
            if (e.target instanceof Element && e.target.closest('.nge-page-menu')) return;
            menu.close();
        };
        document.addEventListener('contextmenu', onContext);
        document.addEventListener('keydown', onKeyDown);
        window.addEventListener('keydown', onEarlyKey, true);
        window.addEventListener('pointerdown', onPress, true);
        window.addEventListener('pointerup', onRelease);
        window.addEventListener('wheel', leave, { passive: true });
        window.addEventListener('resize', leave);
        onCleanup(() => {
            document.removeEventListener('contextmenu', onContext);
            document.removeEventListener('keydown', onKeyDown);
            window.removeEventListener('keydown', onEarlyKey, true);
            window.removeEventListener('pointerdown', onPress, true);
            window.removeEventListener('pointerup', onRelease);
            window.removeEventListener('wheel', leave);
            window.removeEventListener('resize', leave);
        });
    });

    const reason = (gate: ProtectionGate) => () => gate.refusal()?.title;
    const cannotCut = reason(protectionGate(state, 'deleteAtCaret'));
    const cannotPaste = reason(protectionGate(state, 'pasteHtml', 'pastePlain'));
    const cannotFormat = reason(
        protectionGate(state, 'setFontFamily', 'setFontSize', 'setSlotFormats'),
    );
    const cannotLink = reason(protectionGate(state, 'setLink'));
    const cannotUnlink = reason(protectionGate(state, 'removeLink'));
    /** The rows of a text box, while the caret is in its text. */
    const inside = (): string | undefined =>
        here()?.object === undefined ? t('Not possible from inside the text box') : undefined;
    const cannotWrap = reason(protectionGate(state, 'setImageWrap'));
    const cannotDescribe = reason(protectionGate(state, 'setImageAltText'));
    const cannotFrame = reason(protectionGate(state, 'setImageFraming'));
    const cannotReplace = reason(protectionGate(state, 'replacePicture'));
    const cannotDecide = reason(protectionGate(state, 'resolveSelectedChanges'));
    const cannotNumber = reason(protectionGate(state, 'setListNumbering'));
    const cannotUpdate = reason(protectionGate(state, 'updateFields'));
    const cannotConvert = reason(protectionGate(state, 'convertNotes'));
    const nothingSelected = (): string | undefined =>
        justCaret() ? t('Select text or a picture first') : undefined;

    const link = () => here()?.info;
    const follow = (): void => {
        const to = link()?.destination;
        if (to?.type === 'URL') openExternalLink(to.url);
        if (to?.type === 'PLACE') void cmd.goToPlace({ type: 'BOOKMARK', name: to.name });
    };
    const decide = (accept: boolean) => cmd.resolveSelectedChanges(accept, here()?.decide?.ids);
    const area = () => here()?.story;
    const inNote = () => area() === 'Footnote' || area() === 'Endnote';
    const isEndnote = () => noteKind(here() ?? {}) === 'Endnote';

    const rows: Record<Exclude<PageMenuRow, 'table' | 'wrap'>, () => MenuRow> = {
        cut: () => ({
            label: 'Cut',
            icon: 'cut',
            keys: rowKeys('cut'),
            why: () => cannotCut() ?? nothingSelected(),
            run: () => requestUi(engine, 'cut'),
        }),
        copy: () => ({
            label: 'Copy',
            icon: 'copy',
            keys: rowKeys('copy'),
            why: nothingSelected,
            run: () => requestUi(engine, 'copy'),
        }),
        paste: () => ({
            label: 'Paste',
            icon: 'paste',
            keys: rowKeys('paste'),
            why: cannotPaste,
            run: () => requestUi(engine, 'paste'),
        }),
        'paste-text': () => ({
            label: 'Paste as text only',
            icon: 'paste-text',
            keys: rowKeys('paste-text'),
            hint: 'The words alone; they take the look of the text around them',
            why: cannotPaste,
            run: () => requestUi(engine, 'paste-text'),
        }),
        font: () => ({
            label: 'Font…',
            icon: 'font',
            keys: rowKeys('font'),
            why: cannotFormat,
            run: () => requestUi(engine, 'font-dialog'),
        }),
        link: () => ({
            label: 'Link…',
            icon: 'link',
            keys: rowKeys('link'),
            why: cannotLink,
            run: () => linkDialogFor(engine).show(),
        }),
        comment: () => ({
            label: 'New Comment',
            icon: 'comment-add',
            keys: rowKeys('comment'),
            hint: comment.waiting()
                ? 'Go on writing the comment you began'
                : 'New comment on selected range',
            why: comment.blocked,
            run: () => comment.draft.show(),
        }),
        'open-link': () => ({
            label: link()?.destination.type === 'URL' ? 'Open link' : 'Go to the linked place',
            icon: 'link',
            keys: rowKeys('open-link'),
            why: () => deadLink(link()!.destination),
            run: follow,
        }),
        'edit-link': () => ({
            label: 'Edit link…',
            icon: 'edit',
            keys: rowKeys('edit-link'),
            why: cannotLink,
            run: () => linkDialogFor(engine).show(),
        }),
        'remove-link': () => ({
            label: 'Remove link',
            why: cannotUnlink,
            run: () => cmd.removeLink(),
        }),
        'copy-address': () => ({
            label: 'Copy link address',
            run: () => navigator.clipboard.writeText(link()!.address),
        }),
        'change-picture': () => ({
            label: 'Change picture…',
            icon: 'picture-change',
            hint: 'Put another picture file in its place',
            why: cannotReplace,
            run: changePicture,
        }),
        'alt-text': () => ({
            label: 'Alt text…',
            icon: 'alt-text',
            hint: 'What somebody who cannot see it is told about it',
            why: () => inside() ?? cannotDescribe(),
            run: () => setDialog('alt-text'),
        }),
        size: () => ({
            label: 'Size and Position…',
            icon: 'picture-size',
            hint: 'The size, the angle and the place in numbers',
            why: () => inside() ?? cannotFrame(),
            run: () => setDialog('size'),
        }),
        crop: () => ({
            label: 'Crop',
            icon: 'crop',
            hint: 'Drag the black handles inward. Enter, Escape or a click outside the picture finishes.',
            why: cannotFrame,
            run: () => pictures.startCrop(),
        }),
        accept: () => ({
            label: here()?.decide?.ids ? 'Accept change' : 'Accept changes',
            icon: 'accept',
            why: cannotDecide,
            run: () => decide(true),
        }),
        reject: () => ({
            label: here()?.decide?.ids ? 'Reject change' : 'Reject changes',
            icon: 'reject',
            why: cannotDecide,
            run: () => decide(false),
        }),
        'restart-list': () => ({
            label: 'Restart at 1',
            icon: 'numbering',
            hint: 'Start this list again at 1',
            why: () =>
                cannotNumber() ??
                (numbers()?.restart === false ? t('The numbers start here already') : undefined),
            run: () => cmd.setListNumbering('Restart'),
        }),
        'continue-list': () => ({
            label: 'Continue numbering',
            hint: 'Continue the numbering of the previous list',
            why: () =>
                cannotNumber() ??
                (numbers()?.resume === false
                    ? t('There is no list before this one to go on with')
                    : undefined),
            run: () => cmd.setListNumbering('Continue'),
        }),
        'update-fields': () => ({
            label: 'Update fields',
            icon: 'refresh',
            keys: rowKeys('update-fields'),
            hint: 'Bring every field of the document up to date (F9)',
            why: cannotUpdate,
            run: () => cmd.updateFields(),
        }),
        'field-codes': () => ({
            label: 'Show field codes',
            keys: rowKeys('field-codes'),
            on: () => state.fieldCodeView(),
            run: () => cmd.setFieldCodeView(!state.fieldCodeView()),
        }),
        'update-contents': () => ({
            label: 'Update table of contents',
            icon: 'refresh',
            keys: rowKeys('update-contents'),
            hint: 'Rebuild the table of contents from the current headings and page numbers (F9)',
            why: cannotUpdate,
            run: () => cmd.updateFields(),
        }),
        'go-to-note': () => ({
            label: 'Go to the note',
            icon: 'footnote',
            keys: rowKeys('go-to-note'),
            run: () => cmd.goToNote(),
        }),
        'convert-note': () => ({
            label: isEndnote() ? 'Convert to footnote' : 'Convert to endnote',
            icon: isEndnote() ? 'footnote' : 'endnote',
            why: cannotConvert,
            run: () => cmd.convertNotes('This'),
        }),
        'edit-band': () => ({
            label: here()?.band === 'Footer' ? 'Edit footer' : 'Edit header',
            icon: here()?.band === 'Footer' ? 'footer' : 'header',
            run: () => cmd.enterHeaderFooter(here()!.page, here()!.band!),
        }),
        'close-story': () => ({
            label:
                area() === 'Header'
                    ? 'Close header'
                    : area() === 'Footer'
                      ? 'Close footer'
                      : 'Back to the text',
            icon: 'close',
            keys: 'Esc',
            run: () => (inNote() ? cmd.goToNote() : cmd.exitHeaderFooter()),
        }),
    };

    const choose = (row: MenuRow): void => {
        menu.close();
        pictures.finishCrop();
        void Promise.resolve(row.run()).catch((e: unknown) => console.error(row.label, e));
    };
    const Rows: Component<{ of: readonly MenuRow[] }> = (own) => (
        <For each={own.of}>{(row) => <MenuRowItem row={row} onChoose={choose} />}</For>
    );
    const Line: Component = () => <li role="separator" class="nge-menu__separator" />;
    const Wrap: Component = () => {
        const why = () => inside() ?? cannotWrap();
        return (
            <li role="none" class="nge-menu__anchor">
                <button
                    class="nge-menu__item"
                    type="button"
                    role="menuitem"
                    title={why() ?? t('How the text runs around it')}
                    disabled={why() !== undefined}
                    {...wrapMenu.trigger}
                >
                    <Icon name="wrap-square" size={16} />
                    {t('Wrap Text')}
                    <span class="nge-menu__more" aria-hidden="true" />
                </button>
                <WrapChoices menu={wrapMenu} />
            </li>
        );
    };

    return (
        <>
            <Show when={menu.open() && here()}>
                {(place) => (
                    <ul class="nge-menu nge-tcm nge-page-menu" {...menu.list}>
                        <For each={pageMenu(place())}>
                            {(group, i) => (
                                <>
                                    <Show when={i() > 0}>
                                        <Line />
                                    </Show>
                                    <For each={group}>
                                        {(name) =>
                                            name === 'wrap' ? (
                                                <Wrap />
                                            ) : name === 'table' ? (
                                                <For each={table.groups}>
                                                    {(rowsOfTable, n) => (
                                                        <>
                                                            <Show when={n() > 0}>
                                                                <Line />
                                                            </Show>
                                                            <Rows of={rowsOfTable} />
                                                        </>
                                                    )}
                                                </For>
                                            ) : (
                                                <Rows of={[rows[name]()]} />
                                            )
                                        }
                                    </For>
                                </>
                            )}
                        </For>
                    </ul>
                )}
            </Show>
            <comment.Box />
            <table.Dialogs />
            <AltTextDialog open={dialog() === 'alt-text'} onClose={() => setDialog(undefined)} />
            <PictureSizeDialog open={dialog() === 'size'} onClose={() => setDialog(undefined)} />
        </>
    );
};
