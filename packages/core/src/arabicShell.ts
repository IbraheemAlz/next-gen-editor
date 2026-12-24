/**
 * Arabic words of the shell around the text (issue #454), a part of the table
 * in `arabic.ts`: the menu of the page (#1185), the document's name (#1186).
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
    'Close header': 'إغلاق رأس الصفحة',
    'Close footer': 'إغلاق تذييل الصفحة',
    'Back to the text': 'العودة إلى النص',
    'Cell Properties…': 'خصائص الخلية…',
    'Repeat header rows': 'تكرار صفوف الرأس',
    'Distribute rows': 'توزيع الصفوف',
    'Distribute columns': 'توزيع الأعمدة',
    'Right-to-left table': 'جدول من اليمين إلى اليسار',
    'Right-to-left table: the first column is shown on the right':
        'جدول من اليمين إلى اليسار: يظهر العمود الأول في الجهة اليمنى',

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
};
