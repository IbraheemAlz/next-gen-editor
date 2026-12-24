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
        'يحتاج المتصفح إلى نقرة أخرى قبل أن يعرض ملفاتك.',
    'Choose a file…': 'اختيار ملف…',
    'The browser blocked the tab with the pages to print.':
        'حظر المتصفح علامة التبويب التي فيها الصفحات المراد طباعتها.',
    'Open it': 'فتحها',
    'This browser cannot show a PDF, so the document was downloaded as one. Open that file to print it.':
        'لا يستطيع هذا المتصفح عرض ملف PDF، لذلك تم تنزيل المستند بهذا التنسيق. افتح الملف لطباعته.',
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
        'أُغلقت الصفحة أو أُعيد تحميلها وفيها تغييرات غير محفوظة، ولم يتمكن المحرر من وضعها جانبًا (ربما امتلأ تخزين المتصفح)، لذلك أعاد فتحها بدلًا من بدء مستند جديد.',
    'Save your work now; free browser storage to keep earlier sessions aside.':
        'احفظ عملك الآن؛ وأخلِ مساحة في تخزين المتصفح للاحتفاظ بالجلسات السابقة.',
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
            'لم يتمكن المحرر من تسجيل آخر تغيير قبل تعطّله (بسبب خلل في تخزين المتصفح)، لذلك لا يحتويه المستند المسترد.',
        two:
            'لم يتمكن المحرر من تسجيل آخر تغييرين قبل تعطّله (بسبب خلل في تخزين المتصفح)، لذلك لا يحتويهما المستند المسترد.',
        few:
            'لم يتمكن المحرر من تسجيل آخر {n} تغييرات قبل تعطّله (بسبب خلل في تخزين المتصفح)، لذلك لا يحتويها المستند المسترد.',
        other:
            'لم يتمكن المحرر من تسجيل آخر {n} تغييرًا قبل تعطّله (بسبب خلل في تخزين المتصفح)، لذلك لا يحتويها المستند المسترد.',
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
    'The {from} renderer crashed {n} times in a row, so the editor now draws with {to}. Your document is intact.': {
        one: 'تعطّل العارض {from}، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        two:
            'تعطّل العارض {from} مرتين متتاليتين، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        few:
            'تعطّل العارض {from} {n} مرات متتالية، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
        other:
            'تعطّل العارض {from} {n} مرة متتالية، لذلك يرسم المحرر الآن باستخدام {to}. مستندك سليم.',
    },
    'Drawing may be slower. To try the GPU renderer again, use Retry in the Dev HUD (Ctrl+Shift+D).':
        'قد يكون الرسم أبطأ. لتجربة عارض GPU مرة أخرى، استخدم Retry في Dev HUD (Ctrl+Shift+D).',
    'Your edits are not being recorded': 'لا تُسجَّل تغييراتك',
    'The editor could not write its recovery journal (the browser storage may be full or blocked). If the editor crashes now, recovery will miss your recent edits.':
        'لم يتمكن المحرر من كتابة سجل الاسترداد (ربما امتلأ تخزين المتصفح أو حُظر). إذا تعطّل المحرر الآن فستُفقد أحدث تغييراتك.',
    'Save your work now.': 'احفظ عملك الآن.',
    'Changes are not being checkpointed': 'لا تُحفظ نقاط استرداد لتغييراتك',
    'The editor could not write its automatic recovery points (the browser storage may be full or blocked). If the editor crashes now, recent edits may be lost.':
        'لم يتمكن المحرر من كتابة نقاط الاسترداد التلقائية (ربما امتلأ تخزين المتصفح أو حُظر). إذا تعطّل المحرر الآن فقد تُفقد أحدث التغييرات.',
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
