/**
 * Arabic words of the shell around the text (issue #454), a part of the table
 * in `arabic.ts`: the menu of the page (#1185), the document's name (#1186),
 * the list of the keys (#1187), the recent files (#1188).
 */
import type { ArabicPlural } from './arabic';

export const SHELL_ARABIC: Readonly<Record<string, string | ArabicPlural>> = {
    /* The menu of the page */
    'Page menu': 'قائمة الصفحة',
    'Select text or a picture first': 'حدد نصًا أو صورة أولًا',
    'Paste as text only': 'لصق كنص فقط',
    'Link…': 'ارتباط…',
    'Open link': 'فتح الارتباط',
    'Go to the linked place': 'الانتقال إلى موضع الارتباط',
    'Edit link…': 'تحرير الارتباط…',
    'Copy link address': 'نسخ عنوان الارتباط',
    'Alt text…': 'نص بديل…',
    'Accept change': 'قبول التغيير',
    'Accept changes': 'قبول التغييرات',
    'Reject change': 'رفض التغيير',
    'Reject changes': 'رفض التغييرات',
    'The numbers start here already': 'يبدأ الترقيم من هنا بالفعل',
    'There is no list before this one to go on with': 'لا توجد قائمة قبل هذه لمتابعة ترقيمها',
    'Update table of contents': 'تحديث جدول المحتويات',
    'Go to the note': 'الانتقال إلى الحاشية',
    'Not possible from inside the text box': 'غير ممكن من داخل مربع النص',
    'Close header': 'إغلاق رأس الصفحة',
    'Close footer': 'إغلاق تذييل الصفحة',
    'Back to the text': 'العودة إلى النص',

    /* The name of the document */
    'Untitled document': 'مستند بلا عنوان',
    'Not saved': 'غير محفوظ',
    Saved: 'محفوظ',
    'Name of the document': 'اسم المستند',
    'Name of the document: {name}': 'اسم المستند: {name}',
    'Click to give it another name': 'انقر لتغيير الاسم',
    'The next Save uses this name.': 'سيُستخدم هذا الاسم عند الحفظ التالي.',
    'A file name cannot contain any of these: {signs}':
        'لا يمكن أن يحتوي اسم الملف على أي من هذه الرموز: {signs}',

    /* The list of the keys */
    'Keyboard shortcuts': 'اختصارات لوحة المفاتيح',
    Edit: 'تحرير',
    'Move the caret': 'تحريك المؤشر',
    'With Shift the same keys select.': 'مع Shift تُحدِّد المفاتيح نفسها.',
    'Lists and tables': 'القوائم والجداول',
    'A selected picture or shape': 'صورة محددة أو شكل محدد',
    Window: 'النافذة',
    'Select all': 'تحديد الكل',
    'Delete the word before the caret': 'حذف الكلمة قبل المؤشر',
    'Delete the word after the caret': 'حذف الكلمة بعد المؤشر',
    'Open the link at the caret': 'فتح الارتباط عند المؤشر',
    'To a note and back': 'إلى حاشية والعودة منها',
    'Menu of the page': 'قائمة الصفحة',
    'By a letter': 'بمقدار حرف',
    'By a line': 'بمقدار سطر',
    'By a word': 'بمقدار كلمة',
    'By a paragraph': 'بمقدار فقرة',
    'By a screen': 'بمقدار شاشة',
    'To the ends of the line': 'إلى طرفي السطر',
    'To the ends of the document': 'إلى طرفي المستند',
    'One point larger': 'أكبر بنقطة واحدة',
    'One point smaller': 'أصغر بنقطة واحدة',
    'Single spacing': 'تباعد مفرد',
    '1.5 line spacing': 'تباعد سطر ونصف',
    'Double spacing': 'تباعد مزدوج',
    'Heading 1': 'عنوان 1',
    'Heading 2': 'عنوان 2',
    'Heading 3': 'عنوان 3',
    'Clear the formatting of the text': 'مسح تنسيق النص',
    'Clear the formatting of the paragraph': 'مسح تنسيق الفقرة',
    'Copy the formatting': 'نسخ التنسيق',
    'Paste the formatting': 'لصق التنسيق',
    'Non-breaking space': 'مسافة غير فاصلة',
    'Non-breaking hyphen': 'واصلة غير فاصلة',
    'Optional hyphen': 'واصلة اختيارية',
    'List item one level down, from its start': 'خفض عنصر القائمة مستوى واحدًا، من بدايته',
    'List item one level up, from its start': 'رفع عنصر القائمة مستوى واحدًا، من بدايته',
    'Next cell of the table': 'الخلية التالية في الجدول',
    'Previous cell of the table': 'الخلية السابقة في الجدول',
    'Move it, when text flows around it': 'نقلها، إذا كان النص يلتف حولها',
    'Move it by one pixel': 'نقلها بمقدار بكسل واحد',
    'Next and previous picture': 'الصورة التالية والسابقة',
    'Update the fields': 'تحديث الحقول',
    'Show or hide the field codes': 'إظهار رموز الحقول أو إخفاؤها',
    'Open the list of a content control': 'فتح قائمة عنصر تحكم بالمحتوى',
    'This list': 'هذه القائمة',
    'To the ribbon and back': 'إلى الشريط والعودة منه',
    'Show only the tabs of the ribbon, or all of it': 'إظهار علامات تبويب الشريط فقط، أو الشريط كله',
    'Close a box, or leave a header, note or text box':
        'إغلاق مربع، أو مغادرة رأس الصفحة أو الحاشية أو مربع النص',

    /* The recent files */
    'Recent files': 'الملفات الأخيرة',
    'Files you open or save appear here': 'تظهر هنا الملفات التي تفتحها أو تحفظها',
    'Remove from the list': 'إزالة من القائمة',
    'Clear the list': 'مسح القائمة',
    'Delete takes a file off this list. The file itself stays.':
        'يزيل المفتاح Delete الملف من هذه القائمة فقط، ويبقى الملف نفسه في مكانه.',
    '“{name}” is not there any more. It was moved, renamed or deleted.':
        'لم يعد الملف «{name}» موجودًا: نُقل أو أُعيدت تسميته أو حُذف.',
    '“{name}” was not opened: the browser may not read it. Choose it again and allow that.':
        'لم يُفتح الملف «{name}»: لا يُسمح للمتصفح بقراءته. اختره مرة أخرى واسمح بذلك.',
    '“{name}” could not be read. Another program may be using it.':
        'تعذرت قراءة الملف «{name}». ربما يستخدمه برنامج آخر.',
};
