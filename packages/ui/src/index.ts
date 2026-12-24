/**
 * @nge/ui — public barrel.
 *
 * The theme stylesheet comes with it, in front of every component's own: of
 * two rules that weigh the same the component's wins over the shared one.
 * Every component below applies its own per-component stylesheet via a
 * sibling .css import — no consumer wiring needed.
 */
import './theme.css';
export { focusEditorInput } from './focus';

/* The ribbon (issue #863): the strip, its tabs and groups; what stands in them
 * is below, one component per control or small set of controls. */
export { Ribbon, RibbonGroup, RibbonTab } from './Ribbon';
export type { RibbonGroupProps, RibbonProps, RibbonTabProps } from './Ribbon';
export { Chevron, Icon, ICON_NAMES, Tick } from './icons';
export type { IconName, IconProps } from './icons';
export { chooseLanguage, startLanguage } from './language';
export { chooseTheme, startTheme, themeChoice } from './theme';
export type { ThemeChoice } from './theme';
export { createPopover } from './createPopover';
export type { FocusAfter, PopoverController, PopoverOptions } from './createPopover';

export { createMenu } from './createMenu';
export type {
    CloseOptions as MenuCloseOptions,
    MenuController,
    MenuListProps,
    MenuOptions,
    MenuTriggerProps,
} from './createMenu';
export { createFocusTrap } from './focusTrap';
export type { FocusTrapOptions } from './focusTrap';

export { DevHud } from './DevHud';
export type { DevHudProps } from './DevHud';

export { FullSizeButton, ZoomControls, ZoomMenu } from './ZoomControls';
export {
    FormattingMarksButton,
    HiddenTextButton,
    RulerButton,
    rulerShown,
    startRuler,
    ThemeMenu,
} from './ViewControls';
export {
    formattingMarksShown,
    hiddenTextShown,
    marksToTell,
    startFormattingMarks,
} from './formattingMarks';
export { WordCountButton } from './WordCountButton';
export { ClipboardButton } from './ClipboardButton';

export { UnderlineStyleDropdown } from './UnderlineStyleDropdown';
export type { UnderlineStyleDropdownProps } from './UnderlineStyleDropdown';

export { SuperSubButtons } from './SuperSubButtons';

export { InsertImageButton } from './InsertImageButton';
export type { InsertImageButtonProps } from './InsertImageButton';
export { ChangePictureButton } from './ChangePicture';

export {
    AltTextButton,
    CropButton,
    LayoutOptionsButton,
    PictureSizeBoxes,
    PictureSizeButton,
    ResetPictureButton,
    RotateMenu,
    WrapTextMenu,
} from './PictureTabTools';
export { ShapeFillMenu, ShapeOutlineMenu, TextMarginsButton } from './ShapeLookTools';
export { ShapesMenu } from './ShapesMenu';
export { ChartsMenu } from './ChartsMenu';
export { ChartDataButton } from './ChartDataButton';
export { ChartDataDialog } from './ChartDataDialog';
export type { ChartDataDialogProps, NewChart } from './ChartDataDialog';
export { AltTextDialog } from './AltTextDialog';
export type { AltTextDialogProps } from './AltTextDialog';
export { PictureSizeDialog } from './PictureSizeDialog';
export type { PictureSizeDialogProps } from './PictureSizeDialog';
export { pictureToolsFor } from './pictureToolsState';
export type {
    PictureChange,
    PictureHost,
    PictureTools,
    ToolPicture,
} from './pictureToolsState';

export { TrackChangesSidebar } from './TrackChangesSidebar';
export type { TrackChangesSidebarProps } from './TrackChangesSidebar';

export { CommentsRail } from './CommentsRail';
export type { CommentsRailProps } from './CommentsRail';

export { CommentHighlights } from './CommentHighlights';
export type { CommentHighlightsProps } from './CommentHighlights';
export { ContentControls } from './ContentControls';
export type { ContentControlsProps } from './ContentControls';
export { CommentConnectors } from './CommentConnectors';
export { NavigationPane, FindButton, NavigationButton } from './NavigationPane';
export type { NavigationPaneProps } from './NavigationPane';
export { FindHighlights } from './FindHighlights';
export type { FindHighlightsProps } from './FindHighlights';
export { commentFocusFor } from './commentFocus';
export { authorName } from './reviewer';
export type { CommentFocus, CommentList, CommentPlace } from './commentFocus';
export { ReviewColumn } from './ReviewColumn';
export { reviewPaneFor } from './reviewPane';
export type { ReviewPane } from './reviewPane';

export { PageMenu } from './PageMenu';
export type { PageMenuProps } from './PageMenu';

export {
    BreaksMenu,
    PageBreakButton,
    PageSetupButton,
    PageSetupMenus,
    ParagraphBordersButton,
} from './LayoutControls';
export { PageColorMenu } from './PageColorMenu';
export { WatermarkMenu } from './WatermarkMenu';
export { PageNumbersMenu } from './PageNumbersMenu';
export { PageNumberingDialog } from './PageNumberingDialog';
export type { PageNumberingDialogProps } from './PageNumberingDialog';
export { HorizontalLineButton } from './HorizontalLineButton';
export { EquationButton } from './EquationButton';
export { EquationStructures, EquationLayoutMenu } from './EquationTools';
export { EquationFrame } from './EquationFrame';
export type { EquationFrameProps } from './EquationFrame';

export { ColumnsMenu } from './ColumnsMenu';
export type { ColumnsMenuProps } from './ColumnsMenu';
export { ColumnsDialog } from './ColumnsDialog';
export type { ColumnsDialogProps } from './ColumnsDialog';
export { LineNumbersMenu } from './LineNumbersMenu';
export { LineNumbersDialog } from './LineNumbersDialog';
export type { LineNumbersDialogProps } from './LineNumbersDialog';
export { HyphenationMenu } from './HyphenationMenu';
export { PageBordersMenu } from './PageBordersMenu';
export { DropCapMenu } from './DropCapMenu';
export { DropCapDialog } from './DropCapDialog';
export type { DropCapDialogProps } from './DropCapDialog';
export { MarginsMenu } from './MarginsMenu';
export type { MarginsMenuProps } from './MarginsMenu';

export { FileMenu } from './FileMenu';
export type { FileMenuProps } from './FileMenu';
/* Issue #1186 - what the document is called; a host may put it in its title. */
export { DocumentName } from './DocumentName';
export { documentNameFor, tabTitle } from './documentName';
export type { DocumentNameState } from './documentName';
export { UnsavedChangesDialog } from './UnsavedChangesDialog';
export type { UnsavedChangesDialogProps } from './UnsavedChangesDialog';
export { mustAskBeforeLeaving } from './leaveDocument';
export type { LeaveReason, UnsavedClient } from './leaveDocument';

export { Dialog } from './Dialog';
export type { DialogProps } from './Dialog';

export { CellPropertiesDialog } from './CellPropertiesDialog';
export type { CellPropertiesDialogProps } from './CellPropertiesDialog';

export { ParagraphBordersDialog } from './ParagraphBordersDialog';
export type { ParagraphBordersDialogProps } from './ParagraphBordersDialog';

export { BorderEditor } from './BorderEditor';
export type { BorderEditorProps } from './BorderEditor';

export { OrientationMenu } from './OrientationMenu';
export { PageSetupDialog } from './PageSetupDialog';
export type { PageSetupDialogProps } from './PageSetupDialog';
export { SizeMenu } from './SizeMenu';
export type { SizeMenuProps } from './SizeMenu';

export { StylesDropdown } from './StylesDropdown';
export { ListButtons, RemoveListButton } from './ListButtons';
export { HeadingNumbersMenu } from './HeadingNumbersMenu';
export {
    IndentBoxes,
    IndentButtons,
    LineSpacingMenu,
    ParagraphShadingButton,
    SpacingBoxes,
} from './ParagraphControls';
export { ParagraphDialog, ParagraphDialogButton } from './ParagraphDialog';
export type { ParagraphReport } from './ParagraphDialog';
export {
    AllRevisionsButtons,
    CommentTools,
    EditingModeMenu,
    NewCommentButton,
    NewCommentKey,
    ReviewIdentity,
    ShowCommentsButton,
    TrackChangesButton,
} from './ReviewControls';
export { CaretReading, switchCaretReading } from './caretReading';
export { MarkupViewMenu } from './MarkupViewMenu';
export { ChangeButtons } from './ChangeButtons';
export { ChangeBars } from './ChangeBars';
export type { ChangeBarsProps } from './ChangeBars';

export { StatusBar } from './StatusBar';
export type { StatusBarProps } from './StatusBar';
export { PageCounter } from './PageCounter';
export type { PageCounterProps } from './PageCounter';

export { ProtectionBadge, PROTECTION_LABELS } from './ProtectionBadge';
export { RestrictEditingButton, RestrictEditingDialog } from './RestrictEditing';

export { SettingsMenu } from './SettingsMenu';

export { ErrorToast, ERROR_TOAST_COPY, toastMessageFor } from './ErrorToast';
export { openErrorMessage } from './openErrorCopy';
export type { ErrorToastProps } from './ErrorToast';

export { TrapOverlay } from './TrapOverlay';
export type { TrapOverlayProps } from './TrapOverlay';

export { RecoveryBanner } from './RecoveryBanner';
export type { RecoveryBannerProps } from './RecoveryBanner';

export { OpenWarningsBanner } from './OpenWarningsBanner';

export { Ruler } from './Ruler';
export type { RulerProps } from './Ruler';

export {
    BoldItalicButtons,
    ChangeCaseMenu,
    ClearFormattingButton,
    FontStepButtons,
    FormatPainterButton,
    StrikeButton,
} from './TextFormatButtons';
export { FontDialogButton, FontPickers } from './FontPickers';
export { FontDialog } from './FontDialog';
export type { FontDialogProps } from './FontDialog';
export { ColorPickers } from './ColorPickers';
export { AlignmentButtons, DirectionButtons } from './AlignmentButtons';
export { InsertTableButton } from './InsertTableButton';
export { InsertTableDialog } from './InsertTableDialog';
export type { InsertTableDialogProps } from './InsertTableDialog';
export { EmojiPicker, SymbolPicker } from './SymbolPicker';
export { TableDesignButton } from './TableDesignButton';
export { CellBordersButton } from './CellBordersButton';
export { TableCellButtons, TableLayoutButton } from './TableLayoutButton';
export { TextDirectionButton } from './TextDirectionButton';
export { TablePropertiesDialog } from './TablePropertiesDialog';
export type { TablePropertiesDialogProps } from './TablePropertiesDialog';
export { SortButton } from './SortButton';
export { SortDialog } from './SortDialog';
export type { SortDialogProps } from './SortDialog';
export {
    CloseHeaderFooterButton,
    editedBand,
    HeaderFooterButtons,
    HeaderFooterTools,
} from './HeaderFooterButtons';
export {
    FieldAtCaret,
    FieldButtons,
    FieldCodesButton,
    TocButton,
    UpdateFieldsButton,
} from './FieldButtons';
export {
    BookmarkButton,
    CaptionButton,
    CrossReferenceButton,
    FiguresButton,
    ReferenceDialogs,
} from './ReferenceButtons';
export { LinkButton } from './LinkButton';
export { LinkDialog } from './LinkDialog';
export type { LinkDialogProps } from './LinkDialog';
export { LinkCard } from './LinkCard';
export { linkDialogFor } from './linkDialogState';
export type { LinkDialogState } from './linkDialogState';
export { NoteButtons } from './NoteButtons';
export { NoteOptionsButton } from './NoteOptionsButton';
export { TextBoxButton } from './TextBoxButton';
export { HistoryButtons } from './HistoryButtons';
export { CapsButtons } from './CapsButtons';
