/**
 * @nge/ui — public barrel.
 *
 * Consumers must also import the theme stylesheet exactly once at the
 * app root, e.g.
 *
 *   import '@nge/ui/theme.css';
 *
 * Every component below applies its own per-component stylesheet via a
 * sibling .css import — no consumer wiring needed beyond the theme.
 */
export { focusEditorInput } from './focus';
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

export { ZoomControls } from './ZoomControls';

export { UnderlineStyleDropdown } from './UnderlineStyleDropdown';
export type { UnderlineStyleDropdownProps } from './UnderlineStyleDropdown';

export { SuperSubButtons } from './SuperSubButtons';

export { InsertImageButton } from './InsertImageButton';
export type { InsertImageButtonProps } from './InsertImageButton';

export { ImageWrapPicker } from './ImageWrapPicker';
export type { ImageWrapPickerProps, ImageWrapTarget } from './ImageWrapPicker';
export { PictureTools } from './PictureTools';
export { AltTextDialog } from './AltTextDialog';
export type { AltTextDialogProps } from './AltTextDialog';
export { PictureSizeDialog } from './PictureSizeDialog';
export type { PictureSizeDialogProps } from './PictureSizeDialog';
export { pictureToolsFor } from './pictureToolsState';
export type {
    PictureChange,
    PictureHost,
    PictureTools as PictureToolsState,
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
export { NavigationPane, FindButton } from './NavigationPane';
export type { NavigationPaneProps } from './NavigationPane';
export { FindHighlights } from './FindHighlights';
export type { FindHighlightsProps } from './FindHighlights';
export { commentFocusFor } from './commentFocus';
export type { CommentFocus } from './commentFocus';

export { TableContextMenu } from './TableContextMenu';
export type { TableContextMenuProps } from './TableContextMenu';

export { LayoutControls } from './LayoutControls';
export { PageColorMenu } from './PageColorMenu';
export { WatermarkMenu } from './WatermarkMenu';
export { PageNumbersMenu } from './PageNumbersMenu';
export { PageNumberingDialog } from './PageNumberingDialog';
export type { PageNumberingDialogProps } from './PageNumberingDialog';
export { HorizontalLineButton } from './HorizontalLineButton';
export type { LayoutControlsProps } from './LayoutControls';

export { ColumnsMenu } from './ColumnsMenu';
export type { ColumnsMenuProps } from './ColumnsMenu';
export { ColumnsDialog } from './ColumnsDialog';
export type { ColumnsDialogProps } from './ColumnsDialog';
export { LineNumbersMenu } from './LineNumbersMenu';
export { LineNumbersDialog } from './LineNumbersDialog';
export type { LineNumbersDialogProps } from './LineNumbersDialog';
export { PageBordersMenu } from './PageBordersMenu';
export { DropCapMenu } from './DropCapMenu';
export { DropCapDialog } from './DropCapDialog';
export type { DropCapDialogProps } from './DropCapDialog';
export { MarginsMenu } from './MarginsMenu';
export type { MarginsMenuProps } from './MarginsMenu';

export { FileMenu } from './FileMenu';
export type { FileMenuProps } from './FileMenu';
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
export { ListButtons } from './ListButtons';
export { ParagraphControls } from './ParagraphControls';
export { ReviewControls } from './ReviewControls';
export { ChangeBars } from './ChangeBars';
export type { ChangeBarsProps } from './ChangeBars';
export type { ReviewControlsProps } from './ReviewControls';

export { StatusBar } from './StatusBar';
export type { StatusBarProps } from './StatusBar';
export { PageCounter } from './PageCounter';
export type { PageCounterProps } from './PageCounter';

export { ProtectionBadge, PROTECTION_LABELS } from './ProtectionBadge';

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

export { TextFormatButtons } from './TextFormatButtons';
export { FontPickers } from './FontPickers';
export { FontDialog } from './FontDialog';
export type { FontDialogProps } from './FontDialog';
export { ColorPickers } from './ColorPickers';
export { AlignmentButtons } from './AlignmentButtons';
export { InsertTableButton } from './InsertTableButton';
export { SymbolPicker } from './SymbolPicker';
export type { SymbolPickerProps } from './SymbolPicker';
export { TableDesignButton } from './TableDesignButton';
export { TableLayoutButton } from './TableLayoutButton';
export { TablePropertiesDialog } from './TablePropertiesDialog';
export type { TablePropertiesDialogProps } from './TablePropertiesDialog';
export { SortTableDialog } from './SortTableDialog';
export type { SortTableDialogProps } from './SortTableDialog';
export { HeaderFooterButtons } from './HeaderFooterButtons';
export { FieldButtons } from './FieldButtons';
export { ReferencesMenu } from './ReferencesMenu';
export type { ReferencesMenuProps } from './ReferencesMenu';
export { LinkButton } from './LinkButton';
export { LinkDialog } from './LinkDialog';
export type { LinkDialogProps } from './LinkDialog';
export { LinkCard } from './LinkCard';
export { linkDialogFor } from './linkDialogState';
export type { LinkDialogState } from './linkDialogState';
export { NoteButtons } from './NoteButtons';
export { TextBoxButton } from './TextBoxButton';
export { HistoryButtons } from './HistoryButtons';
export { CapsButtons } from './CapsButtons';
