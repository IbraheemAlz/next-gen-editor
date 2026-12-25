/**
 * EditorRibbon — which control stands on which tab (issue #863), after Word
 * for the web. The controls are `@nge/ui`'s; this is only their order.
 *
 * A new control goes beside its nearest relative: into the group when it is
 * used every day, into the group's `more` when it is not. `keep` says which
 * group stays whole the longest in a narrow window.
 */
import type { Component } from 'solid-js';
import { createEditorState, useEngine } from '@nge/core';
import {
    AlignmentButtons,
    AllRevisionsButtons,
    AltTextButton,
    BoldItalicButtons,
    BookmarkButton,
    BreaksMenu,
    CapsButtons,
    CaptionButton,
    CellBordersButton,
    ChangeButtons,
    ChangeCaseMenu,
    ChangePictureButton,
    ChartDataButton,
    ChartsMenu,
    ClearFormattingButton,
    ClipboardButton,
    CloseHeaderFooterButton,
    ColorPickers,
    ColumnsMenu,
    CommentTools,
    CropButton,
    CrossReferenceButton,
    DirectionButtons,
    DocumentName,
    DropCapMenu,
    editedBand,
    EditingModeMenu,
    EmojiPicker,
    EquationButton,
    EquationLayoutMenu,
    EquationStructures,
    FieldAtCaret,
    FieldButtons,
    FieldCodesButton,
    FiguresButton,
    FileMenu,
    FindButton,
    FontDialogButton,
    FontPickers,
    FontStepButtons,
    FormatPainterButton,
    FormattingMarksButton,
    FullSizeButton,
    HeaderFooterButtons,
    HeaderFooterTools,
    HistoryButtons,
    HorizontalLineButton,
    HyphenationMenu,
    Icon,
    IndentBoxes,
    IndentButtons,
    InsertImageButton,
    InsertTableButton,
    LineNumbersMenu,
    LineSpacingMenu,
    LinkButton,
    HeadingNumbersMenu,
    HiddenTextButton,
    ListButtons,
    MarkupViewMenu,
    NavigationButton,
    NewCommentButton,
    NewCommentKey,
    NoteButtons,
    NoteOptionsButton,
    PageBordersMenu,
    PageBreakButton,
    PageColorMenu,
    PageNumbersMenu,
    PageSetupButton,
    PageSetupMenus,
    ParagraphBordersButton,
    ParagraphDialogButton,
    ParagraphShadingButton,
    PictureSizeBoxes,
    PictureSizeButton,
    RemoveListButton,
    ResetPictureButton,
    RestrictEditingButton,
    Ribbon,
    RibbonGroup,
    RibbonTab,
    RotateMenu,
    RulerButton,
    ShapeFillMenu,
    ShapeOutlineMenu,
    ShapesMenu,
    ShowCommentsButton,
    SortButton,
    SpacingBoxes,
    StrikeButton,
    StylesDropdown,
    SuperSubButtons,
    SymbolPicker,
    TableCellButtons,
    TableDesignButton,
    TableLayoutButton,
    TextBoxButton,
    TextDirectionButton,
    TextMarginsButton,
    ThemeMenu,
    TocButton,
    TrackChangesButton,
    UnderlineStyleDropdown,
    UpdateFieldsButton,
    WatermarkMenu,
    WordCountButton,
    WrapTextMenu,
    ZoomMenu,
    type FileMenuProps,
} from '@nge/ui';
import type { ImageRectCss } from '../state/engine-store';
import { followDocumentName } from '../state/tab-title';

export interface EditorRibbonProps {
    /** The picture or shape that is selected in the page. */
    selectedObject: () => ImageRectCss | undefined;
    /** Picture files were dropped on the page (issue #897). */
    onDropPictures: NonNullable<FileMenuProps['onDropPictures']>;
}

export const EditorRibbon: Component<EditorRibbonProps> = (props) => {
    const state = createEditorState();
    followDocumentName(useEngine());
    /* A shape has no picture file behind it. */
    const isPicture = () => (props.selectedObject()?.mediaKey ?? '') !== '';
    const isShape = () => props.selectedObject()?.mediaKey === '';
    /* Word's horizontal line has a size and nothing else. */
    const isDrawing = () => isShape() && !props.selectedObject()?.line;

    return (
        <Ribbon
            start={
                <>
                    <FileMenu acceptDrops onDropPictures={props.onDropPictures} />
                    <HistoryButtons />
                </>
            }
            name={<DocumentName />}
            end={
                <>
                    <NewCommentKey>
                        <ShowCommentsButton word="Comments" />
                    </NewCommentKey>
                    <EditingModeMenu />
                </>
            }
        >
            <RibbonTab label="Home">
                <RibbonGroup label="Clipboard" icon={<Icon name="paste" />} keep={1}>
                    <ClipboardButton />
                    <FormatPainterButton />
                </RibbonGroup>
                <RibbonGroup label="Font" icon={<Icon name="font" />} keep={5}>
                    <FontPickers />
                    <FontStepButtons />
                </RibbonGroup>
                <RibbonGroup
                    label="Text formatting"
                    icon={<Icon name="bold" />}
                    keep={6}
                    joined
                    more={
                        <>
                            <FontDialogButton />
                            <StrikeButton />
                            <SuperSubButtons />
                            <ChangeCaseMenu />
                            <CapsButtons />
                        </>
                    }
                >
                    <BoldItalicButtons />
                    <UnderlineStyleDropdown />
                    <ColorPickers />
                    <ClearFormattingButton />
                </RibbonGroup>
                <RibbonGroup label="Lists" icon={<Icon name="bullets" />} keep={4}>
                    <ListButtons />
                    <IndentButtons />
                </RibbonGroup>
                <RibbonGroup
                    label="Paragraph"
                    icon={<Icon name="align-start" />}
                    keep={3}
                    joined
                    more={
                        <>
                            <DirectionButtons />
                            <LineSpacingMenu />
                            <ParagraphBordersButton />
                            <ParagraphShadingButton />
                            <HeadingNumbersMenu />
                            <RemoveListButton />
                            <SortButton />
                            <ParagraphDialogButton />
                        </>
                    }
                >
                    <AlignmentButtons />
                </RibbonGroup>
                <RibbonGroup label="Styles" icon={<Icon name="styles" />} keep={2}>
                    <StylesDropdown />
                </RibbonGroup>
                <RibbonGroup label="Editing" icon={<Icon name="find" />} keep={2}>
                    <FindButton />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Insert">
                <RibbonGroup label="Pages" icon={<Icon name="page-break" />} keep={2}>
                    <PageBreakButton />
                </RibbonGroup>
                <RibbonGroup label="Objects" icon={<Icon name="picture" />} keep={5}>
                    <InsertTableButton />
                    <InsertImageButton />
                    <ChartsMenu />
                </RibbonGroup>
                <RibbonGroup
                    label="Links"
                    icon={<Icon name="link" />}
                    keep={4}
                    more={
                        <>
                            <BookmarkButton />
                            <CrossReferenceButton />
                        </>
                    }
                >
                    <LinkButton />
                </RibbonGroup>
                <RibbonGroup label="Comments" icon={<Icon name="comment-add" />} keep={3}>
                    <NewCommentButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Header and footer"
                    icon={<Icon name="header-footer" />}
                    keep={2}
                >
                    <HeaderFooterButtons />
                    <PageNumbersMenu />
                </RibbonGroup>
                <RibbonGroup label="Symbols" icon={<Icon name="symbol" />} keep={3}>
                    <EquationButton />
                    <SymbolPicker />
                    <EmojiPicker />
                </RibbonGroup>
                <RibbonGroup
                    label="Text"
                    icon={<Icon name="text-box" />}
                    more={
                        <>
                            <FieldButtons />
                            <HorizontalLineButton />
                        </>
                    }
                >
                    <TextBoxButton />
                    <ShapesMenu />
                    <DropCapMenu />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Layout">
                <RibbonGroup
                    label="Page setup"
                    icon={<Icon name="page-size" />}
                    keep={3}
                    more={
                        <>
                            <LineNumbersMenu />
                            <HyphenationMenu />
                            <PageSetupButton />
                        </>
                    }
                >
                    <PageSetupMenus />
                    <ColumnsMenu />
                    <BreaksMenu />
                </RibbonGroup>
                <RibbonGroup label="Indent" icon={<Icon name="indent" />} keep={2}>
                    <IndentBoxes />
                </RibbonGroup>
                <RibbonGroup label="Spacing" icon={<Icon name="line-spacing" />} keep={2}>
                    <SpacingBoxes />
                </RibbonGroup>
                <RibbonGroup label="Page background" icon={<Icon name="page-color" />}>
                    <PageBordersMenu />
                    <PageColorMenu />
                    <WatermarkMenu />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="References">
                <RibbonGroup label="Table of contents" icon={<Icon name="contents" />} keep={2}>
                    <TocButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Notes"
                    icon={<Icon name="footnote" />}
                    keep={2}
                    more={<NoteOptionsButton />}
                >
                    <NoteButtons />
                </RibbonGroup>
                <RibbonGroup label="Captions" icon={<Icon name="caption" />} keep={1}>
                    <CaptionButton />
                    <CrossReferenceButton />
                    <FiguresButton />
                </RibbonGroup>
                <RibbonGroup label="Fields" icon={<Icon name="field" />}>
                    <UpdateFieldsButton />
                    <FieldCodesButton />
                    <FieldAtCaret />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Review" stays>
                <RibbonGroup label="Proofing" icon={<Icon name="word-count" />}>
                    <WordCountButton />
                </RibbonGroup>
                <RibbonGroup label="Comments" icon={<Icon name="comments" />} keep={1}>
                    <NewCommentButton />
                    <CommentTools />
                    <ShowCommentsButton />
                </RibbonGroup>
                <RibbonGroup label="Tracking" icon={<Icon name="track-changes" />} keep={2}>
                    <TrackChangesButton />
                    <MarkupViewMenu />
                </RibbonGroup>
                <RibbonGroup
                    label="Changes"
                    icon={<Icon name="accept" />}
                    keep={3}
                    more={<AllRevisionsButtons />}
                >
                    <ChangeButtons />
                </RibbonGroup>
                <RibbonGroup label="Protect" icon={<Icon name="lock" />}>
                    <RestrictEditingButton />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="View">
                <RibbonGroup label="Zoom" icon={<Icon name="zoom-in" />}>
                    <ZoomMenu />
                    <FullSizeButton />
                </RibbonGroup>
                <RibbonGroup label="Show" icon={<Icon name="ruler" />}>
                    <RulerButton />
                    <FormattingMarksButton />
                    <HiddenTextButton />
                    <NavigationButton />
                </RibbonGroup>
                <RibbonGroup label="Header and footer" icon={<Icon name="header-footer" />}>
                    <HeaderFooterButtons />
                </RibbonGroup>
                <RibbonGroup label="Appearance" icon={<Icon name="dark-mode" />}>
                    <ThemeMenu />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Table" when={state.cellProperties() !== undefined}>
                <RibbonGroup label="Design" icon={<Icon name="table-design" />} keep={1}>
                    <TableDesignButton />
                    <CellBordersButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Rows and columns"
                    icon={<Icon name="row-below" />}
                    keep={2}
                >
                    <TableCellButtons />
                </RibbonGroup>
                <RibbonGroup label="Table layout" icon={<Icon name="table-layout" />} keep={1}>
                    <TableLayoutButton />
                    <TextDirectionButton />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Picture" when={isPicture()} opens>
                <RibbonGroup label="Adjust" icon={<Icon name="picture-reset" />} keep={1}>
                    <ChangePictureButton />
                    <ResetPictureButton />
                </RibbonGroup>
                <RibbonGroup label="Accessibility" icon={<Icon name="alt-text" />} keep={2}>
                    <AltTextButton />
                </RibbonGroup>
                <RibbonGroup label="Arrange" icon={<Icon name="wrap-square" />} keep={4}>
                    <WrapTextMenu />
                    <RotateMenu />
                </RibbonGroup>
                <RibbonGroup
                    label="Size"
                    icon={<Icon name="picture-size" />}
                    keep={3}
                    more={<PictureSizeButton />}
                >
                    <CropButton />
                    <PictureSizeBoxes />
                </RibbonGroup>
                <RibbonGroup label="Caption" icon={<Icon name="caption" />}>
                    <CaptionButton />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Shape" when={isShape()}>
                <RibbonGroup
                    label="Data"
                    icon={<Icon name="table-design" />}
                    keep={4}
                    when={props.selectedObject()?.chart === true}
                >
                    <ChartDataButton />
                </RibbonGroup>
                {/* The frame of a picture that is only linked (#225, #1237). */}
                <RibbonGroup
                    label="Adjust"
                    icon={<Icon name="picture-change" />}
                    keep={4}
                    when={props.selectedObject()?.canReplace === true}
                >
                    <ChangePictureButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Shape styles"
                    icon={<Icon name="shape-fill" />}
                    keep={4}
                    when={isDrawing()}
                >
                    <ShapeFillMenu />
                    <ShapeOutlineMenu />
                </RibbonGroup>
                <RibbonGroup
                    label="Text"
                    icon={<Icon name="text-margins" />}
                    keep={0}
                    when={isDrawing()}
                >
                    <TextMarginsButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Accessibility"
                    icon={<Icon name="alt-text" />}
                    keep={1}
                    when={isDrawing()}
                >
                    <AltTextButton />
                </RibbonGroup>
                <RibbonGroup
                    label="Arrange"
                    icon={<Icon name="wrap-square" />}
                    keep={3}
                    when={isDrawing()}
                >
                    <WrapTextMenu />
                    <RotateMenu />
                </RibbonGroup>
                <RibbonGroup
                    label="Size"
                    icon={<Icon name="picture-size" />}
                    keep={2}
                    more={<PictureSizeButton />}
                >
                    <PictureSizeBoxes />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Equation" when={state.equation() !== undefined}>
                <RibbonGroup label="Symbols" icon={<Icon name="symbol" />} keep={1}>
                    <SymbolPicker />
                </RibbonGroup>
                <RibbonGroup label="Structures" icon={<Icon name="equation" />} keep={2}>
                    <EquationStructures />
                </RibbonGroup>
                <RibbonGroup label="Layout" icon={<Icon name="align-center" />}>
                    <EquationLayoutMenu />
                </RibbonGroup>
            </RibbonTab>

            <RibbonTab label="Header & Footer" when={editedBand(state) !== undefined}>
                <RibbonGroup label="Go to" icon={<Icon name="header-footer" />}>
                    <HeaderFooterButtons />
                </RibbonGroup>
                <RibbonGroup label="Page numbers" icon={<Icon name="page-number" />} keep={1}>
                    <PageNumbersMenu />
                </RibbonGroup>
                <RibbonGroup label="Options" icon={<Icon name="settings" />} keep={2}>
                    <HeaderFooterTools />
                </RibbonGroup>
                <RibbonGroup label="Close" icon={<Icon name="close" />} keep={3}>
                    <CloseHeaderFooterButton />
                </RibbonGroup>
            </RibbonTab>
        </Ribbon>
    );
};
