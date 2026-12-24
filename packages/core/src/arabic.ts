/**
 * The Arabic interface (issue #454): English text → Arabic text, read by
 * `i18n.ts`.
 *
 * The words are those of Microsoft's own Arabic Office, which users know;
 * short on buttons, whole sentences in messages. Names of keys and of formats
 * stay as they are (Ctrl+B, PDF). `{places}` keep their English names. A text
 * about a number of things has the six forms of `Intl.PluralRules`; one that
 * is left out reads as `other`.
 */
export interface ArabicPlural {
    readonly zero?: string;
    readonly one?: string;
    readonly two?: string;
    readonly few?: string;
    readonly many?: string;
    readonly other: string;
}

type Words = Readonly<Record<string, string | ArabicPlural>>;

export const ARABIC: Words = {
    /* Settings */
    Settings: 'الإعدادات',
    'Language of the interface': 'لغة الواجهة',
    'Share anonymous performance telemetry': 'مشاركة بيانات أداء مجهولة الهوية',
    'Off until you switch it on. It never carries the text of a document or personal data.':
        'متوقفة إلى أن تشغّلها. ولا تحمل أبدًا نص أي مستند ولا بيانات شخصية.',
};

/** What the engine says to screen readers, with `{places}` for what it puts
 *  in. */
export const ENGINE_ARABIC: Words = {
    'Row inserted': 'تم إدراج صف',
    'Table inserted, {rows} rows by {cols} columns': 'تم إدراج جدول من {rows} صف و{cols} عمود',
    '{n} pictures inserted': {
        two: 'تم إدراج صورتين',
        few: 'تم إدراج {n} صور',
        other: 'تم إدراج {n} صورة',
    },
};
