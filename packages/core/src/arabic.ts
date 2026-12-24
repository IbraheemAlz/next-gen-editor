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
import { SHELL_ARABIC } from './arabicShell';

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
    ...SHELL_ARABIC,

    /* Settings */
    Settings: 'الإعدادات',
    'Language of the interface': 'لغة الواجهة',
    'Share anonymous performance telemetry': 'مشاركة بيانات أداء مجهولة الهوية',
    'Off until you switch it on. It never carries the text of a document or personal data.':
        'متوقفة إلى أن تشغّلها. ولا تحمل أبدًا نص أي مستند ولا بيانات شخصية.',
    ', ': '، ',

    /* Dialogs */
    'This picture is no longer in the document.': 'لم تعد هذه الصورة موجودة في المستند.',
    'Nothing was changed because the editor restarted. Try again.':
        'لم يتغير شيء لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'Alt Text': 'نص بديل',
    Cancel: 'إلغاء الأمر',
    OK: 'موافق',
    'Describe this for somebody who cannot see it': 'صِف هذا لمن لا يستطيع رؤيته',
    'One or two sentences: what is shown, where, and what happens.':
        'جملة أو جملتان: ما الذي يظهر، وأين، وما الذي يحدث.',
    'Mark as decorative': 'وضع علامة كعنصر زخرفي',
    'It adds nothing to the text, like a border: screen readers pass it over.':
        'لا يضيف شيئًا إلى النص، كالإطار مثلًا: تتخطاه برامج قراءة الشاشة.',
    'Close dialog': 'إغلاق مربع الحوار',
    Apply: 'تطبيق',
    Insert: 'إدراج',
    Delete: 'حذف',
    Add: 'إضافة',
    Name: 'الاسم',
    Mixed: 'مختلط',
    Auto: 'تلقائي',
    Position: 'الموضع',
    Width: 'العرض',
    Height: 'الارتفاع',

    /* Bookmarks, links and cross-references */
    Bookmark: 'إشارة مرجعية',
    'Delete this bookmark; its text stays': 'حذف هذه الإشارة المرجعية؛ ويبقى نصها',
    'Select what this bookmark marks': 'تحديد ما تشير إليه هذه الإشارة المرجعية',
    'Go to': 'الانتقال إلى',
    'Mark the selection; a bookmark that has this name moves here':
        'وضع إشارة على التحديد؛ وإذا وُجدت إشارة بهذا الاسم فستنتقل إلى هنا',
    'Bookmarks in this document': 'الإشارات المرجعية في هذا المستند',
    'Sort by': 'الفرز حسب',
    Location: 'الموقع',
    'Hidden bookmarks': 'الإشارات المرجعية المخفية',
    'Enter a name.': 'أدخل اسمًا.',
    'A name starts with a letter.': 'يبدأ الاسم بحرف.',
    'A name has no spaces: use an underscore.': 'لا يحتوي الاسم على مسافات: استخدم الشرطة السفلية.',
    'A name holds only letters, digits and underscores.':
        'يتكون الاسم من أحرف وأرقام وشرطات سفلية فقط.',
    'A name has at most {n} characters.': 'لا يزيد الاسم على {n} حرفًا.',
    '{name} (header)': '{name} (رأس الصفحة)',
    '{name} (footer)': '{name} (تذييل الصفحة)',
    '{name} (footnote)': '{name} (حاشية سفلية)',
    '{name} (endnote)': '{name} (تعليق ختامي)',
    '{name} (text box)': '{name} (مربع نص)',
    'The link was not made because the editor restarted. Try again.':
        'لم يُنشأ الارتباط لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'This address cannot be used for a link.': 'لا يمكن استخدام هذا العنوان لارتباط.',
    'This place is no longer in the document.': 'لم يعد هذا الموضع موجودًا في المستند.',
    Link: 'ارتباط',
    'Remove link': 'إزالة الارتباط',
    Update: 'تحديث',
    'Display text:': 'النص المعروض:',
    'Link to': 'ارتباط بـ',
    'Enter Link': 'إدخال ارتباط',
    'Headings and Bookmarks': 'العناوين والإشارات المرجعية',
    Headings: 'العناوين',
    'The document has no headings.': 'لا توجد عناوين في المستند.',
    Bookmarks: 'الإشارات المرجعية',
    'The document has no bookmarks.': 'لا توجد إشارات مرجعية في المستند.',
    Address: 'العنوان',
    'Paste or type a link': 'الصق ارتباطًا أو اكتبه',
    'This place is not in the document': 'هذا الموضع غير موجود في المستند',
    'This address cannot be opened from here': 'لا يمكن فتح هذا العنوان من هنا',
    'Cross-reference': 'إسناد ترافقي',
    'Insert the reference; F9 updates it': 'إدراج المرجع؛ ويحدّثه المفتاح F9',
    'Reference type': 'نوع المرجع',
    'Insert reference to': 'إدراج مرجع إلى',
    'For which': 'العنصر المقصود',
    'Insert as hyperlink': 'إدراج كارتباط تشعبي',
    'The document has none yet.': 'لا يوجد منها شيء في المستند بعد.',
    'Numbered item': 'عنصر مرقم',
    Heading: 'عنوان',
    Footnote: 'حاشية سفلية',
    Endnote: 'تعليق ختامي',
    'Page number': 'رقم الصفحة',
    'Above/below': 'أعلاه/أدناه',
    'Paragraph number': 'رقم الفقرة',
    'Paragraph number (no context)': 'رقم الفقرة (بدون سياق)',
    'Paragraph number (full context)': 'رقم الفقرة (سياق كامل)',
    'Heading number': 'رقم العنوان',
    'Heading number (no context)': 'رقم العنوان (بدون سياق)',
    'Heading number (full context)': 'رقم العنوان (سياق كامل)',
    'Paragraph text': 'نص الفقرة',
    'Heading text': 'نص العنوان',
    'Bookmark text': 'نص الإشارة المرجعية',
    'Footnote number': 'رقم الحاشية السفلية',
    'Footnote number (formatted)': 'رقم الحاشية السفلية (منسق)',
    'Endnote number': 'رقم التعليق الختامي',
    'Endnote number (formatted)': 'رقم التعليق الختامي (منسق)',
    'Entire caption': 'التسمية التوضيحية بأكملها',
    'Only label and number': 'التسمية والرقم فقط',
    'Only caption text': 'نص التسمية التوضيحية فقط',

    /* Captions and the table of figures */
    'Above the picture': 'فوق الصورة',
    'Below the picture': 'تحت الصورة',
    'Above the table': 'فوق الجدول',
    'Below the table': 'تحت الجدول',
    'Above this paragraph': 'فوق هذه الفقرة',
    'Below this paragraph': 'تحت هذه الفقرة',
    'Enter a label.': 'أدخل تسمية.',
    Caption: 'تسمية توضيحية',
    'Insert the caption; the ones behind it count on':
        'إدراج التسمية التوضيحية؛ ويستمر ترقيم التسميات التي تليها',
    Label: 'التسمية',
    'New label…': 'تسمية جديدة…',
    'New label': 'تسمية جديدة',
    Numbers: 'الأرقام',
    Place: 'الموضع',
    'Number only, without the label': 'الرقم فقط، بدون التسمية',
    'No captions yet. Add one with References > Caption.':
        'لا توجد تسميات توضيحية بعد. أضف واحدة من مراجع > تسمية توضيحية.',
    'Table of figures': 'جدول الأشكال',
    'Insert the table; F9 updates it': 'إدراج الجدول؛ ويحدّثه المفتاح F9',
    Captions: 'التسميات التوضيحية',
    'Include label and number': 'تضمين التسمية والرقم',

    /* Columns, line numbers and the page */
    'Enter a number of columns from 1 to {most}.': 'أدخل عددًا للأعمدة من 1 إلى {most}.',
    'Enter the column width from {min} to {max}': 'أدخل عرض العمود من {min} إلى {max}',
    'Enter the column spacing from {min} to {max}': 'أدخل التباعد بين الأعمدة من {min} إلى {max}',
    'Equal column width is on: change the first column':
        'خيار تساوي عرض الأعمدة مفعّل: غيّر العمود الأول',
    'One column fills the text area': 'العمود الواحد يملأ مساحة النص',
    'Nothing follows the last column': 'لا شيء يلي العمود الأخير',
    Columns: 'أعمدة',
    Presets: 'إعدادات مسبقة',
    'The text area is too narrow for {n} columns': {
        two: 'لا تتسع مساحة النص لعمودين',
        few: 'لا تتسع مساحة النص لـ{n} أعمدة',
        other: 'لا تتسع مساحة النص لـ{n} عمودًا',
    },
    'Number of columns': 'عدد الأعمدة',
    'Enter the number of columns from 1 to {most}': 'أدخل عدد الأعمدة من 1 إلى {most}',
    'Width and spacing (in)': 'العرض والتباعد (بوصة)',
    'Column number': 'رقم العمود',
    Spacing: 'التباعد',
    'Width of column {n}': 'عرض العمود {n}',
    'Spacing after column {n}': 'التباعد بعد العمود {n}',
    'Equal column width': 'أعمدة متساوية العرض',
    'Line between': 'خط بين الأعمدة',
    'Enter a distance up to {max}, or nothing for Auto.':
        'أدخل مسافة لا تتجاوز {max}، أو اترك المربع فارغًا للقيمة التلقائية.',
    'Line Numbers': 'أرقام الأسطر',
    'Add line numbering': 'إضافة ترقيم الأسطر',
    'Start at': 'البدء بـ',
    'Enter a first number from {min} to {max}.': 'أدخل رقم بداية من {min} إلى {max}.',
    'From text (in)': 'من النص (بوصة)',
    'Count by': 'العد بمقدار',
    'Enter a step from {min} to {max}.': 'أدخل مقدارًا للعد من {min} إلى {max}.',
    Numbering: 'الترقيم',
    'Page Number Settings': 'إعدادات رقم الصفحة',
    'Number format': 'تنسيق الأرقام',
    'Page numbering': 'ترقيم الصفحات',
    'Continue from previous section': 'متابعة من المقطع السابق',
    'First page number': 'رقم الصفحة الأولى',
    'i, ii, iii, …': 'i, ii, iii, …',
    'I, II, III, …': 'I, II, III, …',
    'As in this document ({current})': 'كما في هذا المستند ({current})',
    'Enter a first page number from {min} to {max}.': 'أدخل رقمًا للصفحة الأولى من {min} إلى {max}.',
    'Enter a width from {min} to {max}': 'أدخل عرضًا من {min} إلى {max}',
    'Enter a height from {min} to {max}': 'أدخل ارتفاعًا من {min} إلى {max}',
    'Enter a margin from {min} to {max}': 'أدخل هامشًا من {min} إلى {max}',
    'These margins leave no room for text on this page. Make them smaller.':
        'لا تترك هذه الهوامش مكانًا للنص في هذه الصفحة. اجعلها أصغر.',
    'Page Setup': 'إعداد الصفحة',
    'Paper, orientation, direction, vertical alignment and margins of {sections}. Mirrored margins are for the whole document.':
        'الورق واتجاهه واتجاه الكتابة والمحاذاة العمودية والهوامش في {sections}. أما الهوامش المعكوسة فهي للمستند كله.',
    'the {n} selected sections': {
        one: 'المقطع',
        two: 'المقطعين المحددين',
        other: 'المقاطع المحددة وعددها {n}',
    },
    'Reset to default': 'إعادة التعيين إلى الافتراضي',
    'Paper size': 'حجم الورق',
    'A size of its own: enter the width and the height of the page':
        'حجم خاص: أدخل عرض الصفحة وارتفاعها',
    'Custom size': 'حجم مخصص',
    Orientation: 'الاتجاه',
    Portrait: 'عمودي',
    Landscape: 'أفقي',
    'Section direction': 'اتجاه المقطع',
    'The first column is on the left': 'العمود الأول على اليسار',
    'Left-to-right': 'من اليسار إلى اليمين',
    'The first column is on the right': 'العمود الأول على اليمين',
    'Right-to-left': 'من اليمين إلى اليسار',
    'Vertical alignment': 'المحاذاة العمودية',
    'Where the text of a page stands between the top and the bottom margin. Justified: the paragraphs of a full page are spread over it':
        'موضع نص الصفحة بين الهامشين العلوي والسفلي. عند الضبط تُوزَّع فقرات الصفحة الممتلئة على ارتفاعها',
    'Multiple pages': 'صفحات متعددة',
    'Mirror margins: for a document printed on both sides, the inside margin is at the binding of every page':
        'هوامش معكوسة: لمستند يُطبع على وجهي الورق، يكون الهامش الداخلي عند موضع التجليد في كل صفحة',
    Normal: 'عادي',
    'Mirror margins': 'هوامش معكوسة',
    Units: 'الوحدات',
    Inches: 'بوصات',
    Points: 'نقاط',
    '{n} pt': '{n} نقطة',
    'Page ({unit})': 'الصفحة ({unit})',
    Page: 'الصفحة',
    'Margins ({unit})': 'الهوامش ({unit})',
    Margins: 'الهوامش',
    'Apply to': 'تطبيق على',
    'Selected sections': 'المقاطع المحددة',
    'This section': 'هذا المقطع',
    'Whole document': 'المستند بأكمله',
    'All {n} sections get what you changed here and keep the rest.': {
        two: 'يُطبَّق ما غيّرته هنا على المقطعين، ويبقى ما عداه كما هو.',
        other: 'يُطبَّق ما غيّرته هنا على كل المقاطع وعددها {n}، ويبقى ما عداه كما هو.',
    },
    'All {n} sections get the page setup shown here.': {
        two: 'يُطبَّق إعداد الصفحة المعروض هنا على المقطعين.',
        other: 'يُطبَّق إعداد الصفحة المعروض هنا على كل المقاطع وعددها {n}.',
    },
    'This change cannot be tracked yet: turn off Track Changes first':
        'لا يمكن تعقب هذا التغيير بعد: أوقف تعقب التغييرات أولًا',

    /* Fonts and drop caps */
    'Drop Cap': 'إسقاط الأحرف الاستهلالية',
    'Enter a number of lines from {min} to {max}.': 'أدخل عددًا للأسطر من {min} إلى {max}.',
    'Enter a distance up to {max}.': 'أدخل مسافة لا تتجاوز {max}.',
    Font: 'الخط',
    'Font of the text': 'خط النص',
    'Lines to drop': 'عدد أسطر الإسقاط',
    'Distance from text (in)': 'البعد عن النص (بوصة)',
    'Latin text': 'النص اللاتيني',
    'Latin text style': 'نمط النص اللاتيني',
    'Latin, Greek, Cyrillic and other non-complex scripts.':
        'اللاتينية واليونانية والسيريلية وسائر الكتابات غير المعقدة.',
    'Complex scripts': 'النصوص المعقدة',
    'Complex scripts style': 'نمط النصوص المعقدة',
    'Arabic, Hebrew, Thai and other complex scripts.':
        'العربية والعبرية والتايلاندية وسائر الكتابات المعقدة.',
    '{text}: size must be between {min} and {max} pt.':
        '{text}: يجب أن يكون الحجم بين {min} و{max} نقطة.',
    'Format Latin text and complex-script text (Arabic, Hebrew, …) separately. The toolbar changes both.':
        'تنسيق النص اللاتيني والنص المعقد (العربي والعبري…) كلٌّ على حدة. أما شريط الأدوات فيغيّر الاثنين معًا.',
    'This font comes from the document theme': 'هذا الخط من نسق المستند',
    '(theme)': '(النسق)',
    'Size (pt)': 'الحجم (نقطة)',
    Bold: 'غامق',
    Italic: 'مائل',

    /* Tables and sorting */
    'Insert Table': 'إدراج جدول',
    '{cols} × {rows} table': 'جدول {cols} × {rows}',
    'Enter a number of rows from 1 to {most}.': 'أدخل عددًا للصفوف من 1 إلى {most}.',
    'A table with {cols} columns can have up to {most} rows.':
        'لا يزيد عدد الصفوف على {most} في جدول عدد أعمدته {cols}.',
    Sort: 'فرز',
    '(none)': '(بلا)',
    Text: 'نص',
    Number: 'رقم',
    Date: 'تاريخ',
    Ascending: 'تصاعدي',
    Descending: 'تنازلي',
    'Separate fields at': 'فصل الحقول عند',
    Tabs: 'علامات الجدولة',
    Commas: 'الفواصل',
    Other: 'أخرى',
    'Other separator': 'فاصل آخر',
    'My list has a header row': 'تحتوي القائمة على صف رأس',
    'Sort by column': 'الفرز حسب: العمود',
    'Sort by field': 'الفرز حسب: الحقل',
    'Sort by type': 'الفرز حسب: النوع',
    'Sort by order': 'الفرز حسب: الترتيب',
    'Then by': 'ثم حسب',
    'Then by column': 'ثم حسب: العمود',
    'Then by field': 'ثم حسب: الحقل',
    'Then by type': 'ثم حسب: النوع',
    'Then by order': 'ثم حسب: الترتيب',
    'Then by column 2': 'ثم حسب (2): العمود',
    'Then by field 2': 'ثم حسب (2): الحقل',
    'Then by type 2': 'ثم حسب (2): النوع',
    'Then by order 2': 'ثم حسب (2): الترتيب',
    'Column {n}': 'العمود {n}',
    Paragraphs: 'الفقرات',
    'Field {n}': 'الحقل {n}',

    /* After a crash, and before the document is left */
    '(no stack available)': '(لا يتوفر تتبع للمكدس)',
    'Engine crash': 'تعطّل المحرك',
    'The WASM engine trapped. Your document is kept in the IndexedDB event log and is being restored; nothing is cleared unless you choose to discard it.':
        'توقف محرك WASM بسبب خطأ. مستندك محفوظ في سجل أحداث IndexedDB وتجري استعادته؛ ولن يُمحى شيء ما لم تختر تجاهله.',
    'Stack trace': 'تتبع المكدس',
    'Discard document': 'تجاهل المستند',
    'Confirm: discard unsaved changes': 'تأكيد: تجاهل التغييرات غير المحفوظة',
    Dismiss: 'إخفاء',
    'Reload page (keeps document)': 'إعادة تحميل الصفحة (مع الاحتفاظ بالمستند)',
    'Reload engine': 'إعادة تحميل المحرك',
    'Save your changes?': 'هل تريد حفظ التغييرات؟',
    '“{name}” has changes that are not saved.': 'توجد في «{name}» تغييرات غير محفوظة.',
    '“{name}” may have changes that are not saved.': 'قد توجد في «{name}» تغييرات غير محفوظة.',
    'This document has changes that are not saved.': 'توجد في هذا المستند تغييرات غير محفوظة.',
    'This document may have changes that are not saved.':
        'قد توجد في هذا المستند تغييرات غير محفوظة.',
    'The new document takes its place in this window.': 'سيحل المستند الجديد محله في هذه النافذة.',
    'The file you open takes its place in this window.':
        'سيحل الملف الذي تفتحه محله في هذه النافذة.',
    'Closing it leaves an empty document in this window.':
        'بعد إغلاقه يبقى مستند فارغ في هذه النافذة.',
    'If you don’t save, the changes are lost.': 'إذا لم تحفظ التغييرات فستفقدها.',

    /* Comments and tracked changes */
    'Hide the changes': 'إخفاء التغييرات',
    'Show the changes': 'إظهار التغييرات',
    Anonymous: 'مجهول',
    Comments: 'التعليقات',
    'No comments in this document.': 'لا توجد تعليقات في هذا المستند.',
    'Go to comment': 'الانتقال إلى التعليق',
    'Select the commented text': 'تحديد النص المعلَّق عليه',
    'Show in the document': 'إظهار في المستند',
    'Reply to comment': 'الرد على التعليق',
    Reply: 'رد',
    'Reopen comment': 'إعادة فتح التعليق',
    'Resolve comment': 'حل التعليق',
    Reopen: 'إعادة فتح',
    Resolve: 'حل',
    'Delete comment': 'حذف التعليق',
    'Delete comment (removes its replies too)': 'حذف التعليق (مع الردود عليه)',
    'Reply…': 'اكتب ردًا…',
    Review: 'مراجعة',
    'Close the review column': 'إغلاق عمود المراجعة',
    'Track changes': 'تعقب التغييرات',
    'Track Changes': 'تعقب التغييرات',
    Refresh: 'تحديث',
    'No tracked changes in this document.': 'لا توجد تغييرات متعقبة في هذا المستند.',
    'Go to this change': 'الانتقال إلى هذا التغيير',
    'Accept revision': 'قبول التغيير',
    Accept: 'قبول',
    'Reject revision': 'رفض التغيير',
    Reject: 'رفض',
    Inserted: 'تم الإدراج',
    Deleted: 'تم الحذف',
    Formatted: 'تم التنسيق',
    Replaced: 'تم الاستبدال',
    '{was} with {now}': '{was} بـ {now}',
    'Moved from': 'تم النقل من',
    'Moved to': 'تم النقل إلى',
    'Section formatted': 'تم تنسيق مقطع',
    'Paragraph formatted': 'تم تنسيق فقرة',
    'Paragraph split': 'تم تقسيم فقرة',
    'Paragraph mark formatted': 'تم تنسيق علامة فقرة',
    'Paragraphs merged': 'تم دمج فقرات',
    'Table row deleted': 'تم حذف صف من جدول',
    '{n} table rows deleted': {
        two: 'تم حذف صفين من جدول',
        few: 'تم حذف {n} صفوف من جدول',
        other: 'تم حذف {n} صفًا من جدول',
    },
    'Table row inserted': 'تم إدراج صف في جدول',
    '{n} table rows inserted': {
        two: 'تم إدراج صفين في جدول',
        few: 'تم إدراج {n} صفوف في جدول',
        other: 'تم إدراج {n} صفًا في جدول',
    },
    'Hidden text': 'نص مخفي',
    Header: 'رأس الصفحة',
    Footer: 'تذييل الصفحة',
    'Text box': 'مربع نص',
    Picture: 'صورة',
    Chart: 'مخطط',
    Shape: 'شكل',
    'Horizontal line': 'خط أفقي',
    Watermark: 'علامة مائية',
    'Page break': 'فاصل صفحات',
    'Column break': 'فاصل أعمدة',
    'Line break': 'فاصل أسطر',
    Tab: 'علامة جدولة',
    Space: 'مسافة',
    Object: 'كائن',
    Style: 'نمط',
    List: 'قائمة',
    'Not bold': 'غير غامق',
    'Not italic': 'غير مائل',
    Underline: 'تسطير',
    'Not underlined': 'غير مسطّر',
    Strikethrough: 'يتوسطه خط',
    'No strikethrough': 'لا يتوسطه خط',
    Superscript: 'مرتفع',
    'Not superscript': 'غير مرتفع',
    Subscript: 'منخفض',
    'Not subscript': 'غير منخفض',
    'All caps': 'أحرف كبيرة',
    'Not all caps': 'بدون أحرف كبيرة',
    'Small caps': 'أحرف استهلالية صغيرة',
    'Not small caps': 'بدون أحرف استهلالية صغيرة',
    Hidden: 'مخفي',
    'Not hidden': 'غير مخفي',
    'Font size': 'حجم الخط',
    'Font color': 'لون الخط',
    Highlight: 'تمييز',
    'No highlight': 'بدون تمييز',
    'Character spacing': 'تباعد الأحرف',
    Centered: 'توسيط',
    Justified: 'ضبط',
    'Aligned left': 'محاذاة إلى اليسار',
    'Aligned right': 'محاذاة إلى اليمين',
    Indent: 'مسافة بادئة',
    'Text direction': 'اتجاه النص',
    Borders: 'حدود',
    Shading: 'تظليل',
    'Line and page breaks': 'فواصل الأسطر والصفحات',
    'Outline level': 'مستوى المخطط التفصيلي',

    /* Content controls */
    text: 'نص',
    'check box': 'خانة اختيار',
    'drop-down list': 'قائمة منسدلة',
    'combo box': 'مربع تحرير وسرد',
    date: 'تاريخ',
    picture: 'صورة',
    'repeating section': 'مقطع متكرر',
    'item of a repeating section': 'عنصر في مقطع متكرر',
    'content control': 'عنصر تحكم بالمحتوى',
    ticked: 'محددة',
    'not ticked': 'غير محددة',
    locked: 'مقفل',
    '{what}. Space changes it.': '{what}. لتغييرها اضغط مفتاح المسافة.',
    '{what}. Alt+Down opens the list.': '{what}. لفتح القائمة اضغط Alt+السهم لأسفل.',
    '{what}. Alt+Down opens the calendar.': '{what}. لفتح التقويم اضغط Alt+السهم لأسفل.',
    'Choose a date': 'اختيار تاريخ',
    'Choose an item': 'اختيار عنصر',
    'Choose a date: {title}': 'اختيار تاريخ: {title}',
    'Choose an item: {title}': 'اختيار عنصر: {title}',
    'The content of this control is locked': 'محتوى عنصر التحكم هذا مقفل',
    'The list has no items.': 'القائمة فارغة.',
    'Previous month': 'الشهر السابق',
    'Next month': 'الشهر التالي',
    Today: 'اليوم',

    /* The card of a link */
    'Copy link': 'نسخ الارتباط',
    Copied: 'تم النسخ',
    'Edit link': 'تحرير الارتباط',

    /* The Navigation pane */
    Navigation: 'التنقل',
    'Close navigation': 'إغلاق جزء التنقل',
    'Close (Esc)': 'إغلاق (Esc)',
    'Search in document': 'بحث في المستند',
    'Search headings': 'بحث في العناوين',
    'Clear search': 'مسح البحث',
    Clear: 'مسح',
    'Search options': 'خيارات البحث',
    'Replace with': 'استبدال بـ',
    'Nothing found to replace': 'لم يُعثر على ما يمكن استبداله',
    'Replace this result and go to the next': 'استبدال هذه النتيجة والانتقال إلى التالية',
    Replace: 'استبدال',
    'Replace every result': 'استبدال كل النتائج',
    'Replace All': 'استبدال الكل',
    'Previous result': 'النتيجة السابقة',
    'Previous (Shift+Enter)': 'السابق (Shift+Enter)',
    'Next result': 'النتيجة التالية',
    'Next (F3)': 'التالي (F3)',
    'Search for a word or phrase in your document.': 'ابحث عن كلمة أو عبارة في مستندك.',
    'Earlier results': 'نتائج سابقة',
    Results: 'النتائج',
    'This text box cannot be opened from here yet.': 'لا يمكن فتح مربع النص هذا من هنا بعد.',
    'More results': 'مزيد من النتائج',
    'This document has no headings. A paragraph with a heading style is listed here.':
        'لا توجد عناوين في هذا المستند. تظهر هنا كل فقرة لها نمط عنوان.',
    'No heading holds this text.': 'لا يحتوي أي عنوان على هذا النص.',
    'Find and replace (Ctrl+F)': 'بحث واستبدال (Ctrl+F)',
    Find: 'بحث',
    'The headings of the document, to go from one to another':
        'عناوين المستند، للانتقال من أحدها إلى الآخر',
    'No results': 'لا توجد نتائج',
    'Result {n} of {count}': 'النتيجة {n} من {count}',
    '{n} results': {
        one: 'نتيجة واحدة',
        two: 'نتيجتان',
        few: '{n} نتائج',
        other: '{n} نتيجة',
    },
    'Match case': 'مطابقة حالة الأحرف',
    'Whole words only': 'الكلمات بأكملها فقط',
    'Match Arabic harakat': 'مطابقة الحركات',
    'Treat أ إ آ ا, ي ى and ة ه as the same': 'عدم التمييز بين أ إ آ ا، وبين ي ى، وبين ة ه',
    "'{from}' was removed in {n} places.": {
        one: 'أُزيل «{from}» من موضع واحد.',
        two: 'أُزيل «{from}» من موضعين.',
        few: 'أُزيل «{from}» من {n} مواضع.',
        other: 'أُزيل «{from}» من {n} موضعًا.',
    },
    "'{from}' was replaced with '{to}' in {n} places.": {
        one: 'استُبدل «{from}» بـ «{to}» في موضع واحد.',
        two: 'استُبدل «{from}» بـ «{to}» في موضعين.',
        few: 'استُبدل «{from}» بـ «{to}» في {n} مواضع.',
        other: 'استُبدل «{from}» بـ «{to}» في {n} موضعًا.',
    },
    '{n} places in a protected part of the document stayed as before.': {
        one: 'بقي موضع واحد في جزء محمي من المستند كما كان.',
        two: 'بقي موضعان في جزء محمي من المستند كما كانا.',
        few: 'بقيت {n} مواضع في جزء محمي من المستند كما كانت.',
        other: 'بقي {n} موضعًا في جزء محمي من المستند كما كان.',
    },
    'All done!': 'تم!',
    'Nothing was replaced': 'لم يُستبدل شيء',

    /* Status bar, zoom and view */
    'That page could not be opened. Try again.': 'تعذّر فتح هذه الصفحة. حاول مرة أخرى.',
    'That page could not be opened because the editor restarted. Try again.':
        'تعذّر فتح هذه الصفحة لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'Going to page {page}…': 'جارٍ الانتقال إلى الصفحة {page}…',
    'Page {page} of {count}. Go to page': 'الصفحة {page} من {count}. الانتقال إلى صفحة',
    'Page {page} of at least {count}. Go to page':
        'الصفحة {page} من {count} على الأقل. الانتقال إلى صفحة',
    'Go to page': 'الانتقال إلى صفحة',
    'Page {page} of {count}': 'الصفحة {page} من {count}',
    'of {count}': 'من {count}',
    Go: 'انتقال',
    'This document has {n} pages.': {
        one: 'في هذا المستند صفحة واحدة.',
        two: 'في هذا المستند صفحتان.',
        few: 'في هذا المستند {n} صفحات.',
        other: 'في هذا المستند {n} صفحة.',
    },
    'This document has no page {page}.': 'لا توجد صفحة {page} في هذا المستند.',
    'Type a page number.': 'اكتب رقم صفحة.',
    'Type the page as a number, for example 3.': 'اكتب الصفحة رقمًا، مثل 3.',
    'Page numbers start at 1.': 'تبدأ أرقام الصفحات من 1.',
    '{selected} of {n} words': {
        one: '{selected} من كلمة واحدة',
        two: '{selected} من كلمتين',
        few: '{selected} من {n} كلمات',
        other: '{selected} من {n} كلمة',
    },
    '{n} words': {
        one: 'كلمة واحدة',
        two: 'كلمتان',
        few: '{n} كلمات',
        other: '{n} كلمة',
    },
    'The section the caret is in': 'المقطع الذي فيه المؤشر',
    'Section {section} of {count}': 'المقطع {section} من {count}',
    'Words, without headers, footers, text boxes and tracked deletions':
        'عدد الكلمات، من دون رؤوس الصفحات وتذييلاتها ومربعات النص والمحذوفات المتعقبة',
    'Read-only': 'للقراءة فقط',
    'This document is protected: it can be read but not edited.':
        'هذا المستند محمي: يمكن قراءته ولا يمكن تحريره.',
    'Comments only': 'التعليقات فقط',
    'This document is protected: you can add comments, but not change its text.':
        'هذا المستند محمي: يمكنك إضافة تعليقات، ولا يمكنك تغيير نصه.',
    'Tracked changes only': 'التغييرات المتعقبة فقط',
    'This document is protected: every edit is recorded as a tracked change, and Track Changes cannot be turned off.':
        'هذا المستند محمي: يُسجَّل كل تحرير كتغيير متعقَّب، ولا يمكن إيقاف تعقب التغييرات.',
    'Filling in forms': 'تعبئة النماذج',
    'This document is protected: only its form fields and content controls can be edited.':
        'هذا المستند محمي: لا يمكن تحرير سوى حقول النماذج وعناصر التحكم بالمحتوى فيه.',
    'Protected document: {how}': 'مستند محمي: {how}',
    Language: 'اللغة',
    'Language of the selected text': 'لغة النص المحدد',
    'English (US)': 'الإنجليزية (الولايات المتحدة)',
    'English (UK)': 'الإنجليزية (المملكة المتحدة)',
    'Arabic (EG)': 'العربية (مصر)',
    'Arabic (SA)': 'العربية (السعودية)',
    French: 'الفرنسية',
    German: 'الألمانية',
    Spanish: 'الإسبانية',
    'Chinese (Simplified)': 'الصينية (المبسطة)',
    'The ruler above the page: indents and tab stops':
        'المسطرة فوق الصفحة: المسافات البادئة وعلامات الجدولة',
    Ruler: 'المسطرة',
    Light: 'فاتح',
    Dark: 'داكن',
    'Same as system': 'مثل النظام',
    'Light or dark controls; the page stays white': 'عناصر تحكم فاتحة أو داكنة؛ وتبقى الصفحة بيضاء',
    'Dark Mode': 'الوضع الداكن',
    'Pages, words, characters and paragraphs of the document':
        'صفحات المستند وكلماته وأحرفه وفقراته',
    'Word Count': 'عدد الكلمات',
    'Word count': 'عدد الكلمات',
    Pages: 'الصفحات',
    'Words in the selection': 'الكلمات في التحديد',
    Words: 'الكلمات',
    'Characters (with spaces)': 'الأحرف (مع المسافات)',
    'Without headers, footers, text boxes and deleted text.':
        'من دون رؤوس الصفحات وتذييلاتها ومربعات النص والنص المحذوف.',
    Zoom: 'تكبير/تصغير',
    'Zoom out': 'تصغير',
    'Zoom level': 'نسبة التكبير/التصغير',
    'Zoom in': 'تكبير',
    'Fit page width': 'ملاءمة عرض الصفحة',
    'Fit page width to the window': 'ملاءمة عرض الصفحة مع النافذة',
    'How large the page is': 'حجم الصفحة على الشاشة',
    'Keep the page as wide as the window': 'إبقاء الصفحة بعرض النافذة',
    'Page width': 'عرض الصفحة',
    'Zoom to 100%': 'تكبير/تصغير إلى 100%',
    'Editor input': 'منطقة إدخال المحرر',

    /* Why nothing was changed */
    'This deletion could not be tracked, so nothing was changed — select the text again, or turn off Track Changes.':
        'تعذّر تعقب هذا الحذف، لذلك لم يتغير شيء. حدد النص مرة أخرى، أو أوقف تعقب التغييرات.',
    'This change cannot be tracked yet, so nothing was changed — turn off Track Changes to make it.':
        'لا يمكن تعقب هذا التغيير بعد، لذلك لم يتغير شيء. أوقف تعقب التغييرات لإجرائه.',
    'The page shows the original, where an edit would not show, so nothing was changed — choose another markup view to edit.':
        'تعرض الصفحة الأصل، ولن يظهر التحرير فيه، لذلك لم يتغير شيء. اختر عرضًا آخر للعلامات كي تحرر.',
    'Nothing is selected, so nothing was changed — click in the text and try again.':
        'لا يوجد تحديد، لذلك لم يتغير شيء. انقر داخل النص وحاول مرة أخرى.',
    'That spot is no longer in a paragraph, so nothing was changed — click in the text and try again.':
        'لم يعد هذا الموضع داخل فقرة، لذلك لم يتغير شيء. انقر داخل النص وحاول مرة أخرى.',
    'That is not available while editing a note, text box, header or footer — click back into the document body first.':
        'لا يتوفر ذلك أثناء تحرير حاشية أو مربع نص أو رأس صفحة أو تذييلها. انقر داخل نص المستند أولًا.',
    'That is not supported inside a table cell yet — place the cursor outside the table.':
        'لا يمكن ذلك داخل خلية جدول بعد. ضع المؤشر خارج الجدول.',
    'There is no field at the cursor — place the cursor inside a field first.':
        'لا يوجد حقل عند المؤشر. ضع المؤشر داخل حقل أولًا.',
    'The item you were changing no longer exists, so nothing was changed — select it again.':
        'لم يعد العنصر الذي كنت تغيّره موجودًا، لذلك لم يتغير شيء. حدده مرة أخرى.',
    'This only works while editing a header or footer — double-click a header or footer first.':
        'لا يعمل ذلك إلا أثناء تحرير رأس الصفحة أو تذييلها. انقر نقرًا مزدوجًا فوق أحدهما أولًا.',
    'That is not supported here, so nothing was changed.': 'لا يمكن ذلك هنا، لذلك لم يتغير شيء.',
    'That value is outside the allowed range, so nothing was changed.':
        'هذه القيمة خارج النطاق المسموح به، لذلك لم يتغير شيء.',
    'That needs some text, but none was given — nothing was changed.':
        'يلزم نص لذلك ولم يُدخَل أي نص، لذلك لم يتغير شيء.',
    'Text boxes cannot be nested any deeper — nothing was changed.':
        'لا يمكن أن تتداخل مربعات النص أكثر من ذلك، لذلك لم يتغير شيء.',
    'The editor is still getting ready — wait a moment and try again.':
        'ما زال المحرر قيد التجهيز. انتظر لحظة ثم حاول مرة أخرى.',
    'That feature is not available yet — nothing was changed.':
        'هذه الميزة غير متوفرة بعد، لذلك لم يتغير شيء.',
    'Something went wrong inside the editor and nothing was changed — try again, and save your work if it persists.':
        'حدث خطأ داخل المحرر ولم يتغير شيء. حاول مرة أخرى، واحفظ عملك إذا تكرر ذلك.',
    'A value was not valid (a number, or text holding a character a document cannot contain), so nothing was changed — try again, and save your work if it keeps happening.':
        'إحدى القيم غير صالحة (رقم، أو نص فيه حرف لا يمكن أن يحتويه مستند)، لذلك لم يتغير شيء. حاول مرة أخرى، واحفظ عملك إذا تكرر ذلك.',
    'The content of this control is locked, so nothing was changed.':
        'محتوى عنصر التحكم هذا مقفل، لذلك لم يتغير شيء.',
    'This control is locked and cannot be deleted. Its content can still be changed.':
        'عنصر التحكم هذا مقفل ولا يمكن حذفه. وما زال بإمكانك تغيير محتواه.',
    'Nothing can be typed here — choose a value from the list, or tick the box with Space.':
        'لا يمكن الكتابة هنا. اختر قيمة من القائمة، أو حدد الخانة بمفتاح المسافة.',
    'This field is full: it takes no more characters.': 'هذا الحقل ممتلئ: لا يتسع لمزيد من الأحرف.',
    'With these pictures the document would get too large to be opened again, so nothing was changed — make the pictures smaller first.':
        'بهذه الصور يصبح المستند أكبر من أن يُفتح مرة أخرى، لذلك لم يتغير شيء. صغّر الصور أولًا.',
    'read-only': 'للقراءة فقط',
    'comments only': 'التعليقات فقط',
    'tracked changes only': 'التغييرات المتعقبة فقط',
    'filling in forms': 'تعبئة النماذج',
    'Not available in the Original view: choose another markup view to edit':
        'غير متوفر في عرض الأصل: اختر عرضًا آخر للعلامات كي تحرر',
    'Not available: the content of this control is locked': 'غير متوفر: محتوى عنصر التحكم هذا مقفل',
    'Not available: this document is protected ({why})': 'غير متوفر: هذا المستند محمي ({why})',
    'Not available inside headers, footers, notes and text boxes: this document is protected ({why})':
        'غير متوفر داخل رؤوس الصفحات وتذييلاتها والحواشي ومربعات النص: هذا المستند محمي ({why})',
    'This address contains characters that are not allowed.':
        'يحتوي هذا العنوان على أحرف غير مسموح بها.',
    'Type the name of a bookmark after #.': 'اكتب اسم إشارة مرجعية بعد #.',
    'Only web (https://), e-mail (mailto:), ftp and phone (tel:) addresses can be linked.':
        'لا يمكن الارتباط إلا بعناوين الويب (https://) والبريد الإلكتروني (mailto:) وftp والهاتف (tel:).',
    'This address is not complete.': 'هذا العنوان غير مكتمل.',
    'Type a full address, such as https://example.com.':
        'اكتب عنوانًا كاملًا، مثل https://example.com.',

    /* Opening */
    'This document is too large or too deeply nested to open safely.':
        'هذا المستند أكبر أو أعمق تداخلًا من أن يُفتح بأمان.',
    'This document is encrypted with a password. Open it from the File menu to enter the password.':
        'هذا المستند مشفّر بكلمة مرور. افتحه من قائمة «ملف» لإدخال كلمة المرور.',
    'The password does not open this document.': 'كلمة المرور لا تفتح هذا المستند.',
    'This document is damaged and cannot be opened: {why}': 'هذا المستند تالف ولا يمكن فتحه: {why}',
    '“{name}” could not be read. It may have been moved or changed since you chose it, or it is a folder.':
        'تعذّرت قراءة «{name}». ربما نُقل أو تغيّر منذ أن اخترته، أو أنه مجلد.',
    '“{name}” could not be opened because the editor restarted. Try again.':
        'تعذّر فتح «{name}» لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'Opened with {n} issues': {
        one: 'فُتح الملف مع مشكلة واحدة',
        two: 'فُتح الملف مع مشكلتين',
        few: 'فُتح الملف مع {n} مشكلات',
        other: 'فُتح الملف مع {n} مشكلة',
    },
    Details: 'التفاصيل',
    'Dismiss open issues notice': 'إخفاء الإشعار بمشكلات الفتح',
    'A table is nested too deeply to edit; it is kept as-is and saved unchanged.':
        'أحد الجداول متداخل بعمق لا يسمح بتحريره؛ تُرك كما هو ويُحفظ من دون تغيير.',
    'A measurement could not be read; the default value is used instead.':
        'تعذّرت قراءة أحد القياسات؛ واستُخدمت القيمة الافتراضية بدلًا منه.',
    'A measurement was out of range and has been limited to the nearest valid value.':
        'كان أحد القياسات خارج النطاق، فاستُخدمت أقرب قيمة صالحة.',
    'A field was not closed properly; it was closed at the end of its paragraph.':
        'لم يكن أحد الحقول مغلقًا إغلاقًا صحيحًا؛ وقد أُغلق عند نهاية فقرته.',
    'A stray field marker with no field was ignored.': 'تم تجاهل علامة حقل لا حقل لها.',
    'Fields are nested too deeply; the innermost levels are shown as code.':
        'الحقول متداخلة بعمق زائد؛ وتظهر مستوياتها الداخلية كرموز.',
    'A part of the file uses unusual XML namespace prefixes; it was read after normalising them and will be rewritten on save.':
        'يستخدم جزء من الملف بادئات غير مألوفة لمساحات أسماء XML؛ قُرئ بعد توحيدها، وستُعاد كتابته عند الحفظ.',
    'The main document part is not a Word document body; it opened empty.':
        'الجزء الرئيسي في الملف ليس نص مستند Word؛ لذلك فُتح فارغًا.',
    "The file's main-part relationship points at a missing part; the standard location was used.":
        'تشير علاقة الجزء الرئيسي في الملف إلى جزء مفقود؛ لذلك استُخدم الموقع القياسي.',
    'A relationship pointing outside the file was ignored.': 'تم تجاهل علاقة تشير إلى خارج الملف.',
    'A part of the file is not well-formed XML; what could be repaired was repaired, and a repaired part will be rewritten on save.':
        'جزء من الملف ليس بصيغة XML سليمة؛ أُصلح ما أمكن إصلاحه، وستُعاد كتابة الجزء المُصلَح عند الحفظ.',
    'Not imported from this Word 97-2003 (.doc) file': 'لم يُستورد من ملف Word 97-2003 (.doc) هذا',
    'A picture was not loaded': 'لم تُحمَّل إحدى الصور',
    'This document was imported from the Word 97-2003 (.doc) format. Content that is not supported yet is listed below; saving writes a .docx file.':
        'استُورد هذا المستند من تنسيق Word 97-2003 (.doc). المحتوى غير المدعوم بعد مدرج أدناه؛ وعند الحفظ يُكتب ملف .docx.',
    '{n} pictures were not loaded; the text is complete.': {
        one: 'لم تُحمَّل صورة واحدة؛ النص كامل.',
        two: 'لم تُحمَّل صورتان؛ النص كامل.',
        few: 'لم تُحمَّل {n} صور؛ النص كامل.',
        other: 'لم تُحمَّل {n} صورة؛ النص كامل.',
    },
    'Add a missing picture with Insert → Image.': 'أضف الصورة الناقصة من إدراج ← صورة.',
    'Some values in this file could not be read as written and were corrected or ignored.':
        'تعذّرت قراءة بعض القيم في هذا الملف كما كُتبت، فصُحّحت أو أُهملت.',

    /* Text no font here has */
    Japanese: 'اليابانية',
    Chinese: 'الصينية',
    Korean: 'الكورية',
    Thai: 'التايلاندية',
    'Devanagari (Hindi)': 'الديفاناغارية (الهندية)',
    Bengali: 'البنغالية',
    Tamil: 'التاميلية',
    Telugu: 'التيلوغوية',
    Malayalam: 'المالايالامية',
    Kannada: 'الكانادية',
    Gujarati: 'الغوجاراتية',
    'Gurmukhi (Punjabi)': 'الغورموخية (البنجابية)',
    Sinhala: 'السنهالية',
    'Myanmar (Burmese)': 'الميانمارية (البورمية)',
    Khmer: 'الخميرية',
    Lao: 'اللاوية',
    Tibetan: 'التبتية',
    'Ethiopic (Amharic)': 'الإثيوبية (الأمهرية)',
    Armenian: 'الأرمنية',
    Georgian: 'الجورجية',
    Hebrew: 'العبرية',
    Arabic: 'العربية',
    '{scripts} text': 'نص بالكتابة {scripts}',
    letters: 'أحرف',
    symbols: 'رموز',
    '{text}, and {rest}': '{text}، و{rest}',
    'No font for the {what}': 'لا يوجد خط لعرض {what}',
    'This document has {what}. No font for it is loaded, so it is shown as boxes; the text itself is kept and saved.':
        'يحتوي هذا المستند على {what}. لا يوجد خط محمَّل يعرضه، لذلك يظهر على شكل مربعات؛ أما النص نفسه فيبقى ويُحفظ.',
    'Another application that has the font, such as Word, shows it in the saved file.':
        'يعرضه تطبيق آخر لديه الخط، مثل Word، في الملف المحفوظ.',
    'the server stopped answering': 'توقف الخادم عن الرد',

    /* Saving, exporting and printing */
    'Saving “{name}”…': 'جارٍ حفظ «{name}»…',
    'Saved “{name}”.': 'تم حفظ «{name}».',
    'Waiting for a font this document uses. Printed now, its characters would be missing.':
        'في انتظار خط يستخدمه هذا المستند. إذا طُبع الآن فستنقصه أحرف هذا الخط.',
    'Waiting for a font this document uses. Exported now, its characters would be missing.':
        'في انتظار خط يستخدمه هذا المستند. إذا صُدِّر الآن فستنقصه أحرف هذا الخط.',
    'Print now': 'طباعة الآن',
    'Export now': 'تصدير الآن',
    'The browser needs one more click before it shows your files.':
        'يحتاج المستعرض إلى نقرة أخرى قبل أن يعرض ملفاتك.',
    'Choose a file…': 'اختيار ملف…',
    'The browser blocked the tab with the pages to print.':
        'حظر المستعرض علامة التبويب التي فيها الصفحات المراد طباعتها.',
    'Open it': 'فتحها',
    'This browser cannot show a PDF, so the document was downloaded as one. Open that file to print it.':
        'لا يستطيع هذا المستعرض عرض ملف PDF، لذلك تم تنزيل المستند بهذا التنسيق. افتح الملف لطباعته.',
    '{n} characters could not be saved and were replaced.': {
        one: 'تعذّر حفظ حرف واحد فاستُبدل.',
        two: 'تعذّر حفظ حرفين فاستُبدلا.',
        few: 'تعذّر حفظ {n} أحرف فاستُبدلت.',
        other: 'تعذّر حفظ {n} حرفًا فاستُبدلت.',
    },
    '{n} form-field or content-control markers could not be placed exactly and were moved to the nearest valid position.': {
        one:
            'تعذّر وضع علامة واحدة لحقل نموذج أو عنصر تحكم بالمحتوى في موضعها تمامًا، فنُقلت إلى أقرب موضع صالح.',
        two:
            'تعذّر وضع علامتين لحقول نماذج أو عناصر تحكم بالمحتوى في موضعيهما تمامًا، فنُقلتا إلى أقرب موضع صالح.',
        few:
            'تعذّر وضع {n} علامات لحقول نماذج أو عناصر تحكم بالمحتوى في مواضعها تمامًا، فنُقلت إلى أقرب موضع صالح.',
        other:
            'تعذّر وضع {n} علامة لحقول نماذج أو عناصر تحكم بالمحتوى في مواضعها تمامًا، فنُقلت إلى أقرب موضع صالح.',
    },
    '{n} content controls were widened to keep the file valid.': {
        one: 'وُسّع عنصر تحكم واحد بالمحتوى ليبقى الملف صالحًا.',
        two: 'وُسّع عنصرا تحكم بالمحتوى ليبقى الملف صالحًا.',
        few: 'وُسّعت {n} عناصر تحكم بالمحتوى ليبقى الملف صالحًا.',
        other: 'وُسّع {n} عنصر تحكم بالمحتوى ليبقى الملف صالحًا.',
    },
    'Your file was saved with repairs': 'حُفظ ملفك بعد إصلاحات',
    'The saved file differs from the document on screen:':
        'يختلف الملف المحفوظ عن المستند المعروض على الشاشة:',
    'Review the affected text, then save again.': 'راجع النص المتأثر، ثم احفظ مرة أخرى.',
    '{n} pictures have no data in the document.': {
        one: 'صورة واحدة بلا بيانات في المستند.',
        two: 'صورتان بلا بيانات في المستند.',
        few: '{n} صور بلا بيانات في المستند.',
        other: '{n} صورة بلا بيانات في المستند.',
    },
    '{n} pictures are in a format a PDF cannot carry ({formats}).': {
        one: 'صورة واحدة بتنسيق لا يمكن لملف PDF أن يحمله ({formats}).',
        two: 'صورتان بتنسيق لا يمكن لملف PDF أن يحمله ({formats}).',
        few: '{n} صور بتنسيق لا يمكن لملف PDF أن يحمله ({formats}).',
        other: '{n} صورة بتنسيق لا يمكن لملف PDF أن يحمله ({formats}).',
    },
    '{n} pictures are in a format a PDF cannot carry.': {
        one: 'صورة واحدة بتنسيق لا يمكن لملف PDF أن يحمله.',
        two: 'صورتان بتنسيق لا يمكن لملف PDF أن يحمله.',
        few: '{n} صور بتنسيق لا يمكن لملف PDF أن يحمله.',
        other: '{n} صورة بتنسيق لا يمكن لملف PDF أن يحمله.',
    },
    '{n} pictures use colours or a compression this kind of PDF cannot carry (CMYK, for example).': {
        one: 'صورة واحدة بألوان أو بضغط لا يمكن لهذا النوع من ملفات PDF أن يحملها (مثل CMYK).',
        two: 'صورتان بألوان أو بضغط لا يمكن لهذا النوع من ملفات PDF أن يحملها (مثل CMYK).',
        few: '{n} صور بألوان أو بضغط لا يمكن لهذا النوع من ملفات PDF أن يحملها (مثل CMYK).',
        other: '{n} صورة بألوان أو بضغط لا يمكن لهذا النوع من ملفات PDF أن يحملها (مثل CMYK).',
    },
    '{n} pictures are damaged and could not be read.': {
        one: 'صورة واحدة تالفة تعذّرت قراءتها.',
        two: 'صورتان تالفتان تعذّرت قراءتهما.',
        few: '{n} صور تالفة تعذّرت قراءتها.',
        other: '{n} صورة تالفة تعذّرت قراءتها.',
    },
    '{n} pictures have too many pixels for a PDF.': {
        one: 'صورة واحدة بعدد من وحدات البكسل يفوق ما يتسع له ملف PDF.',
        two: 'صورتان بعدد من وحدات البكسل يفوق ما يتسع له ملف PDF.',
        few: '{n} صور بعدد من وحدات البكسل يفوق ما يتسع له ملف PDF.',
        other: '{n} صورة بعدد من وحدات البكسل يفوق ما يتسع له ملف PDF.',
    },
    '{n} pictures were left out because the document holds more picture data than one PDF can take.': {
        one: 'تُركت صورة واحدة لأن بيانات الصور في المستند أكثر مما يتسع له ملف PDF واحد.',
        two: 'تُركت صورتان لأن بيانات الصور في المستند أكثر مما يتسع له ملف PDF واحد.',
        few: 'تُركت {n} صور لأن بيانات الصور في المستند أكثر مما يتسع له ملف PDF واحد.',
        other: 'تُركت {n} صورة لأن بيانات الصور في المستند أكثر مما يتسع له ملف PDF واحد.',
    },
    '{n} characters use a font that could not be put in the PDF.': {
        one: 'حرف واحد بخط تعذّر وضعه في ملف PDF.',
        two: 'حرفان بخط تعذّر وضعه في ملف PDF.',
        few: '{n} أحرف بخط تعذّر وضعه في ملف PDF.',
        other: '{n} حرفًا بخط تعذّر وضعه في ملف PDF.',
    },
    '{n} characters are in none of the fonts that are loaded: {which}': {
        one: 'حرف واحد لا يوجد في أي من الخطوط المحمّلة: {which}',
        two: 'حرفان لا يوجدان في أي من الخطوط المحمّلة: {which}',
        few: '{n} أحرف لا توجد في أي من الخطوط المحمّلة: {which}',
        other: '{n} حرفًا لا توجد في أي من الخطوط المحمّلة: {which}',
    },
    '{n} characters are in none of the fonts that are loaded.': {
        one: 'حرف واحد لا يوجد في أي من الخطوط المحمّلة.',
        two: 'حرفان لا يوجدان في أي من الخطوط المحمّلة.',
        few: '{n} أحرف لا توجد في أي من الخطوط المحمّلة.',
        other: '{n} حرفًا لا توجد في أي من الخطوط المحمّلة.',
    },
    '{n} characters have no usable position on the page.': {
        one: 'حرف واحد من دون موضع صالح في الصفحة.',
        two: 'حرفان من دون موضع صالح في الصفحة.',
        few: '{n} أحرف من دون موضع صالح في الصفحة.',
        other: '{n} حرفًا من دون موضع صالح في الصفحة.',
    },
    '{n} see-through fills or lines are solid, so what lies under them does not show.': {
        one: 'تظهر إحدى التعبئات أو الخطوط الشفافة معتمة، فلا يُرى ما تحتها.',
        other: 'يظهر {n} من التعبئات أو الخطوط الشفافة معتمًا، فلا يُرى ما تحتها.',
    },
    '{n} pictures have no alternative text: a screen reader only says that there is an image.': {
        one: 'صورة واحدة بلا نص بديل: لا يقول برنامج قراءة الشاشة سوى أن هناك صورة.',
        two: 'صورتان بلا نص بديل: لا يقول برنامج قراءة الشاشة سوى أن هناك صورة.',
        few: '{n} صور بلا نص بديل: لا يقول برنامج قراءة الشاشة سوى أن هناك صورة.',
        other: '{n} صورة بلا نص بديل: لا يقول برنامج قراءة الشاشة سوى أن هناك صورة.',
    },
    'The file is larger than usual; nothing is missing from it.':
        'الملف أكبر من المعتاد؛ ولا ينقصه شيء.',
    'Save the missing pictures as PNG or JPEG files and insert them again, then export or print once more.':
        'احفظ الصور الناقصة كملفات PNG أو JPEG وأدرجها مرة أخرى، ثم صدّر أو اطبع من جديد.',
    'Try another font for that text, or save the document as a Word file and print it from an application that has the font.':
        'جرّب خطًا آخر لهذا النص، أو احفظ المستند كملف Word واطبعه من تطبيق لديه الخط.',
    'This kind of PDF has no transparency. Export as PDF/A-2u to keep it.':
        'لا يدعم هذا النوع من ملفات PDF الشفافية. صدّر بتنسيق PDF/A-2u للاحتفاظ بها.',
    'The PDF has pictures without a description': 'في ملف PDF صور بلا وصف',
    'The PDF shows everything, but not everyone can read it:':
        'يعرض ملف PDF كل شيء، لكن لا يستطيع الجميع قراءته:',
    'Add alternative text to the pictures in Word, then export again.':
        'أضف نصًا بديلًا إلى الصور في Word، ثم صدّر مرة أخرى.',
    'Some of the document is missing from the PDF': 'جزء من المستند ناقص من ملف PDF',
    'What was left out of the export or print, and why:':
        'ما لم يدخل في التصدير أو الطباعة، والسبب:',

    /* Pasting */
    '{n} pictures are larger than 16 MiB, too large to paste.': {
        one: 'صورة واحدة بحجم يزيد على 16 MiB، وهو أكبر من أن يُلصق.',
        two: 'صورتان بحجم يزيد على 16 MiB، وهو أكبر من أن يُلصق.',
        few: '{n} صور بحجم يزيد على 16 MiB، وهو أكبر من أن يُلصق.',
        other: '{n} صورة بحجم يزيد على 16 MiB، وهو أكبر من أن يُلصق.',
    },
    '{n} pictures are in a format the editor cannot paste (only PNG, JPEG, GIF and WebP pictures can be pasted).': {
        one: 'صورة واحدة بتنسيق لا يستطيع المحرر لصقه (يمكن لصق صور PNG وJPEG وGIF وWebP فقط).',
        two: 'صورتان بتنسيق لا يستطيع المحرر لصقه (يمكن لصق صور PNG وJPEG وGIF وWebP فقط).',
        few: '{n} صور بتنسيق لا يستطيع المحرر لصقه (يمكن لصق صور PNG وJPEG وGIF وWebP فقط).',
        other: '{n} صورة بتنسيق لا يستطيع المحرر لصقه (يمكن لصق صور PNG وJPEG وGIF وWebP فقط).',
    },
    '{n} pictures were only linked to a web address; the editor does not download pictures from the web.': {
        one: 'صورة واحدة مرتبطة بعنوان ويب فقط؛ ولا ينزّل المحرر الصور من الويب.',
        two: 'صورتان مرتبطتان بعنوان ويب فقط؛ ولا ينزّل المحرر الصور من الويب.',
        few: '{n} صور مرتبطة بعناوين ويب فقط؛ ولا ينزّل المحرر الصور من الويب.',
        other: '{n} صورة مرتبطة بعناوين ويب فقط؛ ولا ينزّل المحرر الصور من الويب.',
    },
    '{n} pictures were only linked to a file the editor cannot open (the copy carried no picture data).': {
        one: 'صورة واحدة مرتبطة فقط بملف لا يستطيع المحرر فتحه (لم تحمل النسخة بيانات الصورة).',
        two: 'صورتان مرتبطتان فقط بملفات لا يستطيع المحرر فتحها (لم تحمل النسخة بيانات الصور).',
        few: '{n} صور مرتبطة فقط بملفات لا يستطيع المحرر فتحها (لم تحمل النسخة بيانات الصور).',
        other: '{n} صورة مرتبطة فقط بملفات لا يستطيع المحرر فتحها (لم تحمل النسخة بيانات الصور).',
    },
    '{n} pictures carried no picture data.': {
        one: 'صورة واحدة بلا بيانات صورة.',
        two: 'صورتان بلا بيانات صورة.',
        few: '{n} صور بلا بيانات صورة.',
        other: '{n} صورة بلا بيانات صورة.',
    },
    '{n} pictures are too much for one paste.': {
        one: 'صورة واحدة فوق ما تتسع له عملية لصق واحدة.',
        two: 'صورتان فوق ما تتسع له عملية لصق واحدة.',
        few: '{n} صور فوق ما تتسع له عملية لصق واحدة.',
        other: '{n} صورة فوق ما تتسع له عملية لصق واحدة.',
    },
    '{n} drawings are of a kind that cannot be copied yet (SmartArt, an embedded object); only the text was pasted.': {
        one: 'رسم واحد من نوع لا يمكن نسخه بعد (SmartArt أو كائن مضمّن)؛ لُصق النص فقط.',
        two: 'رسمان من نوع لا يمكن نسخه بعد (SmartArt أو كائن مضمّن)؛ لُصق النص فقط.',
        few: '{n} رسومات من نوع لا يمكن نسخه بعد (SmartArt أو كائن مضمّن)؛ لُصق النص فقط.',
        other: '{n} رسمًا من نوع لا يمكن نسخه بعد (SmartArt أو كائن مضمّن)؛ لُصق النص فقط.',
    },
    '{n} text boxes cannot stand in a footnote, an endnote or another text box; only the text was pasted.': {
        one: 'لا يمكن وضع مربع نص في حاشية سفلية أو تعليق ختامي أو مربع نص آخر؛ لُصق النص فقط.',
        two: 'لا يمكن وضع مربعي نص في حاشية سفلية أو تعليق ختامي أو مربع نص آخر؛ لُصق النص فقط.',
        few:
            'لا يمكن وضع {n} مربعات نص في حاشية سفلية أو تعليق ختامي أو مربع نص آخر؛ لُصق النص فقط.',
        other:
            'لا يمكن وضع {n} مربع نص في حاشية سفلية أو تعليق ختامي أو مربع نص آخر؛ لُصق النص فقط.',
    },
    '{files} are larger than 64 MiB. Make them smaller first.': {
        one: '{files} أكبر من 64 MiB. صغّر الملف أولًا.',
        two: '{files} أكبر من 64 MiB. صغّر الملفين أولًا.',
        other: '{files} أكبر من 64 MiB. صغّر الملفات أولًا.',
    },
    '{files} are not pictures the editor can insert. Save them as PNG or JPEG first.': {
        one: 'لا يمكن للمحرر إدراج {files} كصورة. احفظ الملف بتنسيق PNG أو JPEG أولًا.',
        two: 'لا يمكن للمحرر إدراج {files} كصورتين. احفظ الملفين بتنسيق PNG أو JPEG أولًا.',
        other: 'لا يمكن للمحرر إدراج {files} كصور. احفظ الملفات بتنسيق PNG أو JPEG أولًا.',
    },
    '{files} are empty or damaged.': {
        one: '{files} فارغ أو تالف.',
        two: '{files} فارغان أو تالفان.',
        other: '{files} فارغة أو تالفة.',
    },
    '{files} are too many at once. Up to 200 pictures, 112 MiB together, go in at a time.':
        '{files} أكثر مما يمكن إدراجه دفعة واحدة. يمكن إدراج ما يصل إلى 200 صورة، حجمها معًا 112 MiB، في المرة الواحدة.',
    '{names} and {n} more': '{names} و{n} غيرها',
    '{n} pictures were not pasted': {
        one: 'لم تُلصق صورة واحدة',
        two: 'لم تُلصق صورتان',
        few: 'لم تُلصق {n} صور',
        other: 'لم تُلصق {n} صورة',
    },
    'Save a missing picture to your computer, then add it with Insert → Image.':
        'احفظ الصورة الناقصة على جهازك، ثم أضفها من إدراج ← صورة.',
    '{n} drawings were not pasted': {
        one: 'لم يُلصق رسم واحد',
        two: 'لم يُلصق رسمان',
        few: 'لم تُلصق {n} رسومات',
        other: 'لم يُلصق {n} رسمًا',
    },
    'To move a drawing inside its document, cut it and paste it.':
        'لنقل رسم داخل مستنده، قصّه ثم الصقه.',
    '{n} text boxes were not pasted': {
        one: 'لم يُلصق مربع نص واحد',
        two: 'لم يُلصق مربعا نص',
        few: 'لم تُلصق {n} مربعات نص',
        other: 'لم يُلصق {n} مربع نص',
    },
    'Paste a text box into the text of the document, a header or a footer.':
        'الصق مربع النص في نص المستند أو في رأس صفحة أو تذييلها.',
    pictures: 'الصور',
    drawings: 'الرسومات',
    'text boxes': 'مربعات النص',
    '{n} {things} were not pasted': 'لم يُلصق {n} من {things}',
    '{n} files were not inserted': {
        one: 'لم يُدرج ملف واحد',
        two: 'لم يُدرج ملفان',
        few: 'لم تُدرج {n} ملفات',
        other: 'لم يُدرج {n} ملفًا',
    },
    'What stayed out, and why:': 'ما لم يدخل، والسبب:',
    'What was left behind, and why:': 'ما لم يُنقل، والسبب:',

    /* After a crash or a reload */
    'Last edit {time} · {n} edits': {
        one: 'آخر تعديل {time} · تعديل واحد',
        two: 'آخر تعديل {time} · تعديلان',
        few: 'آخر تعديل {time} · {n} تعديلات',
        other: 'آخر تعديل {time} · {n} تعديلًا',
    },
    Recover: 'استرداد',
    Discard: 'تجاهل',
    'Dismiss recovery notice': 'إخفاء إشعار الاسترداد',
    'Your unsaved changes were reopened': 'أُعيد فتح تغييراتك غير المحفوظة',
    'The page was closed or reloaded with unsaved changes, and the editor could not set them aside (the browser storage may be full), so it reopened them instead of starting a new document.':
        'أُغلقت الصفحة أو أُعيد تحميلها وفيها تغييرات غير محفوظة، ولم يتمكن المحرر من وضعها جانبًا (ربما امتلأ تخزين المستعرض)، لذلك أعاد فتحها بدلًا من بدء مستند جديد.',
    'Save your work now; free browser storage to keep earlier sessions aside.':
        'احفظ عملك الآن؛ وأخلِ مساحة في تخزين المستعرض للاحتفاظ بالجلسات السابقة.',
    'Your document could not be recovered': 'تعذّر استرداد مستندك',
    'The editor crashed and none of its recovery points could be read, so it started over with a new document. Changes since you last saved are lost.':
        'تعطّل المحرر وتعذّرت قراءة نقاط الاسترداد كلها، لذلك بدأ من جديد بمستند جديد. فُقدت التغييرات التي أُجريت بعد آخر حفظ.',
    'Open your last saved copy to continue working.': 'افتح آخر نسخة حفظتها لمتابعة العمل.',
    'Recovered an earlier version of your document': 'تم استرداد إصدار سابق من مستندك',
    'The editor crashed and could only restore the document as it was at {time}; changes made after that were lost.':
        'تعطّل المحرر ولم يتمكن إلا من استعادة المستند كما كان في {time}؛ وفُقدت التغييرات التي أُجريت بعد ذلك.',
    'The editor crashed and could only restore the document as it was at an earlier recovery point; changes made after that were lost.':
        'تعطّل المحرر ولم يتمكن إلا من استعادة المستند كما كان عند نقطة استرداد سابقة؛ وفُقدت التغييرات التي أُجريت بعد ذلك.',
    'Review the document and redo your most recent edits before saving.':
        'راجع المستند وأعد إجراء أحدث تغييراتك قبل الحفظ.',
    'Parts of the original file could not be restored': 'تعذّرت استعادة أجزاء من الملف الأصلي',
    'After the crash, the original file’s styles, headers, settings and embedded files could not be re-attached. Saving now writes a minimal document without them.':
        'بعد التعطل تعذّر إرفاق أنماط الملف الأصلي ورؤوس صفحاته وإعداداته وملفاته المضمّنة من جديد. يكتب الحفظ الآن مستندًا مبسطًا من دونها.',
    'Use Save As to keep this version as a new file instead of overwriting the original, which still has them.':
        'استخدم «حفظ باسم» للاحتفاظ بهذا الإصدار كملف جديد بدلًا من الكتابة فوق الأصل الذي ما زال يحتويها.',
    'Some of your latest edits could not be restored': 'تعذّرت استعادة بعض أحدث تغييراتك',
    'The editor could not record {n} recent changes before it crashed (browser storage was failing), so the recovered document is missing them.': {
        one:
            'لم يتمكن المحرر من تسجيل آخر تغيير قبل تعطّله (بسبب خلل في تخزين المستعرض)، لذلك لا يحتويه المستند المسترد.',
        two:
            'لم يتمكن المحرر من تسجيل آخر تغييرين قبل تعطّله (بسبب خلل في تخزين المستعرض)، لذلك لا يحتويهما المستند المسترد.',
        few:
            'لم يتمكن المحرر من تسجيل آخر {n} تغييرات قبل تعطّله (بسبب خلل في تخزين المستعرض)، لذلك لا يحتويها المستند المسترد.',
        other:
            'لم يتمكن المحرر من تسجيل آخر {n} تغييرًا قبل تعطّله (بسبب خلل في تخزين المستعرض)، لذلك لا يحتويها المستند المسترد.',
    },
    'Some edits could not be replayed': 'تعذّرت إعادة بعض التغييرات',
    '{n} logged edits outside Word’s limits were skipped while recovering, so the recovered document does not include them.': {
        one:
            'أثناء الاسترداد تم تخطي تغيير مسجل واحد يتجاوز حدود Word، لذلك لا يحتويه المستند المسترد.',
        two:
            'أثناء الاسترداد تم تخطي تغييرين مسجلين يتجاوزان حدود Word، لذلك لا يحتويهما المستند المسترد.',
        few:
            'أثناء الاسترداد تم تخطي {n} تغييرات مسجلة تتجاوز حدود Word، لذلك لا يحتويها المستند المسترد.',
        other:
            'أثناء الاسترداد تم تخطي {n} تغييرًا مسجلًا تتجاوز حدود Word، لذلك لا يحتويها المستند المسترد.',
    },
    'Review the document and redo any edit you expected to see.':
        'راجع المستند وأعد إجراء أي تغيير كنت تتوقع رؤيته.',
    'Some edits may have been restored differently': 'ربما استُعيدت بعض التغييرات بشكل مختلف',
    '{n} logged edits depend on the page layout (a click position, page numbers, a table of contents), which recovery cannot rebuild, so the recovered document may differ where they applied.': {
        one:
            'يعتمد تغيير مسجل واحد على تخطيط الصفحات (موضع نقرة أو أرقام صفحات أو جدول محتويات)، ولا يستطيع الاسترداد إعادة بنائه، لذلك قد يختلف المستند المسترد في موضعه.',
        two:
            'يعتمد تغييران مسجلان على تخطيط الصفحات (موضع نقرة أو أرقام صفحات أو جدول محتويات)، ولا يستطيع الاسترداد إعادة بنائه، لذلك قد يختلف المستند المسترد في موضعيهما.',
        few:
            'تعتمد {n} تغييرات مسجلة على تخطيط الصفحات (موضع نقرة أو أرقام صفحات أو جدول محتويات)، ولا يستطيع الاسترداد إعادة بنائه، لذلك قد يختلف المستند المسترد في مواضعها.',
        other:
            'يعتمد {n} تغييرًا مسجلًا على تخطيط الصفحات (موضع نقرة أو أرقام صفحات أو جدول محتويات)، ولا يستطيع الاسترداد إعادة بنائه، لذلك قد يختلف المستند المسترد في مواضعها.',
    },
    'Review the document around your latest edits and update fields (F9) before saving.':
        'راجع المستند حول أحدث تغييراتك وحدّث الحقول (F9) قبل الحفظ.',
    'Some values were adjusted during recovery': 'عُدّلت بعض القيم أثناء الاسترداد',
    '{n} values outside Word’s limits were clamped (font sizes to 1–1638 pt; margins, indents, spacing, tab stops, picture and table sizes to 22 in).': {
        one:
            'عُدّلت قيمة واحدة كانت خارج حدود Word (أحجام الخط بين 1 و1638 نقطة؛ والهوامش والمسافات البادئة والتباعد وعلامات الجدولة وأحجام الصور والجداول حتى 22 بوصة).',
        two:
            'عُدّلت قيمتان كانتا خارج حدود Word (أحجام الخط بين 1 و1638 نقطة؛ والهوامش والمسافات البادئة والتباعد وعلامات الجدولة وأحجام الصور والجداول حتى 22 بوصة).',
        few:
            'عُدّلت {n} قيم كانت خارج حدود Word (أحجام الخط بين 1 و1638 نقطة؛ والهوامش والمسافات البادئة والتباعد وعلامات الجدولة وأحجام الصور والجداول حتى 22 بوصة).',
        other:
            'عُدّلت {n} قيمة كانت خارج حدود Word (أحجام الخط بين 1 و1638 نقطة؛ والهوامش والمسافات البادئة والتباعد وعلامات الجدولة وأحجام الصور والجداول حتى 22 بوصة).',
    },
    'Formatting, pictures and comments that pointed outside their text count too: they were trimmed, or removed when nothing was left.':
        'ويشمل ذلك التنسيقات والصور والتعليقات التي كانت تشير إلى خارج نصها: فقد اقتُطعت، أو أُزيلت إذا لم يبقَ منها شيء.',
    'Check sizes and spacing in the recovered document.':
        'تحقق من الأحجام والتباعد في المستند المسترد.',
    'Switched to the compatibility renderer': 'تم التبديل إلى عارض التوافق',
    'Your edits are not being recorded': 'لا تُسجَّل تغييراتك',
    'The editor could not write its recovery journal (the browser storage may be full or blocked). If the editor crashes now, recovery will miss your recent edits.':
        'لم يتمكن المحرر من كتابة سجل الاسترداد (ربما امتلأ تخزين المستعرض أو حُظر). إذا تعطّل المحرر الآن فستُفقد أحدث تغييراتك.',
    'Save your work now.': 'احفظ عملك الآن.',
    'Changes are not being checkpointed': 'لا تُحفظ نقاط استرداد لتغييراتك',
    'The editor could not write its automatic recovery points (the browser storage may be full or blocked). If the editor crashes now, recent edits may be lost.':
        'لم يتمكن المحرر من كتابة نقاط الاسترداد التلقائية (ربما امتلأ تخزين المستعرض أو حُظر). إذا تعطّل المحرر الآن فقد تُفقد أحدث التغييرات.',
    'Recover a previous document?': 'هل تريد استرداد مستند سابق؟',
    '{n} earlier documents were kept aside (the newest: last edit around {time}).': {
        two: 'تم الاحتفاظ بمستندين سابقين (آخر تعديل في أحدثهما نحو {time}).',
        few: 'تم الاحتفاظ بـ{n} مستندات سابقة (آخر تعديل في أحدثها نحو {time}).',
        other: 'تم الاحتفاظ بـ{n} مستندًا سابقًا (آخر تعديل في أحدثها نحو {time}).',
    },
    'Recover the one you want to carry on with, or discard them.':
        'استرد المستند الذي تريد متابعته، أو تجاهلها.',
    'Recover previous document?': 'هل تريد استرداد المستند السابق؟',
    'The document you had open (last edit around {time}) was saved as a download. If that download was cancelled, its changes are in no file.':
        'حُفظ المستند الذي كان مفتوحًا لديك (آخر تعديل نحو {time}) كملف تم تنزيله. إذا أُلغي ذلك التنزيل فلن تكون تغييراته في أي ملف.',
    'Recover it if you do not have the file, or discard it.':
        'استرده إذا لم يكن الملف لديك، أو تجاهله.',
    'The page was closed or reloaded with unsaved changes (last edit around {time}). They have been kept aside; this new session starts from a blank document.':
        'أُغلقت الصفحة أو أُعيد تحميلها وفيها تغييرات غير محفوظة (آخر تعديل نحو {time}). تم الاحتفاظ بها جانبًا؛ وتبدأ هذه الجلسة الجديدة بمستند فارغ.',
    'Recover them to carry on where you left off, or discard them.':
        'استردها لتتابع من حيث توقفت، أو تجاهلها.',
    'The previous session could not be recovered.': 'تعذّر استرداد الجلسة السابقة.',
    'The previous session could not be discarded.': 'تعذّر تجاهل الجلسة السابقة.',
    'The current document could not be set aside, so the previous one was not recovered (the browser storage may be full). Save your work first.':
        'تعذّر الاحتفاظ بالمستند الحالي جانبًا، لذلك لم يُسترد المستند السابق (ربما امتلأ تخزين المستعرض). احفظ عملك أولًا.',

    /* The ribbon: Home */
    Undo: 'تراجع',
    'Undo (Ctrl+Z)': 'تراجع (Ctrl+Z)',
    Redo: 'إعادة',
    'Redo (Ctrl+Y)': 'إعادة (Ctrl+Y)',
    History: 'التراجع والإعادة',
    Paste: 'لصق',
    'Paste ({keys})': 'لصق ({keys})',
    'Clipboard options': 'خيارات الحافظة',
    'Cut, Copy, Paste': 'قص ونسخ ولصق',
    Cut: 'قص',
    Copy: 'نسخ',
    'Keep text only': 'الاحتفاظ بالنص فقط',
    'The words alone; they take the look of the text around them':
        'الكلمات وحدها، وتأخذ تنسيق النص المحيط بها',
    'Font family': 'الخط',
    '{font} — from the document theme, not installed; laid out with {substitute}':
        '{font}: من نسق المستند، وهو غير مثبّت؛ يُعرض النص بالخط {substitute}',
    '{font} — not installed; laid out with {substitute}':
        '{font}: غير مثبّت؛ يُعرض النص بالخط {substitute}',
    '{font} — from the document theme': '{font}: من نسق المستند',
    '{font} — drawn with {substitute}': '{font}: يُرسم بالخط {substitute}',
    '(theme → {font})': '(النسق ← {font})',
    '{font} comes from the document theme and is not installed; the document is laid out with {substitute}':
        'الخط {font} من نسق المستند وهو غير مثبّت؛ يُعرض المستند بالخط {substitute}',
    '{font} is not installed; the document is laid out with {substitute}':
        'الخط {font} غير مثبّت؛ يُعرض المستند بالخط {substitute}',
    'Font size (pt)': 'حجم الخط (نقطة)',
    'Font size in points — the selection holds several sizes ({larger} larger, {smaller} smaller)':
        'حجم الخط بالنقاط. يضم التحديد أحجامًا مختلفة ({larger} للتكبير، {smaller} للتصغير)',
    'Font size in points ({larger} larger, {smaller} smaller)':
        'حجم الخط بالنقاط ({larger} للتكبير، {smaller} للتصغير)',
    'Font dialog: format Latin and complex-script text separately':
        'مربع حوار الخط: تنسيق النص اللاتيني والنص العربي كلٌّ على حدة',
    'Font… — family, size, bold and italic for Latin text and for complex scripts (Arabic, Hebrew, …) separately':
        'الخط… اسم الخط وحجمه والغامق والمائل للنص اللاتيني وللنصوص المعقدة (كالعربية والعبرية) كلٌّ على حدة',
    'Font…': 'الخط…',
    'Grow font': 'تكبير الخط',
    'Increase font size': 'زيادة حجم الخط',
    'Shrink font': 'تصغير الخط',
    'Decrease font size': 'إنقاص حجم الخط',
    'Sentence case.': 'حالة أحرف الجملة',
    lowercase: 'أحرف صغيرة',
    UPPERCASE: 'أحرف كبيرة',
    'Capitalize Each Word': 'تكبير أول حرف من كل كلمة',
    'tOGGLE cASE': 'تبديل حالة الأحرف',
    'Change case': 'تغيير حالة الأحرف',
    'Clear all formatting': 'مسح كل التنسيق',
    'Clear all formatting ({characters}: characters only, {paragraph}: paragraph only)':
        'مسح كل التنسيق ({characters}: الأحرف فقط، {paragraph}: الفقرة فقط)',
    'Format Painter': 'نسخ التنسيق',
    'Format Painter is on: select text to paint it, Escape to stop':
        'نسخ التنسيق مُشغَّل: حدد نصًا لتطبيق التنسيق عليه، واضغط Escape للتوقف',
    'Format Painter: copy the formatting here and paint it on the next selection; double-click to paint several ({copy} copies, {paste} pastes)':
        'نسخ التنسيق: ينسخ التنسيق من هنا ويطبقه على التحديد التالي. انقر نقرًا مزدوجًا لتطبيقه عدة مرات ({copy} للنسخ، {paste} للصق)',
    Single: 'مفرد',
    Double: 'مزدوج',
    Dotted: 'منقط',
    Dashed: 'متقطع',
    Wavy: 'متموج',
    'Underline style': 'نمط التسطير',
    'Clear underline': 'إزالة التسطير',
    'Bulleted list': 'تعداد نقطي',
    'Numbered list': 'تعداد رقمي',
    'Numbering options': 'خيارات الترقيم',
    'Place the caret in a list item': 'ضع المؤشر في عنصر من قائمة',
    'Restart at 1': 'إعادة البدء من 1',
    'Start this list again at 1': 'بدء هذه القائمة من 1 من جديد',
    'Continue numbering': 'متابعة الترقيم',
    'Continue the numbering of the previous list': 'متابعة ترقيم القائمة السابقة',
    'Remove list': 'إزالة القائمة',
    'Remove the bullet or number from the selected paragraphs':
        'إزالة الرمز النقطي أو الرقم من الفقرات المحددة',
    'Align left': 'محاذاة إلى اليسار',
    Center: 'توسيط',
    'Align right': 'محاذاة إلى اليمين',
    Justify: 'ضبط',
    'Align start': 'محاذاة إلى البداية',
    'Align center': 'محاذاة إلى الوسط',
    'Align end': 'محاذاة إلى النهاية',
    'Left to right': 'من اليسار إلى اليمين',
    'Right to left': 'من اليمين إلى اليسار',
    'Paragraph alignment': 'محاذاة الفقرة',
    'Paragraph direction': 'اتجاه الفقرة',
    'Decrease indent': 'إنقاص المسافة البادئة',
    'Increase indent': 'زيادة المسافة البادئة',
    'Line spacing': 'تباعد الأسطر',
    'Line and paragraph spacing': 'تباعد الأسطر والفقرات',
    'Add space before paragraph': 'إضافة مسافة قبل الفقرة',
    'Remove space before paragraph': 'إزالة المسافة قبل الفقرة',
    'Add space after paragraph': 'إضافة مسافة بعد الفقرة',
    'Remove space after paragraph': 'إزالة المسافة بعد الفقرة',
    'Paragraph shading colour': 'لون تظليل الفقرة',
    'No colour': 'بلا لون',
    'Sort: select the paragraphs to sort first': 'فرز: حدد أولًا الفقرات التي تريد فرزها',
    'Sort the selected paragraphs or the rows of the table': 'فرز الفقرات المحددة أو صفوف الجدول',

    /* The ribbon: Insert */
    'Insert table': 'إدراج جدول',
    'Insert a table': 'إدراج جدول',
    Table: 'جدول',
    'Columns × rows': 'الأعمدة × الصفوف',
    'Insert Table...': 'إدراج جدول...',
    'Insert image': 'إدراج صورة',
    'Insert a picture from this device': 'إدراج صورة من هذا الجهاز',
    'Picture size': 'حجم الصورة',
    'How large the picture comes in': 'الحجم الذي تُدرج به الصورة',
    'Fit width': 'ملاءمة العرض',
    'Never wider than the text': 'لا تتجاوز عرض النص',
    'Fit page': 'ملاءمة الصفحة',
    'Never larger than the page': 'لا تتجاوز حجم الصفحة',
    'Original size': 'الحجم الأصلي',
    'As large as the picture is': 'بحجم الصورة نفسها',
    'Insert or edit a link (Ctrl+K)': 'إدراج ارتباط أو تحريره (Ctrl+K)',
    'Horizontal Line': 'خط أفقي',
    'Insert a horizontal line at the caret': 'إدراج خط أفقي عند المؤشر',
    'A drop cap needs a paragraph that begins with a letter, outside lists, tables and headers':
        'يتطلب الحرف الاستهلالي فقرة تبدأ بحرف، خارج القوائم والجداول ورؤوس الصفحات',
    'Drop Cap: make the first letter of the paragraph a large one':
        'الحرف الاستهلالي: تكبير الحرف الأول من الفقرة',
    'Drop Cap Options...': 'خيارات الحرف الاستهلالي...',
    None: 'بلا',
    Dropped: 'مُسقط',
    'In margin': 'في الهامش',
    'Insert symbol': 'إدراج رمز',
    Symbol: 'رمز',
    'Insert a symbol or special character': 'إدراج رمز أو حرف خاص',
    'Insert emoji': 'إدراج رمز تعبيري',
    Emoji: 'رمز تعبيري',
    'Insert an emoji': 'إدراج رمز تعبيري',
    'Search results': 'نتائج البحث',
    'Recently used': 'المستخدمة مؤخرًا',
    'Search by name, for example {name}': 'البحث بالاسم، مثل {name}',
    'Search symbols by name': 'البحث عن الرموز بالاسم',
    'No symbol is called “{name}”.': 'لا يوجد رمز باسم «{name}».',
    '{symbol} inserted': 'أُدرج الرمز «{symbol}»',
    'em dash': 'شرطة طويلة',
    'thumbs up': 'إبهام لأعلى',

    /* Header, footer, page numbers, fields */
    'Edit header': 'تحرير رأس الصفحة',
    "Edit the header of the caret's section (or double-click the top margin)":
        'تحرير رأس الصفحة في مقطع المؤشر (أو انقر نقرًا مزدوجًا فوق الهامش العلوي)',
    'Edit footer': 'تحرير تذييل الصفحة',
    "Edit the footer of the caret's section (or double-click the bottom margin)":
        'تحرير تذييل الصفحة في مقطع المؤشر (أو انقر نقرًا مزدوجًا فوق الهامش السفلي)',
    'Link to previous section': 'ارتباط بالمقطع السابق',
    'The first section has no previous section to link to': 'لا يسبق المقطع الأول مقطع يرتبط به',
    'The same as in the previous section: click to give this section its own':
        'كما في المقطع السابق: انقر ليكون لهذا المقطع رأسه وتذييله الخاصان',
    'This section has its own: click to use the previous section’s':
        'لهذا المقطع رأسه وتذييله الخاصان: انقر لاستخدام ما في المقطع السابق',
    'Link to Previous': 'ارتباط بالسابق',
    'The first page of this section has its own header and footer':
        'للصفحة الأولى من هذا المقطع رأسها وتذييلها الخاصان',
    'Different first page': 'الصفحة الأولى مختلفة',
    'Odd and even pages have headers and footers of their own (whole document)':
        'للصفحات الفردية والزوجية رؤوس وتذييلات خاصة بها (في المستند كله)',
    'Different odd & even': 'الصفحات الفردية والزوجية مختلفة',
    'Close header/footer editing': 'إغلاق تحرير رأس الصفحة وتذييلها',
    'Return to the document (Esc)': 'الرجوع إلى المستند (Esc)',
    'Close Footer': 'إغلاق تذييل الصفحة',
    'Close Header': 'إغلاق رأس الصفحة',
    'Page Numbers: number the pages in the header or footer':
        'أرقام الصفحات: ترقيم الصفحات في رأس الصفحة أو تذييلها',
    'Page Numbers': 'أرقام الصفحات',
    'Include Page Count': 'تضمين عدد الصفحات',
    '1 of 9': '1 من 9',
    'Page Number Settings...': 'إعدادات أرقام الصفحات...',
    'The document has no page numbers': 'لا توجد أرقام صفحات في المستند',
    'Take the page numbers out of every header and footer':
        'إزالة أرقام الصفحات من كل الرؤوس والتذييلات',
    'Remove Page Numbers': 'إزالة أرقام الصفحات',
    left: 'إلى اليسار',
    center: 'في الوسط',
    right: 'إلى اليمين',
    top: 'أعلى',
    bottom: 'أسفل',
    'Page Number': 'رقم الصفحة',
    'The page’s own number — updates as pages reflow':
        'رقم الصفحة نفسها، ويتحدّث كلما تغيّر توزيع الصفحات',
    'Page Count': 'عدد الصفحات',
    'Total pages in the document': 'إجمالي صفحات المستند',
    'Today’s date (updates with F9, on save and on PDF export)':
        'تاريخ اليوم (يتحدّث عند الضغط على F9 وعند الحفظ والتصدير إلى PDF)',
    Time: 'الوقت',
    'The current time (updates with F9, on save and on PDF export)':
        'الوقت الحالي (يتحدّث عند الضغط على F9 وعند الحفظ والتصدير إلى PDF)',
    'File Name': 'اسم الملف',
    'The document’s file name (resolves once the document has a name)':
        'اسم ملف المستند (يظهر عندما يصبح للمستند اسم)',
    Author: 'المؤلف',
    'The document author from its core properties': 'مؤلف المستند كما في خصائصه الأساسية',
    'Date, Gregorian': 'التاريخ الميلادي',
    'Today’s date with the name of the month (updates with F9, on save and on PDF export)':
        'تاريخ اليوم مع اسم الشهر (يتحدّث عند الضغط على F9 وعند الحفظ والتصدير إلى PDF)',
    'Date, Hijri': 'التاريخ الهجري',
    'Today’s date in the Umm al-Qura calendar (updates with F9, on save and on PDF export)':
        'تاريخ اليوم بتقويم أم القرى (يتحدّث عند الضغط على F9 وعند الحفظ والتصدير إلى PDF)',
    'Show field codes instead of results (Alt+F9)': 'إظهار رموز الحقول بدلًا من النتائج (Alt+F9)',
    'Insert a dynamic field, update fields (F9), or show field codes (Alt+F9)':
        'إدراج حقل يتحدّث تلقائيًا، أو تحديث الحقول (F9)، أو إظهار رموزها (Alt+F9)',
    Field: 'حقل',
    'Bring every field of the document up to date (F9)': 'تحديث كل حقول المستند (F9)',
    'Update fields': 'تحديث الحقول',
    'Show field codes': 'إظهار رموز الحقول',
    'Edit this field’s code': 'تحرير رمز هذا الحقل',
    'Edit code': 'تحرير الرمز',
    'Field code': 'رمز الحقل',
    'Replace the field code (the result updates on the next F9)':
        'استبدال رمز الحقل (تتحدّث النتيجة عند الضغط على F9)',
    'Update Fields': 'تحديث الحقول',
    'Field Codes': 'رموز الحقول',

    /* The ribbon: Layout */
    Left: 'يسار',
    Right: 'يمين',
    Top: 'أعلى',
    Bottom: 'أسفل',
    Before: 'قبل',
    After: 'بعد',
    'Indent left (in)': 'المسافة البادئة اليسرى (بوصة)',
    'Indent right (in)': 'المسافة البادئة اليمنى (بوصة)',
    'Indent from the left margin, in inches': 'المسافة البادئة من الهامش الأيسر بالبوصة',
    'Indent from the right margin, in inches': 'المسافة البادئة من الهامش الأيمن بالبوصة',
    'Spacing before (pt)': 'التباعد قبل (نقطة)',
    'Spacing after (pt)': 'التباعد بعد (نقطة)',
    'Spacing before the paragraph, in points': 'التباعد قبل الفقرة بالنقاط',
    'Spacing after the paragraph, in points': 'التباعد بعد الفقرة بالنقاط',
    'Page color': 'لون الصفحة',
    'Page Color': 'لون الصفحة',
    'Theme Colors': 'ألوان النسق',
    'Standard Colors': 'الألوان القياسية',
    'No Color': 'بلا لون',
    'More Colors…': 'مزيد من الألوان…',
    Hex: 'الرمز السداسي',
    Color: 'اللون',
    'Custom Watermark…': 'علامة مائية مخصصة…',
    'Remove the watermark from every page': 'إزالة العلامة المائية من كل الصفحات',
    'The document has no watermark': 'لا توجد علامة مائية في المستند',
    'Remove Watermark': 'إزالة العلامة المائية',
    Semitransparent: 'شبه شفاف',
    Layout: 'تخطيط',
    Diagonal: 'قطري',
    Horizontal: 'أفقي',
    One: 'واحد',
    Two: 'اثنان',
    Three: 'ثلاثة',
    Continuous: 'مستمر',
    'Restart Each Page': 'إعادة الترقيم في كل صفحة',
    'Restart each page': 'إعادة الترقيم في كل صفحة',
    'Restart Each Section': 'إعادة الترقيم في كل مقطع',
    'Restart each section': 'إعادة الترقيم في كل مقطع',
    Narrow: 'ضيق',
    Moderate: 'معتدل',
    Wide: 'عريض',
    Inside: 'داخلي',
    Outside: 'خارجي',
    'Office 2003 Default': 'الافتراضي في Office 2003',
    Letter: 'Letter',
    Tabloid: 'Tabloid',
    Legal: 'Legal',
    Statement: 'Statement',
    Executive: 'Executive',
    'Bottom border': 'حد سفلي',
    'Top border': 'حد علوي',
    'Left border': 'حد أيسر',
    'Right border': 'حد أيمن',
    Solid: 'متصل',
    'Only first page': 'الصفحة الأولى فقط',
    'All except first page': 'الكل باستثناء الصفحة الأولى',

    /* Colours */
    Black: 'أسود',
    'Dark gray': 'رمادي داكن',
    Gray: 'رمادي',
    'Light gray': 'رمادي فاتح',
    White: 'أبيض',
    'Dark red': 'أحمر داكن',
    'Dark Red': 'أحمر داكن',
    Red: 'أحمر',
    Orange: 'برتقالي',
    Yellow: 'أصفر',
    'Light green': 'أخضر فاتح',
    'Light Green': 'أخضر فاتح',
    Green: 'أخضر',
    'Light blue': 'أزرق فاتح',
    'Light Blue': 'أزرق فاتح',
    Blue: 'أزرق',
    'Dark blue': 'أزرق داكن',
    'Dark Blue': 'أزرق داكن',
    Purple: 'أرجواني',
    'Accent {n}': 'تمييز {n}',

    /* The ribbon: References */
    'A table of contents goes in the document body — not in a table, header, footer or note':
        'يوضع جدول المحتويات في نص المستند، لا في جدول أو رأس صفحة أو تذييل أو حاشية',
    'Insert a table of contents built from the document’s headings (levels 1–3, linked, with page numbers)':
        'إدراج جدول محتويات من عناوين المستند (المستويات من 1 إلى 3، بارتباطات وأرقام صفحات)',
    'Table of Contents': 'جدول المحتويات',
    'Rebuild the table of contents from the current headings and page numbers (F9)':
        'إعادة بناء جدول المحتويات من العناوين وأرقام الصفحات الحالية (F9)',
    'Update table': 'تحديث الجدول',
    'Bring the table of contents and every other field up to date (F9)':
        'تحديث جدول المحتويات وكل الحقول الأخرى (F9)',
    'Number a picture, a table or an equation': 'ترقيم صورة أو جدول أو معادلة',
    'A caption belongs in the body of the document': 'توضع التسمية التوضيحية في نص المستند',
    'Table of Figures': 'جدول الأشكال',
    'List the captions with their pages': 'سرد التسميات التوضيحية مع أرقام صفحاتها',
    'A table of figures belongs in the body of the document': 'يوضع جدول الأشكال في نص المستند',
    'A table of figures stands outside other tables': 'يوضع جدول الأشكال خارج الجداول الأخرى',
    'Repeat a heading, a figure, a note or a bookmark, or its page':
        'الإشارة إلى عنوان أو شكل أو حاشية أو إشارة مرجعية، أو إلى صفحتها',
    'Name the selection, or go to a named place': 'تسمية التحديد أو الانتقال إلى موضع مسمّى',

    /* The ribbon: Review */
    'The document has no tracked changes': 'لا توجد تغييرات متعقبة في المستند',
    'Accept and move to next': 'قبول والانتقال إلى التالي',
    'Accept the change here, or all in the selection, and go to the next':
        'قبول التغيير هنا، أو كل ما في التحديد، والانتقال إلى التالي',
    'Reject and move to next': 'رفض والانتقال إلى التالي',
    'Reject the change here, or all in the selection, and go to the next':
        'رفض التغيير هنا، أو كل ما في التحديد، والانتقال إلى التالي',
    'Previous change': 'التغيير السابق',
    'Go to the change before this place': 'الانتقال إلى التغيير الذي يسبق هذا الموضع',
    'Next change': 'التغيير التالي',
    'Go to the change after this place': 'الانتقال إلى التغيير الذي يلي هذا الموضع',
    'Accept all revisions': 'قبول كل المراجعات',
    'Accept all tracked changes': 'قبول كل التغييرات المتعقبة',
    'Accept All': 'قبول الكل',
    'Reject all revisions': 'رفض كل المراجعات',
    'Reject all tracked changes': 'رفض كل التغييرات المتعقبة',
    'Reject All': 'رفض الكل',
    'All Markup': 'كافة العلامات',
    'Every change marked in the text': 'يظهر كل تغيير معلَّمًا في النص',
    'Simple Markup': 'علامات بسيطة',
    'The text with every change made, and a bar beside changed lines':
        'النص بعد إجراء كل التغييرات، مع خط بجانب الأسطر المتغيرة',
    'No Markup': 'بلا علامات',
    'The text with every change made': 'النص بعد إجراء كل التغييرات',
    Original: 'الأصل',
    'The text before the changes. It cannot be edited in this view':
        'النص قبل التغييرات. لا يمكن تحريره في طريقة العرض هذه',
    'Markup view: {view}': 'عرض العلامات: {view}',
    'How the page shows tracked changes': 'كيفية إظهار التغييرات المتعقبة في الصفحة',
    'Track Changes is required by this document’s protection (tracked changes only)':
        'تفرض حماية هذا المستند تعقب التغييرات (التغييرات المتعقبة فقط)',
    'Track Changes — recording': 'تعقب التغييرات: قيد التسجيل',
    'Track Changes — off': 'تعقب التغييرات: متوقف',
    Editing: 'تحرير',
    'Change the document directly': 'تغيير المستند مباشرة',
    Reviewing: 'مراجعة',
    'Record every change as a suggestion': 'تسجيل كل تغيير كاقتراح',
    'How your changes reach the document': 'كيف تصل تغييراتك إلى المستند',
    'Not available while editing a header, footer, note or text box':
        'غير متوفر أثناء تحرير رأس صفحة أو تذييل أو حاشية أو مربع نص',
    'New comment': 'تعليق جديد',
    'New comment on selected range': 'تعليق جديد على النص المحدد',
    'New Comment': 'تعليق جديد',
    'Comment text': 'نص التعليق',
    'Comment text…': 'نص التعليق…',
    Comment: 'تعليق',
    'Delete this comment': 'حذف هذا التعليق',
    'Put the caret into a commented text to delete its comment':
        'ضع المؤشر في نص عليه تعليق لحذف تعليقه',
    'Delete the comment at the caret, with its replies': 'حذف التعليق عند المؤشر مع الردود عليه',
    'Previous comment': 'التعليق السابق',
    'No comments in this document': 'لا توجد تعليقات في هذا المستند',
    'Next comment': 'التعليق التالي',
    'Hide the comments and the recorded changes': 'إخفاء التعليقات والتغييرات المسجلة',
    'Show the comments and the recorded changes beside the page':
        'إظهار التعليقات والتغييرات المسجلة بجانب الصفحة',
    'Show Comments': 'إظهار التعليقات',

    /* The table tools */
    'This Document': 'هذا المستند',
    'Plain Tables': 'جداول عادية',
    'Grid Tables': 'جداول الشبكة',
    'List Tables': 'جداول القوائم',
    'Header Row': 'صف الرأس',
    'First Column': 'العمود الأول',
    'Total Row': 'صف الإجمالي',
    'Last Column': 'العمود الأخير',
    'Banded Rows': 'صفوف ذات أشرطة',
    'Banded Columns': 'أعمدة ذات أشرطة',
    'Table design': 'تصميم الجدول',
    'Table styles and style options': 'أنماط الجدول وخيارات النمط',
    'Table design: place the cursor in a table first': 'تصميم الجدول: ضع المؤشر في جدول أولًا',
    'Table Design': 'تصميم الجدول',
    'Style Options': 'خيارات النمط',
    'Table Color': 'لون الجدول',
    'Remove the table style': 'إزالة نمط الجدول',
    'Table layout': 'تخطيط الجدول',
    'Header rows, sizes, alignment and sorting': 'صفوف الرأس والأحجام والمحاذاة والفرز',
    'Table layout: place the cursor in a table first': 'تخطيط الجدول: ضع المؤشر في جدول أولًا',
    'Table Layout': 'تخطيط الجدول',
    Align: 'محاذاة',
    'Cell alignment': 'محاذاة الخلية',
    'Align Top Start': 'محاذاة إلى أعلى البداية',
    'Align Top Center': 'محاذاة إلى أعلى الوسط',
    'Align Top End': 'محاذاة إلى أعلى النهاية',
    'Align Center Start': 'محاذاة إلى وسط البداية',
    'Align Center Center': 'محاذاة إلى الوسط تمامًا',
    'Align Center End': 'محاذاة إلى وسط النهاية',
    'Align Bottom Start': 'محاذاة إلى أسفل البداية',
    'Align Bottom Center': 'محاذاة إلى أسفل الوسط',
    'Align Bottom End': 'محاذاة إلى أسفل النهاية',
    'Repeat Header Rows': 'تكرار صفوف الرأس',
    'Repeat the rows up to this one at the top of every page':
        'تكرار الصفوف حتى هذا الصف في أعلى كل صفحة',
    'Allow Row to Break Across Pages': 'السماح بتقسيم الصف عبر الصفحات',
    'Let a row that does not fit continue on the next page':
        'السماح للصف الذي لا تتسع له الصفحة بالاستمرار في الصفحة التالية',
    'Distribute Rows': 'توزيع الصفوف',
    'Make the selected rows (or all of them) equally high':
        'جعل الصفوف المحددة (أو كلها) متساوية الارتفاع',
    'Distribute Columns': 'توزيع الأعمدة',
    'Make the selected columns (or all of them) equally wide':
        'جعل الأعمدة المحددة (أو كلها) متساوية العرض',
    'AutoFit Contents': 'احتواء تلقائي للمحتويات',
    'AutoFit Window': 'احتواء تلقائي للنافذة',
    'Fixed Column Width': 'عرض عمود ثابت',
    'Sort…': 'فرز…',
    'A table with cells merged across rows cannot be sorted':
        'لا يمكن فرز جدول فيه خلايا مدمجة عبر عدة صفوف',
    'Sort the rows': 'فرز الصفوف',
    'Table Properties…': 'خصائص الجدول…',
    'Insert row above': 'إدراج صف أعلى',
    Above: 'أعلى',
    'Insert row below': 'إدراج صف أسفل',
    Below: 'أسفل',
    'Insert column left': 'إدراج عمود إلى اليسار',
    'Insert column right': 'إدراج عمود إلى اليمين',
    'Delete the row, the column or the table': 'حذف الصف أو العمود أو الجدول',
    'Delete row': 'حذف الصف',
    'Delete column': 'حذف العمود',
    'Delete table': 'حذف الجدول',
    'Merge cells': 'دمج الخلايا',
    'Merge Cells': 'دمج الخلايا',
    'Merge the selected cells': 'دمج الخلايا المحددة',
    'Select several cells to merge': 'حدد عدة خلايا لدمجها',
    'Split cell': 'تقسيم الخلية',
    'Split Cell': 'تقسيم الخلية',
    'Split the merged cell': 'تقسيم الخلية المدمجة',
    'Only a merged cell can be split': 'لا يمكن تقسيم سوى خلية مدمجة',
    'Points, or a number with cm, mm or in': 'نقاط، أو رقم متبوع بـ cm أو mm أو in',
    'Table Properties': 'خصائص الجدول',
    Alignment: 'المحاذاة',
    'Table alignment': 'محاذاة الجدول',
    Start: 'البداية',
    End: 'النهاية',
    'Indent from start': 'المسافة البادئة من البداية',
    'Preferred width': 'العرض المفضل',
    'Preferred width is in': 'وحدة العرض المفضل',
    Automatic: 'تلقائي',
    Percent: 'بالمئة',
    'Default cell margins': 'هوامش الخلايا الافتراضية',
    'Default cell margin': 'هامش الخلية الافتراضي',
    'Row height is': 'ارتفاع الصف هو',
    'Row height': 'ارتفاع الصف',
    'At least': 'على الأقل',
    Exactly: 'تمامًا',
    'Allow row to break across pages': 'السماح بتقسيم الصف عبر الصفحات',
    'Repeat as header row at the top of each page': 'تكرار كصف رأس في أعلى كل صفحة',
    'Only rows at the top of a table repeat: select them from the first row on':
        'لا تتكرر إلا الصفوف التي في أعلى الجدول: حددها ابتداءً من الصف الأول',
    'Column width is in': 'وحدة عرض العمود',
    'Column width': 'عرض العمود',
    Cell: 'الخلية',
    'Same margins as the whole table': 'الهوامش نفسها كما في الجدول كله',
    'Cell margins': 'هوامش الخلية',
    'Cell margin': 'هامش الخلية',
    '{what}: type a number from {min} to {max} pt.': '{what}: اكتب رقمًا من {min} إلى {max} نقطة.',
    '{what}: type a number from {min} to {max} percent.':
        '{what}: اكتب رقمًا من {min} إلى {max} بالمئة.',
    Row: 'صف',
    Column: 'عمود',
    Rows: 'الصفوف',

    /* The picture tools */
    'Size and Position': 'الحجم والموضع',
    Size: 'الحجم',
    'Height (in)': 'الارتفاع (بوصة)',
    'Width (in)': 'العرض (بوصة)',
    'Enter a height from {min} to {max}.': 'أدخل ارتفاعًا من {min} إلى {max}.',
    'Enter a width from {min} to {max}.': 'أدخل عرضًا من {min} إلى {max}.',
    'Enter an angle from {min} to {max}.': 'أدخل زاوية من {min} إلى {max}.',
    'Enter a distance from {min} to {max}.': 'أدخل مسافة من {min} إلى {max}.',
    'Lock aspect ratio': 'تأمين نسبة العرض إلى الارتفاع',
    'Rotation (°)': 'الاستدارة (°)',
    'Crop from (% of the picture)': 'الاقتصاص من (% من الصورة)',
    'Leave some of the picture.': 'أبقِ جزءًا من الصورة.',
    'This makes the picture larger than a page can be.':
        'بهذا تصبح الصورة أكبر مما يمكن أن تكون عليه أي صفحة.',
    'Enter a crop of 100% at most.': 'أدخل اقتصاصًا لا يزيد على 100%.',
    'Horizontal (in)': 'أفقي (بوصة)',
    'Vertical (in)': 'عمودي (بوصة)',
    'In line with text': 'سطري مع النص',
    'It moves with the text around it, like a letter': 'تتحرك مع النص المحيط بها كأنها حرف',
    Square: 'مربع',
    'Text wraps around its box': 'يلتف النص حول إطارها',
    Tight: 'ضيق حول الصورة',
    'Text wraps close to its outline': 'يلتف النص قريبًا من حدودها',
    Through: 'عبر الصورة',
    'Text flows through its outline': 'ينساب النص داخل حدودها',
    'Top and bottom': 'أعلى وأسفل',
    'Text stays above and below it': 'يبقى النص فوقها وتحتها',
    'Behind text': 'خلف النص',
    'It sits behind the text': 'توضع خلف النص',
    'In front of text': 'أمام النص',
    'It sits over the text': 'توضع فوق النص',
    'In a table inside a table it stays in line with the text for now':
        'في جدول داخل جدول تبقى حاليًا سطرية مع النص',
    'In a footnote or endnote it stays in line with the text':
        'في الحواشي والتعليقات الختامية تبقى سطرية مع النص',
    'How the text runs around it': 'كيفية التفاف النص حولها',
    'Wrap Text': 'التفاف النص',
    'Layout options': 'خيارات التخطيط',
    'Layout options: how the text runs around it': 'خيارات التخطيط: كيفية التفاف النص حولها',
    'Drag the black handles inward. Enter, Escape or a click outside the picture finishes.':
        'اسحب المقابض السوداء إلى الداخل. للإنهاء اضغط Enter أو Escape أو انقر خارج الصورة.',
    Crop: 'اقتصاص',
    'Rotate right 90°': 'استدارة إلى اليمين 90°',
    'Rotate left 90°': 'استدارة إلى اليسار 90°',
    'Flip vertical': 'انعكاس عمودي',
    'Flip horizontal': 'انعكاس أفقي',
    'Turn or mirror the picture': 'تدوير الصورة أو عكسها',
    Rotate: 'استدارة',
    'Height (inches)': 'الارتفاع (بالبوصة)',
    'Height; the width follows': 'الارتفاع، ويتبعه العرض',
    'Width (inches)': 'العرض (بالبوصة)',
    'Width; the height follows': 'العرض، ويتبعه الارتفاع',
    'The size, the angle and the place in numbers': 'الحجم والزاوية والموضع بالأرقام',
    'Size and Position…': 'الحجم والموضع…',
    'The whole picture again, upright and in its own size':
        'الصورة كاملة من جديد، مستقيمة وبحجمها الأصلي',
    'Reset Picture': 'إعادة تعيين الصورة',
    'What somebody who cannot see it is told about it': 'الوصف الذي يُقدَّم لمن لا يستطيع رؤيتها',

    /* The groups of symbols.json and emoji.json */
    'Punctuation and spaces': 'علامات الترقيم والمسافات',
    Currency: 'العملات',
    Math: 'الرياضيات',
    Arrows: 'الأسهم',
    Shapes: 'الأشكال',
    Greek: 'اليونانية',
    'Arabic marks and honorifics': 'علامات عربية وعبارات تعظيم',
    Smileys: 'الوجوه',
    People: 'الأشخاص',
    'Animals and nature': 'الحيوانات والطبيعة',
    'Food and drink': 'الطعام والشراب',
    'Travel and places': 'السفر والأماكن',
    Activities: 'الأنشطة',
    Objects: 'الأشياء',
    Symbols: 'الرموز',

    /* The shades of a theme colour */

    /* The shell around the page */
    'Loading editor…': 'جارٍ تحميل المحرر…',
    'The editor could not be loaded. Check your internet connection and try again.':
        'تعذّر تحميل المحرر. تحقق من اتصالك بالإنترنت وحاول مرة أخرى.',
    'Text you had not saved is kept and will be offered to you.':
        'النص الذي لم تحفظه محفوظ لدينا وسيُعرض عليك.',
    Document: 'المستند',
    'Document loaded — 1 block.': 'تم تحميل المستند: كتلة واحدة.',
    'Document loaded — {n} blocks.': {
        zero: 'تم تحميل المستند: بلا كتل.',
        two: 'تم تحميل المستند: كتلتان.',
        few: 'تم تحميل المستند: {n} كتل.',
        other: 'تم تحميل المستند: {n} كتلة.',
    },
    'Error: {message}': 'خطأ: {message}',
    '{band} — double-click the body or press Esc to finish':
        '{band}: انقر نقرًا مزدوجًا فوق نص المستند أو اضغط Esc للإنهاء',
    '{band} (same as previous)': '{band} (كما في السابق)',
    'First Page Header': 'رأس الصفحة الأولى',
    'First Page Footer': 'تذييل الصفحة الأولى',
    'Even Page Header': 'رأس الصفحة الزوجية',
    'Even Page Footer': 'تذييل الصفحة الزوجية',
    'Copy failed — the browser blocked clipboard access. Click the document and try again.':
        'تعذّر النسخ: منع المستعرض الوصول إلى الحافظة. انقر داخل المستند وحاول مرة أخرى.',
    'Copy failed — the editor could not read the selection.':
        'تعذّر النسخ: لم يتمكن المحرر من قراءة التحديد.',
    'Cut failed — the browser blocked clipboard access. Nothing was deleted; click the document and try again.':
        'تعذّر القص: منع المستعرض الوصول إلى الحافظة. لم يُحذف شيء. انقر داخل المستند وحاول مرة أخرى.',
    'Cut only copied — the selection changed before the cut text could be removed. It is on the clipboard and still in the document.':
        'تم النسخ فقط بدلًا من القص: تغيّر التحديد قبل إزالة النص المقصوص. النص موجود في الحافظة وما زال في المستند.',
    'Cut failed — an editor error occurred.': 'تعذّر القص: حدث خطأ في المحرر.',
    'Paste failed — the browser did not let the page read the clipboard. Allow it, or press Ctrl+V in the document.':
        'تعذّر اللصق: لم يسمح المستعرض للصفحة بقراءة الحافظة. اسمح بذلك، أو اضغط Ctrl+V داخل المستند.',
    'editor input': 'إدخال المحرر',
    'Drag to reposition the floating image': 'اسحب لتغيير موضع الصورة',
    'Drag to rotate. Hold Shift for steps of 15°.':
        'اسحب للتدوير. اضغط باستمرار على Shift للتدوير بخطوات من 15°.',

    /* The accessibility mirror */
    Image: 'صورة',
    Formula: 'معادلة',
    'Page header': 'رأس الصفحة',
    'Page footer': 'تذييل الصفحة',
    'Footnote {marker}': 'حاشية سفلية {marker}',
    'Endnote {marker}': 'تعليق ختامي {marker}',
    'Text box: {name}': 'مربع نص: {name}',
    'Leads to the place {name} in this document': 'ينتقل إلى الموضع {name} في هذا المستند',
    'Leads to a place in this document': 'ينتقل إلى موضع في هذا المستند',
    'Cannot be opened: {address}': 'لا يمكن فتحه: {address}',

    /* The tabs and groups of the ribbon */
    Home: 'الصفحة الرئيسية',
    References: 'مراجع',
    View: 'عرض',
    'Header & Footer': 'رأس الصفحة وتذييلها',
    Clipboard: 'الحافظة',
    'Text formatting': 'تنسيق النص',
    Lists: 'القوائم',
    Paragraph: 'الفقرة',
    Styles: 'الأنماط',
    Links: 'الارتباطات',
    'Header and footer': 'رأس الصفحة وتذييلها',
    'Page setup': 'إعداد الصفحة',
    'Page background': 'خلفية الصفحة',
    'Table of contents': 'جدول المحتويات',
    Notes: 'الحواشي',
    Fields: 'الحقول',
    Proofing: 'التدقيق',
    Tracking: 'التعقب',
    Changes: 'التغييرات',
    Show: 'إظهار',
    Appearance: 'المظهر',
    Design: 'تصميم',
    'Rows and columns': 'الصفوف والأعمدة',
    Adjust: 'ضبط الصورة',
    Accessibility: 'إمكانية الوصول',
    Arrange: 'ترتيب',
    'Page numbers': 'أرقام الصفحات',
    Options: 'خيارات',
    Close: 'إغلاق',

    /* The ribbon itself. */
    Ribbon: 'الشريط',
    'More tabs': 'المزيد من علامات التبويب',
    'More {group} options': 'المزيد من خيارات {group}',
    '{what} ({keys})': '{what} ({keys})',
    'Try again': 'حاول مرة أخرى',
    Endnotes: 'التعليقات الختامية',

    /* Printing. */
    'The document could not be printed because the editor restarted. Try again.':
        'تعذّرت طباعة المستند لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'The document could not be printed: {why}': 'تعذّرت طباعة المستند: {why}',
    'The document could not be printed. Try again.': 'تعذّرت طباعة المستند. حاول مرة أخرى.',

    /* The ribbon: Layout, breaks, text boxes, notes */
    'Lay {sections} out in columns': 'تخطيط {sections} في أعمدة',
    'More Columns': 'أعمدة إضافية',
    'Set the margins of {sections}': 'تعيين هوامش {sections}',
    'Turn the page of {sections}': 'تغيير اتجاه صفحة {sections}',
    'Choose the paper size of {sections}': 'اختيار حجم الورق لـ {sections}',
    'These margins leave no room for text on this page':
        'لا تترك هذه الهوامش مكانًا للنص في هذه الصفحة',
    'The margins leave no room for text on this page': 'لا تترك الهوامش مكانًا للنص في هذه الصفحة',
    'Custom Margins': 'هوامش مخصصة',
    'Define custom margins': 'تحديد هوامش مخصصة',
    'More Paper Sizes...': 'أحجام ورق إضافية...',
    'Line Numbers: number the lines in the margin': 'أرقام الأسطر: ترقيم الأسطر في الهامش',
    'Suppress for Current Paragraph': 'منع الترقيم للفقرة الحالية',
    'Line Numbering Options...': 'خيارات ترقيم الأسطر...',
    'Page Borders': 'حدود الصفحة',
    'Page Borders: draw a border around the page': 'حدود الصفحة: رسم حد حول الصفحة',
    Sides: 'الجوانب',
    Box: 'إطار',
    Weight: 'العرض',
    Colors: 'الألوان',
    'There is no page border here': 'لا يوجد حد للصفحة هنا',
    'Remove Page Border': 'إزالة حد الصفحة',
    'Page Break': 'فاصل صفحات',
    'Column Break': 'فاصل أعمدة',
    Breaks: 'فواصل',
    'Insert break': 'إدراج فاصل',
    'Insert a page, column or section break': 'إدراج فاصل صفحات أو أعمدة أو مقاطع',
    'Insert a page break at the caret — the text after it starts a new page':
        'إدراج فاصل صفحات عند المؤشر — يبدأ النص الذي يليه في صفحة جديدة',
    'Insert a column break at the caret — the text after it goes on in the next column':
        'إدراج فاصل أعمدة عند المؤشر — يستمر النص الذي يليه في العمود التالي',
    'Page breaks cannot be inserted inside a table': 'لا يمكن إدراج فواصل الصفحات داخل جدول',
    'Column breaks cannot be inserted inside a table': 'لا يمكن إدراج فواصل الأعمدة داخل جدول',
    'Section breaks cannot be inserted inside a table': 'لا يمكن إدراج فواصل المقاطع داخل جدول',
    'Section Break (Next Page)': 'فاصل مقاطع (الصفحة التالية)',
    'Start a new section on the next page': 'بدء مقطع جديد في الصفحة التالية',
    'Section Break (Continuous)': 'فاصل مقاطع (مستمر)',
    'Start a new section on the same page': 'بدء مقطع جديد في الصفحة نفسها',
    'Section Break (Even Page)': 'فاصل مقاطع (صفحة زوجية)',
    'Start a new section on the next EVEN-numbered page (a blank filler page is added when needed)':
        'بدء مقطع جديد في الصفحة التالية ذات الرقم الزوجي (تُضاف صفحة فارغة عند الحاجة)',
    'Section Break (Odd Page)': 'فاصل مقاطع (صفحة فردية)',
    'Start a new section on the next ODD-numbered page (a blank filler page is added when needed — book chapters)':
        'بدء مقطع جديد في الصفحة التالية ذات الرقم الفردي (تُضاف صفحة فارغة عند الحاجة — لفصول الكتب)',
    'Paragraph borders': 'حدود الفقرة',
    'Paragraph borders…': 'حدود الفقرة…',
    'Page setup (paper size, orientation, section direction, margins)':
        'إعداد الصفحة (حجم الورق والاتجاه واتجاه المقطع والهوامش)',
    'Insert text box': 'إدراج مربع نص',
    'Insert a text box at the caret': 'إدراج مربع نص عند المؤشر',
    'Text Box': 'مربع نص',
    'Close text box editing': 'إغلاق تحرير مربع النص',
    'Return to the document body (Esc)': 'العودة إلى نص المستند (Esc)',
    'Return to the document body': 'العودة إلى نص المستند',
    'Close Text Box': 'إغلاق مربع النص',
    'Return to the document body first': 'عُد إلى نص المستند أولًا',
    'Text boxes inside table cells aren’t supported yet':
        'مربعات النص داخل خلايا الجدول غير مدعومة بعد',
    'Close the text box first': 'أغلق مربع النص أولًا',
    'Close the header or footer first': 'أغلق رأس الصفحة أو تذييلها أولًا',
    'Close the note first': 'أغلق الحاشية أولًا',

    /* Notes, colours, styles, the ruler and the table's own menu */
    'Insert footnote': 'إدراج حاشية سفلية',
    'Insert a footnote at the caret': 'إدراج حاشية سفلية عند المؤشر',
    'Insert endnote': 'إدراج تعليق ختامي',
    'Insert an endnote at the caret': 'إدراج تعليق ختامي عند المؤشر',
    'Close footnote editing': 'إغلاق تحرير الحاشية السفلية',
    'Close endnote editing': 'إغلاق تحرير التعليق الختامي',
    'Close Footnote': 'إغلاق الحاشية',
    'Close Endnote': 'إغلاق التعليق الختامي',
    'Return to the reference in the text (Esc)': 'العودة إلى المرجع في النص (Esc)',
    'Highlight colour': 'لون التمييز',
    'Text colour': 'لون الخط',
    Reset: 'إعادة تعيين',
    'Character style: {name}': 'نمط الحرف: {name}',
    'Paragraph style: {name}': 'نمط الفقرة: {name}',
    'Edit style {name}': 'تحرير النمط {name}',
    'Edit the "{name}" style definition': 'تحرير تعريف النمط «{name}»',
    '{name} (Word built-in)': '{name} (نمط مضمّن في Word)',
    'No character style: the text looks like its paragraph': 'بلا نمط حرف: يظهر النص كفقرته',
    'Character styles': 'أنماط الأحرف',
    'More styles': 'أنماط إضافية',
    'A character style formats the selected text, the others whole paragraphs.':
        'يُنسّق نمط الحرف النص المحدد، وتُنسّق الأنماط الأخرى فقرات كاملة.',
    'Page ruler — drag to set indents and tab stops':
        'مسطرة الصفحة — اسحب لتعيين المسافات البادئة وعلامات الجدولة',
    'First-line indent': 'مسافة بادئة للسطر الأول',
    'Start indent (leading — right edge)': 'المسافة البادئة في البداية (الحافة اليمنى)',
    'Left (start) indent': 'المسافة البادئة في البداية (الحافة اليسرى)',
    'End indent (trailing edge)': 'المسافة البادئة في النهاية',
    '{kind} tab stop — click to cycle kind, drag off ruler to remove':
        'علامة جدولة: {kind} — انقر لتغيير نوعها، واسحبها خارج المسطرة لإزالتها',
    '{kind} tab stop ({leader}) — click to cycle kind, drag off ruler to remove':
        'علامة جدولة: {kind} ({leader}) — انقر لتغيير نوعها، واسحبها خارج المسطرة لإزالتها',
    Decimal: 'عشري',
    Bar: 'شريط',
    'dot leader': 'أحرف سابقة: نقاط',
    'hyphen leader': 'أحرف سابقة: شرطات',
    'underscore leader': 'أحرف سابقة: خط سفلي',
    'heavy leader': 'أحرف سابقة: خط سميك',
    'middle-dot leader': 'أحرف سابقة: نقاط وسطى',
    'Table actions': 'إجراءات الجدول',
    Cells: 'الخلايا',
    'Merge selected cells': 'دمج الخلايا المحددة',
    'Select multiple cells to merge': 'حدد أكثر من خلية لدمجها',
    'Cell Properties…': 'خصائص الخلية…',
    'Repeat header rows': 'تكرار صفوف الرأس',
    'Distribute rows': 'توزيع الصفوف',
    'Distribute columns': 'توزيع الأعمدة',
    'Right-to-left table: the first column is shown on the right':
        'جدول من اليمين إلى اليسار: يظهر العمود الأول على اليمين',
    'Right-to-left table': 'جدول من اليمين إلى اليسار',
    'Drag to move the text box': 'اسحب لنقل مربع النص',

    /* Units, where they stand alone */
    pt: 'نقطة',
    in: 'بوصة',
    'Row {n}': 'الصف {n}',
    'Rows {from}–{to}': 'الصفوف من {from} إلى {to}',
    'Columns {from}–{to}': 'الأعمدة من {from} إلى {to}',

    /* The File menu */
    File: 'ملف',
    New: 'جديد',
    'Open…': 'فتح…',
    Open: 'فتح',
    Save: 'حفظ',
    'Save as…': 'حفظ باسم…',
    'Saving…': 'جارٍ الحفظ…',
    'Print…': 'طباعة…',
    Export: 'تصدير',
    'PDF…': 'PDF…',
    HTML: 'HTML',
    'Plain Text': 'نص عادي',
    'Archival (default)': 'أرشيفي (الافتراضي)',
    'Archival, Unicode': 'أرشيفي، Unicode',
    'Print-ready': 'جاهز للمطبعة',
    'Accessible (tagged), archival': 'سهل الوصول (بعلامات)، أرشيفي',
    'Preparing {n} pages for printing…': {
        one: 'جارٍ تجهيز صفحة واحدة للطباعة…',
        two: 'جارٍ تجهيز صفحتين للطباعة…',
        few: 'جارٍ تجهيز {n} صفحات للطباعة…',
        many: 'جارٍ تجهيز {n} صفحة للطباعة…',
        other: 'جارٍ تجهيز {n} صفحة للطباعة…',
    },
    'Preparing the document for printing…': 'جارٍ تجهيز المستند للطباعة…',
    '{file} is neither a document nor a picture the editor can open.':
        'الملف {file} ليس مستندًا ولا صورة يمكن للمحرر فتحها.',
    'None of these files is a document or a picture the editor can open.':
        'ليس بين هذه الملفات مستند أو صورة يمكن للمحرر فتحها.',
    'The document could not be closed because the editor restarted. Try again.':
        'تعذّر إغلاق المستند لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'The document could not be exported because the editor restarted. Try again.':
        'تعذّر تصدير المستند لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'The file could not be read. It may have been moved or deleted.':
        'تعذّرت قراءة الملف. ربما نُقل أو حُذف.',
    'Password required': 'كلمة المرور مطلوبة',
    '“{file}” is encrypted. Enter its password to open it.':
        'الملف «{file}» مشفّر. أدخل كلمة مروره لفتحه.',
    'Document password': 'كلمة مرور المستند',
    'The password is not stored. Saving writes this document without a password.':
        'لا تُخزَّن كلمة المرور. وعند الحفظ يُكتب المستند بلا كلمة مرور.',
    'That password is incorrect. Try again.': 'كلمة المرور غير صحيحة. حاول مرة أخرى.',
    'Don’t save': 'عدم الحفظ',
    Documents: 'المستندات',
    'Word document': 'مستند Word',

    /* What saving says */
    'The document could not be saved because the editor restarted. Try again.':
        'تعذّر حفظ المستند لأن المحرر أُعيد تشغيله. حاول مرة أخرى.',
    'The document was not saved: another one was opened before the save could begin.':
        'لم يُحفظ المستند: فُتح مستند آخر قبل أن يبدأ الحفظ.',
    'The document is not saved: you chose no place for it.': 'المستند غير محفوظ: لم تختر مكانًا له.',
    '“{file}” is not saved: the browser may not change it. Save again and allow that, or save the document in another place.':
        'الملف «{file}» غير محفوظ: لا يُسمح للمستعرض بتغييره. احفظ مرة أخرى واسمح بذلك، أو احفظ المستند في مكان آخر.',
    '“{file}” could not be saved: the disk is full. Free some space, or save the document in another place.':
        'تعذّر حفظ «{file}»: القرص ممتلئ. أفرغ بعض المساحة، أو احفظ المستند في مكان آخر.',
    '“{file}” could not be saved: the file or its folder is gone. Save again to choose a new place.':
        'تعذّر حفظ «{file}»: الملف أو مجلده لم يعد موجودًا. احفظ مرة أخرى لاختيار مكان جديد.',
    '“{file}” could not be saved: another program may be using it. Close it there, or save the document in another place.':
        'تعذّر حفظ «{file}»: ربما يستخدمه برنامج آخر. أغلقه هناك، أو احفظ المستند في مكان آخر.',
    '“{file}” could not be saved. Try again, or save the document in another place.':
        'تعذّر حفظ «{file}». حاول مرة أخرى، أو احفظ المستند في مكان آخر.',
    'The document could not be saved: {why}': 'تعذّر حفظ المستند: {why}',
    'The document could not be saved. Try again.': 'تعذّر حفظ المستند. حاول مرة أخرى.',

    /* The clipboard */

    /* Borders and shading */
    Colour: 'اللون',
    '⅛ pt — {n} pt': 'بأثمان النقطة: {n} نقطة',
    'Border colour picker': 'منتقي لون الحد',
    'Border colour': 'لون الحد',
    Edges: 'الحواف',
    All: 'الكل',
    'Diagonal down': 'قطري لأسفل',
    'Diagonal up': 'قطري لأعلى',
    'Diagonal down border': 'حد قطري لأسفل',
    'Diagonal up border': 'حد قطري لأعلى',
    'Paragraph Borders': 'حدود الفقرة',
    'Cell Properties': 'خصائص الخلية',
    'No table cell selected.': 'لم تُحدَّد خلية في جدول.',
    '{n} cells selected': {
        one: 'خلية واحدة محددة',
        two: 'خليتان محددتان',
        few: '{n} خلايا محددة',
        many: '{n} خلية محددة',
        other: '{n} خلية محددة',
    },
    'Row {row}, Column {column}': 'الصف {row}، العمود {column}',
    'Shading colour picker': 'منتقي لون التظليل',
    '#RRGGBB or blank to clear': '⁧#RRGGBB أو فارغ للمسح\u2069',

    /* The Font dialog: effects */
    'Effects and character spacing': 'التأثيرات وتباعد الأحرف',
    'Hidden text stays in the document but is not shown, printed or copied. To bring it back, select the text around it and clear this box.':
        'يبقى النص المخفي في المستند، لكنه لا يُعرض ولا يُطبع ولا يُنسخ. لإظهاره من جديد حدد النص المحيط به وألغِ تحديد هذه الخانة.',
    'Hidden text stays in the document but is not shown, printed or copied.':
        'يبقى النص المخفي في المستند، لكنه لا يُعرض ولا يُطبع ولا يُنسخ.',
    'Scale (%)': 'المقياس (%)',
    Expanded: 'موسّع',
    Condensed: 'مكثّف',
    Raised: 'مرتفع',
    Lowered: 'منخفض',
    'Spacing: by (pt)': 'التباعد: بمقدار (نقطة)',
    'Position: by (pt)': 'الموضع: بمقدار (نقطة)',
    'Scale must be between {min} and {max} %.': 'يجب أن يكون المقياس بين {min}% و{max}%.',
    'Spacing must be between 0 and {max} pt.': 'يجب أن يكون التباعد بين 0 و{max} نقطة.',
    'Position must be between 0 and {max} pt.': 'يجب أن يكون الموضع بين 0 و{max} نقطة.',

    /* The style dialog */
    'Leave unchanged': 'ترك دون تغيير',
    On: 'مفعّل',
    Off: 'غير مفعّل',
    'Reset {field} to "Leave unchanged"': 'إعادة {field} إلى «ترك دون تغيير»',
    'Reset to "Leave unchanged"': 'إعادة إلى «ترك دون تغيير»',
    'spacing before': 'التباعد قبل الفقرة',
    'spacing after': 'التباعد بعد الفقرة',
    bold: 'الغامق',
    italic: 'المائل',
    hidden: 'المخفي',
    'font size': 'حجم الخط',
    'text colour': 'لون الخط',
    'Font size must be a number ≥ 1 pt.': 'يجب أن يكون حجم الخط رقمًا لا يقل عن 1 نقطة.',
    'Edit style — {name}': 'تعديل النمط: {name}',
    'Blank fields are left unchanged. Applied changes show wherever the document uses this style.':
        'تُترك الحقول الفارغة دون تغيير. وتظهر التغييرات المطبّقة حيثما استُخدم هذا النمط في المستند.',
    'Modify the "{name}" definition': 'تعديل تعريف «{name}»',
    'Every field is "Leave unchanged" — nothing to apply':
        'كل الحقول «ترك دون تغيير»: لا شيء لتطبيقه',
    'Display name': 'الاسم المعروض',
    'Single (1.0)': 'مفرد (1.0)',
    'Double (2.0)': 'مزدوج (2.0)',
    '{keys}+click to follow': 'اضغط {keys} وانقر لفتح الارتباط',
    'Notes inside table cells aren’t supported yet': 'لا يمكن بعد إدراج الحواشي داخل خلايا الجدول',

    /* A file that was changed elsewhere */
    'The file is no longer there': 'الملف لم يعد موجودًا',
    '“{file}” was moved, renamed or deleted since you opened or last saved it. Your document is complete in this window: save it in a place you choose, or at the old one again.':
        'نُقل الملف «{file}» أو أُعيدت تسميته أو حُذف بعد أن فتحته أو حفظته آخر مرة. مستندك كامل في هذه النافذة: احفظه في مكان تختاره، أو في مكانه القديم من جديد.',
    'Save it there again': 'حفظه هناك من جديد',
    'The file was changed elsewhere': 'تغيّر الملف في مكان آخر',
    'Another program or another tab changed “{file}” since you opened or last saved it here. If you replace it, those changes are lost. A copy keeps both.':
        'غيّر برنامج آخر أو علامة تبويب أخرى الملف «{file}» بعد أن فتحته أو حفظته هنا آخر مرة. إذا استبدلته فستُفقد تلك التغييرات. أما حفظ نسخة فيُبقي على الاثنين.',
    'Another program or another tab changed “{file}” since you opened or last saved it here ({when}). If you replace it, those changes are lost. A copy keeps both.':
        'غيّر برنامج آخر أو علامة تبويب أخرى الملف «{file}» بعد أن فتحته أو حفظته هنا آخر مرة ({when}). إذا استبدلته فستُفقد تلك التغييرات. أما حفظ نسخة فيُبقي على الاثنين.',
    'Save a copy…': 'حفظ نسخة…',
    'Replace the file': 'استبدال الملف',
    'The document is not saved: “{file}” is gone, and you chose no other place.':
        'المستند غير محفوظ: الملف «{file}» لم يعد موجودًا، ولم تختر مكانًا آخر.',
    'The document is not saved: “{file}” stays as it was changed elsewhere.':
        'المستند غير محفوظ: يبقى الملف «{file}» كما تغيّر في مكان آخر.',
    '“{file}” is not saved: it was changed elsewhere just now. Save again to choose what happens to it.':
        'الملف «{file}» غير محفوظ: تغيّر الآن في مكان آخر. احفظ مرة أخرى لتختار ما يحدث له.',
    '“{file}” is also open in another tab.': 'الملف «{file}» مفتوح أيضًا في علامة تبويب أخرى.',
    'What you change there does not appear here, nor the other way round.':
        'ما تغيّره هناك لا يظهر هنا، والعكس صحيح.',
    'Work in one of the two. If you save in both, you are asked before one replaces the other.':
        'اعمل في إحداهما فقط. إذا حفظت في كلتيهما فستُسأل قبل أن تحل إحدى النسختين محل الأخرى.',

    /* Recovery */
    'A document without text': 'مستند بلا نص',
    'Your last change was lost': 'فُقد آخر تغيير أجريته',
    'Your last {n} changes were lost': {
        one: 'فُقد آخر تغيير أجريته',
        two: 'فُقد آخر تغييرين أجريتهما',
        few: 'فُقدت آخر {n} تغييرات أجريتها',
        many: 'فُقد آخر {n} تغييرًا أجريته',
        other: 'فُقد آخر {n} تغيير أجريته',
    },
    'The editor crashed before it had made it, so the recovered document is missing it.':
        'تعطّل المحرر قبل أن ينفّذه، لذلك لا يحتويه المستند المسترد.',
    'The editor crashed before it had made them, so the recovered document is missing them.':
        'تعطّل المحرر قبل أن ينفّذها، لذلك لا يحتويها المستند المسترد.',
    'Look at the place where you were working and repeat what is missing.':
        'راجع الموضع الذي كنت تعمل فيه وأعد ما ينقصه.',

    /* Typing and pasting */
    'Only the text was pasted — the copy is too large to keep its formatting.':
        'تم لصق النص فقط: النسخة أكبر من أن تحتفظ بتنسيقها.',
    'Paste failed — the browser did not let the page read the clipboard. Allow it, or press {keys} in the document.':
        'تعذّر اللصق: لم يسمح المستعرض للصفحة بقراءة الحافظة. اسمح بذلك، أو اضغط {keys} داخل المستند.',
    'Paste failed — the copy is too large. Copy it in smaller parts.':
        'تعذّر اللصق: النسخة كبيرة جدًا. انسخها على أجزاء أصغر.',
    'Paste failed — an editor error occurred.': 'تعذّر اللصق: حدث خطأ في المحرر.',
    'Not replaced: the editor cannot tell which word “{word}” is for. Select the word, then choose the correction again or type it.':
        'لم يُستبدل شيء: لا يعرف المحرر الكلمة التي تخصها «{word}». حدد الكلمة، ثم اختر التصحيح مرة أخرى أو اكتبه.',
    'Not swapped: the editor cannot swap two letters yet. Type them again.':
        'لم يتم التبديل: لا يستطيع المحرر بعد تبديل حرفين. اكتبهما من جديد.',
    'Nothing was changed: the editor cannot do this yet.':
        'لم يتغير شيء: لا يستطيع المحرر القيام بذلك بعد.',
    'Keep the ribbon open': 'إبقاء الشريط مفتوحًا',
    'Show only the tabs': 'إظهار علامات التبويب فقط',
    'Text is shown in another font for now, so lines and pages may break elsewhere. The document itself is not changed.':
        'يُعرض النص حاليًا بخط آخر، لذلك قد تنتهي الأسطر والصفحات في مواضع أخرى. المستند نفسه لم يتغير.',
    'This is taking longer than usual. Check your internet connection.':
        'يستغرق ذلك وقتًا أطول من المعتاد. تحقق من اتصالك بالإنترنت.',
    'Your document is kept.': 'لم يُفقد مستندك.',

    /* Lines of paragraphs and cells */
    'Line between paragraphs': 'خط بين الفقرات',
    '{line}: the paragraphs differ': '{line}: تختلف بين الفقرات',
    'From text (0 to {max} pt)': 'من النص (0 إلى {max} نقطة)',
    'Dashed, small gaps': 'متقطع بفراغات صغيرة',
    'Dashed, large gaps': 'متقطع بفراغات كبيرة',
    'Dash, dot': 'شرطة ونقطة',
    'Dash, dot, dot': 'شرطة ونقطتان',
    Triple: 'ثلاثي',
    'Thick, thin, small gap': 'سميك ورفيع بفراغ صغير',
    'Thin, thick, small gap': 'رفيع وسميك بفراغ صغير',
    'Thin, thick, thin, small gaps': 'رفيع وسميك ورفيع بفراغات صغيرة',
    'Thick, thin, medium gap': 'سميك ورفيع بفراغ متوسط',
    'Thin, thick, medium gap': 'رفيع وسميك بفراغ متوسط',
    'Thin, thick, thin, medium gaps': 'رفيع وسميك ورفيع بفراغات متوسطة',
    'Thick, thin, large gap': 'سميك ورفيع بفراغ كبير',
    'Thin, thick, large gap': 'رفيع وسميك بفراغ كبير',
    'Thin, thick, thin, large gaps': 'رفيع وسميك ورفيع بفراغات كبيرة',
    Wave: 'متموج',
    'Double wave': 'متموج مزدوج',
    'Slanted stripes': 'خطوط مائلة',
    'picture border': 'حد مصوّر',
    'Cell borders': 'حدود الخلية',
    'Lines and fill of the selected cells': 'خطوط الخلايا المحددة وتعبئتها',
    'Cell borders: place the cursor in a table first': 'حدود الخلية: ضع المؤشر في جدول أولًا',
    'Borders and Shading…': 'حدود وتظليل…',
    'Different colours': 'ألوان مختلفة',
    'Take the fill away, also one the table style gives':
        'إزالة التعبئة، حتى التي يعطيها نمط الجدول',
    'Rotate all text 90°': 'تدوير كل النص 90°',
    'Rotate all text 270°': 'تدوير كل النص 270°',
    'Turn the text of the selected cells': 'تدوير نص الخلايا المحددة',
    'Text direction: place the cursor in a table first': 'اتجاه النص: ضع المؤشر في جدول أولًا',
    'Text Direction': 'اتجاه النص',

    /* Scripts of a style */
    'For text in': 'للنص بالكتابة',
    'Bold, italic and the size are kept apart for Latin text and for the complex scripts':
        'يُحفظ الغامق والمائل والحجم للنص اللاتيني على حدة، وللكتابات المركّبة على حدة',
    'All scripts': 'كل الكتابات',
    'Latin script': 'الكتابة اللاتينية',
    'Complex scripts (Arabic, Hebrew, …)': 'الكتابات المركّبة (العربية والعبرية وغيرهما)',
    'Not available: this table is in a control whose content is locked':
        'غير متوفر: هذا الجدول داخل عنصر تحكم محتواه مقفل',

    /* What a save left out */
    'The macros are not in the saved copy.': 'وحدات الماكرو غير موجودة في النسخة المحفوظة.',
    'The digital signature was removed because the document was changed.':
        'أُزيل التوقيع الرقمي لأن المستند تغيّر.',
    'It vouched for the document as it was signed.': 'كان يخص المستند كما كان عند توقيعه.',
    'What you typed is saved. Word would have put the old text back.':
        'ما كتبته محفوظ. ولولا ذلك لأعاد Word النص القديم.',

    /* Equations */
    Equation: 'معادلة',
    'Insert an equation': 'إدراج معادلة',
    'Ready equations': 'معادلات جاهزة',
    'Insert a ready equation': 'إدراج معادلة جاهزة',
    'Equation, empty': 'معادلة فارغة',
    'Centred as a group': 'في الوسط كمجموعة',
    Centred: 'في الوسط',
    'In the line of the text': 'في سطر النص',
    'On a line of its own': 'في سطر مستقل',
    'Place the equation': 'موضع المعادلة',
    'In the line of the text, or on a line of its own': 'في سطر النص، أو في سطر مستقل',
    'This equation holds something the editor cannot change yet, so it stays as it is — delete it and insert a new one to replace it.':
        'في هذه المعادلة شيء لا يستطيع المحرر تغييره بعد، لذلك تبقى كما هي. لاستبدالها احذفها وأدرج معادلة جديدة.',
    Structures: 'البنى',

    /* Text to table and back */
    'Type the character to separate the text with.': 'اكتب الحرف الذي يفصل النص.',
    'Convert Text to Table': 'تحويل النص إلى جدول',
    'Separate text at': 'فصل النص عند',
    'Number of rows': 'عدد الصفوف',
    'as needed': 'حسب الحاجة',
    'Convert Table to Text': 'تحويل الجدول إلى نص',
    'Separate text with': 'فصل النص باستخدام',
    'Select the text to convert first': 'حدد أولًا النص الذي تريد تحويله',
    'Convert Text to Table...': 'تحويل النص إلى جدول...',
    'Convert to Text…': 'تحويل إلى نص…',
    'Turn the selected rows, or the whole table, into text':
        'تحويل الصفوف المحددة، أو الجدول كله، إلى نص',
    'Go to the commented text': 'الانتقال إلى النص الذي عليه التعليق',

    /* The password a document is saved with */
    'The document is not saved: it needs its password.': 'المستند غير محفوظ: يحتاج إلى كلمة مروره.',
    'Encrypt with password…': 'تشفير بكلمة مرور…',
    'The document keeps this password when you save it. It is never stored in the browser.':
        'يحتفظ المستند بكلمة المرور هذه عند حفظه. ولا تُخزَّن أبدًا في المستعرض.',
    'Password needed': 'كلمة المرور مطلوبة',
    'Encrypt Document': 'تشفير المستند',
    'Save without a password': 'الحفظ بلا كلمة مرور',
    'Remove password': 'إزالة كلمة المرور',
    Password: 'كلمة المرور',
    'Reenter password': 'إعادة إدخال كلمة المرور',
    'If you lose or forget the password, it cannot be recovered. Capital and small letters are different.':
        'إذا فقدت كلمة المرور أو نسيتها فلا يمكن استردادها. والأحرف الكبيرة فيها غير الصغيرة.',
    'It takes effect when you save.': 'يسري ذلك عند الحفظ.',
    'Type the password a second time.': 'اكتب كلمة المرور مرة ثانية.',
    'The passwords do not match.': 'كلمتا المرور غير متطابقتين.',
    'This document has a password. Type a new one to change it.':
        'لهذا المستند كلمة مرور. اكتب كلمة جديدة لتغييرها.',
    'Nobody can open the saved file without this password.':
        'لا يمكن لأحد فتح الملف المحفوظ من دون كلمة المرور هذه.',

    /* Shapes and text boxes */
    'A text box stays upright for now: its text cannot be turned yet':
        'يبقى مربع النص في وضعه حاليًا: لا يمكن بعد تدوير نصه',
    'This cannot be turned': 'لا يمكن تدوير هذا',
    'Turn or mirror it': 'تدويره أو عكسه',

    /* The joined state of December 24: fonts, pictures, renderer, recovery */
    'The font {names} could not be loaded': 'تعذّر تحميل الخط {names}',
    'The fonts {names} could not be loaded': {
        one: 'تعذّر تحميل الخط {names}',
        two: 'تعذّر تحميل الخطين {names}',
        other: 'تعذّر تحميل الخطوط {names}',
    },
    'The editor keeps asking for the font. Check your internet connection.':
        'يواصل المحرر طلب الخط. تحقق من اتصالك بالإنترنت.',
    'The editor keeps asking for the fonts. Check your internet connection.': {
        one: 'يواصل المحرر طلب الخط. تحقق من اتصالك بالإنترنت.',
        two: 'يواصل المحرر طلب الخطين. تحقق من اتصالك بالإنترنت.',
        other: 'يواصل المحرر طلب الخطوط. تحقق من اتصالك بالإنترنت.',
    },
    '{n} pictures are too large for the clipboard, and this browser has no copy of them. Copy them again in this browser, then paste.': {
        one:
            'صورة واحدة أكبر من سعة الحافظة، ولا توجد نسخة محفوظة في هذا المستعرض. أعد النسخ في هذا المستعرض، ثم الصق.',
        two:
            'صورتان أكبر من سعة الحافظة، ولا توجد نسخة محفوظة في هذا المستعرض. أعد النسخ في هذا المستعرض، ثم الصق.',
        few:
            '{n} صور أكبر من سعة الحافظة، ولا توجد نسخة محفوظة في هذا المستعرض. أعد النسخ في هذا المستعرض، ثم الصق.',
        other:
            '{n} صورة أكبر من سعة الحافظة، ولا توجد نسخة محفوظة في هذا المستعرض. أعد النسخ في هذا المستعرض، ثم الصق.',
    },
    '{n} pictures would make the document too large to be opened again (all its pictures together may have 112 MiB).': {
        one:
            'إضافة صورة واحدة تجعل المستند أكبر من أن يُفتح مرة أخرى (الحد الأقصى لصوره كلها معًا 112 MiB).',
        two:
            'إضافة صورتين تجعل المستند أكبر من أن يُفتح مرة أخرى (الحد الأقصى لصوره كلها معًا 112 MiB).',
        few:
            'إضافة {n} صور تجعل المستند أكبر من أن يُفتح مرة أخرى (الحد الأقصى لصوره كلها معًا 112 MiB).',
        other:
            'إضافة {n} صورة تجعل المستند أكبر من أن يُفتح مرة أخرى (الحد الأقصى لصوره كلها معًا 112 MiB).',
    },
    '{n} pictures cannot stand in a form field that holds only text.': {
        one: 'لا يمكن وضع صورة واحدة في حقل نموذج لا يقبل إلا النص.',
        two: 'لا يمكن وضع صورتين في حقل نموذج لا يقبل إلا النص.',
        few: 'لا يمكن وضع {n} صور في حقل نموذج لا يقبل إلا النص.',
        other: 'لا يمكن وضع {n} صورة في حقل نموذج لا يقبل إلا النص.',
    },
    'The {from} renderer failed {n} times in a row, so the editor now draws with {to}. Your document is intact.': {
        one: 'تعطّل العارض {from}، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        two:
            'تعطّل العارض {from} مرتين متتاليتين، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        few:
            'تعطّل العارض {from} {n} مرات متتالية، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        other:
            'تعطّل العارض {from} {n} مرة متتالية، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
    },
    'The GPU renderer is not available here': 'عارض GPU غير متاح هنا',
    'This browser has no graphics adapter for it, so the editor goes on drawing with {name}. Your document is intact.':
        'لا يوفّر هذا المستعرض محوّل رسومات له، لذلك يواصل المحرر الرسم باستخدام {name}. مستندك سليم.',
    'Check whether the browser has graphics acceleration switched on.':
        'تحقق من أن تسريع الرسومات مشغّل في المستعرض.',
    'Drawing may be slower. Retry starts the engine with the GPU renderer again and keeps the document.':
        'قد يكون الرسم أبطأ. يعيد الزر «إعادة المحاولة» تشغيل المحرك بعارض GPU ويحتفظ بالمستند.',
    'Running on the compatibility renderer': 'يعمل المحرر بعارض التوافق',
    'The {from} renderer had failed {n} times in a row, so the editor started with {to}.': {
        one: 'كان العارض {from} قد تعطّل، لذلك بدأ المحرر باستخدام {to}.',
        two: 'كان العارض {from} قد تعطّل مرتين متتاليتين، لذلك بدأ المحرر باستخدام {to}.',
        few: 'كان العارض {from} قد تعطّل {n} مرات متتالية، لذلك بدأ المحرر باستخدام {to}.',
        other: 'كان العارض {from} قد تعطّل {n} مرة متتالية، لذلك بدأ المحرر باستخدام {to}.',
    },
    '{n} older ones are kept, too, and offered when you have decided on one of these.': {
        one: 'هناك مستند أقدم محفوظ أيضًا، ويُعرض عليك بعد أن تقرر بشأن أحد هذه المستندات.',
        two: 'هناك مستندان أقدم محفوظان أيضًا، ويُعرضان عليك بعد أن تقرر بشأن أحد هذه المستندات.',
        few: 'هناك {n} مستندات أقدم محفوظة أيضًا، وتُعرض عليك بعد أن تقرر بشأن أحد هذه المستندات.',
        many: 'هناك {n} مستندًا أقدم محفوظًا أيضًا، وتُعرض عليك بعد أن تقرر بشأن أحد هذه المستندات.',
        other: 'هناك {n} مستند أقدم محفوظ أيضًا، وتُعرض عليك بعد أن تقرر بشأن أحد هذه المستندات.',
    },
    '{n} older ones are gone: only the latest are kept.': {
        one: 'لم يعد هناك مستند أقدم: يُحتفظ بالأحدث فقط.',
        two: 'لم يعد مستندان أقدم موجودين: يُحتفظ بالأحدث فقط.',
        few: 'لم تعد {n} مستندات أقدم موجودة: يُحتفظ بالأحدث فقط.',
        many: 'لم يعد {n} مستندًا أقدم موجودًا: يُحتفظ بالأحدث فقط.',
        other: 'لم يعد {n} مستند أقدم موجودًا: يُحتفظ بالأحدث فقط.',
    },
    Retry: 'إعادة المحاولة',

    /* Comments */
    'Edit comment': 'تحرير التعليق',
    'Edit reply': 'تحرير الرد',
    Edit: 'تحرير',
    'Cancel (Esc)': 'إلغاء الأمر (Esc)',
    'Save ({keys})': 'حفظ ({keys})',

    /* Borders */
    '{edge}: the paragraphs differ': '{edge}: يختلف بين الفقرات',
    '{style}, {n} pt': '{style}، {n} نقطة',

    /* The palettes: a colour, its place in the theme, its shade */
    Gold: 'ذهبي',
    Teal: 'أزرق مخضر',
    Pink: 'وردي',
    'Dark Orange': 'برتقالي داكن',
    'Dark Gold': 'ذهبي داكن',
    'Dark Yellow': 'أصفر داكن',
    'Dark Green': 'أخضر داكن',
    'Dark Teal': 'أزرق مخضر داكن',
    'Dark Purple': 'أرجواني داكن',
    'Dark Pink': 'وردي داكن',
    'Light Red': 'أحمر فاتح',
    'Light Orange': 'برتقالي فاتح',
    'Light Gold': 'ذهبي فاتح',
    'Light Yellow': 'أصفر فاتح',
    'Light Teal': 'أزرق مخضر فاتح',
    'Light Purple': 'أرجواني فاتح',
    'Light Pink': 'وردي فاتح',
    'Red-Gray': 'رمادي مائل إلى الأحمر',
    'Orange-Gray': 'رمادي مائل إلى البرتقالي',
    'Gold-Gray': 'رمادي مائل إلى الذهبي',
    'Yellow-Gray': 'رمادي مائل إلى الأصفر',
    'Green-Gray': 'رمادي مائل إلى الأخضر',
    'Teal-Gray': 'رمادي مائل إلى الأزرق المخضر',
    'Blue-Gray': 'أزرق رمادي',
    'Purple-Gray': 'رمادي مائل إلى الأرجواني',
    'Pink-Gray': 'رمادي مائل إلى الوردي',
    'Background 1': 'خلفية 1',
    'Background 2': 'خلفية 2',
    'Text 1': 'نص 1',
    'Text 2': 'نص 2',
    'Accent 1': 'تمييز 1',
    'Accent 2': 'تمييز 2',
    'Accent 3': 'تمييز 3',
    'Accent 4': 'تمييز 4',
    'Accent 5': 'تمييز 5',
    'Accent 6': 'تمييز 6',
    'Lighter {n}%': 'أفتح {n}%',
    'Darker {n}%': 'أغمق {n}%',
};

/** What the engine says to screen readers, with `{places}` for what it puts
 *  in. */
export const ENGINE_ARABIC: Words = {
    /* What the engine announces (crates/engine-wasm/src, `announce`) */
    'Row inserted': 'تم إدراج صف',
    'Column inserted': 'تم إدراج عمود',
    'Row deleted': 'تم حذف الصف',
    'Column deleted': 'تم حذف العمود',
    '{n} rows deleted': {
        two: 'تم حذف صفين',
        few: 'تم حذف {n} صفوف',
        other: 'تم حذف {n} صفًا',
    },
    '{n} columns deleted': {
        two: 'تم حذف عمودين',
        few: 'تم حذف {n} أعمدة',
        other: 'تم حذف {n} عمودًا',
    },
    'Table inserted, {rows} rows by {cols} columns':
        'تم إدراج جدول، عدد الصفوف {rows} وعدد الأعمدة {cols}',
    'Table deleted': 'تم حذف الجدول',
    'Table sorted': 'تم فرز الجدول',
    'Paragraphs sorted': 'تم فرز الفقرات',
    'Cells merged': 'تم دمج الخلايا',
    'Cell split': 'تم تقسيم الخلية',
    'Cells aligned': 'تمت محاذاة الخلايا',
    'Cell shading updated': 'تم تحديث تظليل الخلية',
    'Cell shading cleared': 'تمت إزالة تظليل الخلية',
    'Cell borders updated': 'تم تحديث حدود الخلية',
    'Rows distributed evenly': 'تم توزيع الصفوف بالتساوي',
    'Columns distributed evenly': 'تم توزيع الأعمدة بالتساوي',
    'Table fitted to its contents': 'تمت ملاءمة الجدول لمحتوياته',
    'Table fitted to the page width': 'تمت ملاءمة الجدول لعرض الصفحة',
    'Column widths fixed': 'تم تثبيت عرض الأعمدة',
    'Table style {style}': 'نمط الجدول: {style}',
    'Table style cleared': 'تمت إزالة نمط الجدول',
    'Table style options changed': 'تم تغيير خيارات نمط الجدول',
    'Table properties changed': 'تم تغيير خصائص الجدول',
    'Table set to right-to-left': 'تم ضبط اتجاه الجدول من اليمين إلى اليسار',
    'Table set to left-to-right': 'تم ضبط اتجاه الجدول من اليسار إلى اليمين',
    'Header rows set': 'تم تعيين صفوف الرأس',
    'Header rows removed': 'تمت إزالة صفوف الرأس',
    'Bookmark {name} added': 'تمت إضافة الإشارة المرجعية {name}',
    'Bookmark {name} deleted': 'تم حذف الإشارة المرجعية {name}',
    'Page break inserted': 'تم إدراج فاصل صفحات',
    'Column break inserted': 'تم إدراج فاصل أعمدة',
    'Section break (next page) inserted': 'تم إدراج فاصل مقطعي (الصفحة التالية)',
    'Section break (continuous) inserted': 'تم إدراج فاصل مقطعي (مستمر)',
    'Section break (even page) inserted': 'تم إدراج فاصل مقطعي (صفحة زوجية)',
    'Section break (odd page) inserted': 'تم إدراج فاصل مقطعي (صفحة فردية)',
    'Caption inserted: {name}': 'تم إدراج التسمية التوضيحية: {name}',
    'Table of figures inserted': 'تم إدراج جدول الأشكال',
    'Table of contents inserted': 'تم إدراج جدول المحتويات',
    'Cross-reference inserted': 'تم إدراج الإسناد الترافقي',
    'Cleared character style': 'تمت إزالة نمط الأحرف',
    'Cleared paragraph style': 'تمت إزالة نمط الفقرة',
    'Applied style {style}': 'تم تطبيق النمط {style}',
    'Style {style} updated': 'تم تحديث النمط {style}',
    'Drop cap added': 'تمت إضافة الحرف الاستهلالي',
    'Drop cap removed': 'تمت إزالة الحرف الاستهلالي',
    'Returned to document body': 'تم الرجوع إلى نص المستند',
    'Formatting copied': 'تم نسخ التنسيق',
    'Formatting applied': 'تم تطبيق التنسيق',
    'Formatting cleared': 'تم مسح التنسيق',
    'Character formatting cleared': 'تم مسح تنسيق الأحرف',
    'Paragraph formatting reset': 'تمت إعادة تعيين تنسيق الفقرة',
    'Case changed': 'تم تغيير حالة الأحرف',
    'Font size changed': 'تم تغيير حجم الخط',
    'Indent increased': 'تمت زيادة المسافة البادئة',
    'Indent decreased': 'تم إنقاص المسافة البادئة',
    'Single spacing': 'تباعد مفرد',
    '1.5 line spacing': 'تباعد سطر ونصف',
    'Double spacing': 'تباعد مزدوج',
    'Aligned left': 'تمت المحاذاة إلى اليسار',
    'Aligned right': 'تمت المحاذاة إلى اليمين',
    'Aligned start': 'تمت المحاذاة إلى البداية',
    'Aligned end': 'تمت المحاذاة إلى النهاية',
    'Aligned center': 'تم التوسيط',
    Centered: 'تم التوسيط',
    Justified: 'تم الضبط',
    'Direction set to left to right': 'تم ضبط الاتجاه من اليسار إلى اليمين',
    'Direction set to right to left': 'تم ضبط الاتجاه من اليمين إلى اليسار',
    'Bullet list': 'قائمة نقطية',
    'Numbered list': 'قائمة رقمية',
    'List cleared': 'تمت إزالة القائمة',
    'List level demoted': 'تم خفض مستوى القائمة',
    'List level promoted': 'تم رفع مستوى القائمة',
    'Tab stops updated': 'تم تحديث علامات الجدولة',
    'Page {n}': 'الصفحة {n}',
    'Field codes shown': 'تظهر الآن رموز الحقول',
    'Field results shown': 'تظهر الآن نتائج الحقول',
    'Field code updated': 'تم تحديث رمز الحقل',
    'Fields are up to date': 'الحقول محدّثة',
    'Fields updated': 'تم تحديث الحقول',
    'Editing footnote {name}': 'تحرير الحاشية السفلية {name}',
    'Editing endnote {name}': 'تحرير التعليق الختامي {name}',
    'Editing header': 'تحرير رأس الصفحة',
    'Editing footer': 'تحرير تذييل الصفحة',
    'Editing text box': 'تحرير مربع نص',
    'Editing text box: {name}': 'تحرير مربع النص: {name}',
    'Unlinked from the previous section': 'تم إلغاء الارتباط بالمقطع السابق',
    'Linked to the previous section': 'تم الارتباط بالمقطع السابق',
    'Linked to the previous section — the band is empty': 'تم الارتباط بالمقطع السابق، وهو فارغ',
    'Page number added to the header': 'تمت إضافة رقم الصفحة إلى رأس الصفحة',
    'Page number added to the footer': 'تمت إضافة رقم الصفحة إلى تذييل الصفحة',
    'Page numbers removed': 'تمت إزالة أرقام الصفحات',
    'Track changes on': 'تم تشغيل تعقب التغييرات',
    'Track changes off': 'تم إيقاف تعقب التغييرات',
    'Revision accepted': 'تم قبول التغيير',
    'Revision rejected': 'تم رفض التغيير',
    'All tracked changes accepted': 'تم قبول كل التغييرات المتعقبة',
    'All tracked changes rejected': 'تم رفض كل التغييرات المتعقبة',
    'No tracked changes': 'لا توجد تغييرات متعقبة',
    'No tracked change here': 'لا يوجد تغيير متعقب هنا',
    'Comment added': 'تمت إضافة التعليق',
    'Comment deleted': 'تم حذف التعليق',
    'Comment resolved': 'تم حل التعليق',
    'Comment reopened': 'أُعيد فتح التعليق',
    'Reply added': 'تمت إضافة الرد',
    'Comment edited': 'تم تحرير التعليق',
    'Reply edited': 'تم تحرير الرد',
    'unknown comment id {id}': 'لم يعد التعليق رقم {id} موجودًا في المستند',
    'All markup shown': 'تظهر الآن كافة العلامات',
    'Simple markup shown': 'تظهر الآن علامات بسيطة',
    'No markup shown': 'لا تظهر الآن أي علامات',
    'Original shown': 'يظهر الآن الأصل',
    'Picture inserted': 'تم إدراج الصورة',
    '{n} pictures inserted': {
        two: 'تم إدراج صورتين',
        few: 'تم إدراج {n} صور',
        other: 'تم إدراج {n} صورة',
    },
    'Document closed': 'تم إغلاق المستند',

    /* Its refusals under a protection and in the Original view */
    'This document is protected ({mode}): {why}': 'هذا المستند محمي ({mode}): {why}',
    'it can be read but not edited.': 'يمكن قراءته ولا يمكن تحريره.',
    'only comments can be added.': 'لا يمكن سوى إضافة تعليقات.',
    'this change cannot be recorded as a tracked change.':
        'لا يمكن تسجيل هذا التغيير كتغيير متعقب.',
    'only form fields and content controls can be edited.':
        'لا يمكن سوى تحرير حقول النماذج وعناصر التحكم في المحتوى.',
    'this is not available inside headers, footers, notes and text boxes.':
        'لا يتوفر ذلك داخل رؤوس الصفحات وتذييلاتها والحواشي ومربعات النص.',
    'Track Changes cannot be turned off.': 'لا يمكن إيقاف تعقب التغييرات.',
    'this change is not allowed.': 'هذا التغيير غير مسموح به.',
    'The original is shown, without its changes. Choose another markup view to edit.':
        'يظهر الأصل من دون تغييراته. اختر عرضًا آخر للعلامات لتتمكن من التحرير.',

    /* Why a file does not open (`open_error.rs`, the `error.rs` of the readers) */
    'the file is not a readable ZIP package ({name})': 'ليس الملف حزمة ZIP قابلة للقراءة ({name})',
    '{name}: the part is missing from the package': 'الجزء {name} غير موجود في الحزمة',
    'a relationship points outside the package': 'تشير إحدى العلاقات إلى مكان خارج الحزمة',
    'a package part is not well-formed XML': 'أحد أجزاء الحزمة ليس بتنسيق XML صحيح',
    'a package part is not valid UTF-8 text': 'أحد أجزاء الحزمة ليس نص UTF-8 صالحًا',
    'the document is encrypted (password protected)': 'المستند مشفّر (محمي بكلمة مرور)',
    'the document is encrypted with an unsupported scheme: {name}':
        'المستند مشفّر بطريقة غير مدعومة: {name}',
    'the document is encrypted (password protected); opening encrypted Word 97-2003 .doc files is not supported yet':
        'المستند مشفّر (محمي بكلمة مرور)، ولا يمكن بعد فتح ملفات Word 97-2003 المشفّرة',
    'the password is incorrect': 'كلمة المرور غير صحيحة',
    "package too large: {name} exceeds the reader's limit of {limit}":
        'الحزمة كبيرة جدًا: يتجاوز {name} الحد المسموح به وهو {limit}',
    'the file is {size} bytes, over the {limit}-byte limit':
        'حجم الملف {size} بايت، ويتجاوز الحد المسموح به وهو {limit} بايت',
    'not a .docx package: the file is an OLE compound file (a Word 97-2003 .doc or another legacy binary format)':
        'ليس الملف حزمة ‎.docx، بل ملف OLE مركب (مستند Word 97-2003 أو تنسيق ثنائي قديم آخر)',
    'not a Word document: the compound file has no WordDocument stream (an .xls, .ppt or other OLE file)':
        'ليس الملف مستند Word (قد يكون ملف Excel أو PowerPoint أو ملف OLE آخر)',
    'a Word 6.0/95 or older binary document ({name}); only Word 97-2003 .doc files can be opened':
        'هذا مستند من Word 6.0/95 أو إصدار أقدم ({name})، ولا يمكن فتح سوى المستندات من Word 97-2003 والإصدارات الأحدث',
    'the compound-file container is damaged ({name})': 'الملف المركب تالف ({name})',

    /* The names Word gives its own styles (`style_gallery.rs`, `builtin_table_styles.rs`) */
    'No Spacing': 'بلا تباعد',
    'Heading {n}': 'عنوان {n}',
    Title: 'العنوان',
    Subtitle: 'عنوان فرعي',
    Quote: 'اقتباس',
    'Intense Quote': 'اقتباس مكثف',
    'List Paragraph': 'سرد الفقرات',
    Bibliography: 'المراجع',
    'TOC Heading': 'عنوان جدول المحتويات',
    'TOC {n}': 'جدول المحتويات {n}',
    'Index {n}': 'فهرس {n}',
    'Index Heading': 'عنوان الفهرس',
    'Footnote Text': 'نص حاشية سفلية',
    'Endnote Text': 'نص تعليق ختامي',
    'Comment Text': 'نص تعليق',
    'Comment Subject': 'موضوع تعليق',
    'Normal Indent': 'مسافة بادئة عادية',
    'Table of Authorities': 'جدول المراجع القانونية',
    'TOA Heading': 'عنوان جدول المراجع القانونية',
    'Envelope Address': 'عنوان المغلف',
    'Envelope Return': 'عنوان المرسل على المغلف',
    'Macro Text': 'نص الماكرو',
    'Line Number': 'رقم السطر',
    'Footnote Reference': 'مرجع حاشية سفلية',
    'Endnote Reference': 'مرجع تعليق ختامي',
    'Comment Reference': 'مرجع تعليق',
    'Default Paragraph Font': 'الخط الافتراضي للفقرة',
    'Subtle Emphasis': 'تأكيد بسيط',
    Emphasis: 'تأكيد',
    'Intense Emphasis': 'تأكيد مكثف',
    Strong: 'قوي',
    'Subtle Reference': 'مرجع بسيط',
    'Intense Reference': 'مرجع مكثف',
    'Book Title': 'عنوان الكتاب',
    'Normal Table': 'جدول عادي',
    'Table Grid': 'شبكة الجدول',
    'Grid Table Light': 'جدول شبكة فاتح',
    'Plain Table {n}': 'جدول عادي {n}',
    'Grid Table {n}': 'جدول شبكة {n}',
    'Grid Table {n} Light': 'جدول شبكة {n} فاتح',
    'Grid Table {n} Dark': 'جدول شبكة {n} داكن',
    'Grid Table {n} Colorful': 'جدول شبكة {n} ملون',
    'List Table {n}': 'جدول قائمة {n}',
    'List Table {n} Light': 'جدول قائمة {n} فاتح',
    'List Table {n} Dark': 'جدول قائمة {n} داكن',
    'List Table {n} Colorful': 'جدول قائمة {n} ملون',
    '{style} Accent {n}': '{style}، تمييز {n}',
};
