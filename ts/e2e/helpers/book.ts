import { crc32, deflateRawSync, deflateSync } from 'node:zlib';

/* A book of about 300 pages, made while the test runs: what somebody who
 * writes a thesis has in one document (title page, contents, list of figures,
 * twelve chapters of numbered headings in three levels, footnotes, pictures,
 * tables, captions, cross-references, an appendix in landscape, an index in two
 * columns, odd and even headers, i ii iii in front and 1 2 3 behind). The test
 * files of `tests/perf` hold one paragraph over and over; nothing in here is
 * said twice. The same options give the same bytes.
 *
 * `tools/perf/book.mjs` reads this file as it stands (Node drops the types), so
 * it imports nothing but Node and uses no TypeScript that needs compiling. */

export interface BookOptions {
    /** The language it is written in; Arabic runs from right to left. */
    lang?: 'en' | 'ar';
    /** With 60 comments and 400 tracked changes. */
    review?: boolean;
    /** How many chapters it has: twelve make about 300 pages, one about 30. */
    chapters?: number;
    seed?: number;
}

export interface BookHeading {
    level: 1 | 2 | 3;
    /** As the numbering counts it ("3.2.1"). */
    number: string;
    text: string;
}

/** What is in the book, counted while it was written. */
export interface BookFacts {
    headings: BookHeading[];
    /** Paragraphs of the body, those of the front matter and of tables left out. */
    paragraphs: number;
    footnotes: number;
    pictures: number;
    /** Those among them with text around them. */
    wrapped: number;
    tables: number;
    /** Figures and tables with a caption, in the order of the document. */
    figures: string[];
    tableCaptions: string[];
    references: number;
    comments: number;
    changes: number;
    /** The word that stands in it again and again, and how often. */
    word: string;
    wordTimes: number;
    /** Paragraphs that begin with a word which stands nowhere else, by chapter
     *  (`places[0]` is in the first one): where a test goes to with Find. */
    places: string[];
    /** The same for the first words of the table with 400 rows (its row 200) and
     *  of the list with 200 items (its first item). */
    inLongTable: string;
    inLongList: string;
}

export interface Book {
    bytes: Uint8Array;
    facts: BookFacts;
}

/* ------------------------------------------------------------- random -- */

/** The same numbers for the same seed (mulberry32). */
function random(seed: number): () => number {
    let a = seed >>> 0;
    return () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

/* -------------------------------------------------------------- words -- */

const ENGLISH = {
    word: 'harbour',
    words: (
        'the a of and to in that for with on as by from this which their was were are is has had not but or its into over ' +
        'under between during after before several many most some other such first second later early recent local central ' +
        'public private common formal informal annual regional northern southern eastern western urban rural trade water ' +
        'stone timber market river road bridge quarter district city town village port ship cargo grain cotton salt copper ' +
        'merchant family council archive record letter ledger contract tax price wage labour season winter summer century ' +
        'decade period year month week method approach model theory concept argument evidence source sample survey interview ' +
        'question answer result finding analysis comparison measure scale level rate share number figure value change growth ' +
        'decline shift pattern structure system network process practice policy reform law court office role group member ' +
        'community population movement migration settlement building house wall gate garden field land soil climate rain ' +
        'flood drought harvest supply demand transport route distance journey traveller account description drawing map plan ' +
        'section chapter volume edition author scholar student teacher school university library museum collection object ' +
        'material technique craft tool design form colour surface edge corner centre border region state empire province ' +
        'governor official clerk engineer worker owner tenant neighbour shows suggests indicates describes explains argues ' +
        'compares measures records reports confirms rejects follows precedes connects separates includes excludes requires ' +
        'allows prevents produces reduces increases remains becomes appears seems considered observed recorded measured ' +
        'compared estimated described published collected carried built repaired replaced abandoned restored extended however ' +
        'therefore moreover although because while where when whether despite without within across along against among ' +
        'gradually rarely often usually nearly almost clearly partly largely mainly directly slowly quickly carefully'
    ).split(' '),
    titles: (
        'Trade and Labour|Water and Stone|The Old Quarter|Sources and Methods|Prices and Wages|The Merchant Families|' +
        'Bridges and Roads|Records of the Council|Building in Timber|A Century of Reform|Maps and Measures|Conclusions'
    ).split('|'),
    heads: (
        'Early Records|The First Survey|Local Practice|A Regional Comparison|Supply and Demand|The Question of Scale|' +
        'Patterns of Change|Evidence from Letters|The Role of the Office|Seasonal Work|Transport and Distance|' +
        'Materials and Craft|The Formal Account|Later Additions|Limits of the Sample|Public and Private|Notes on Method|' +
        'The Eastern District|Growth and Decline|A Second Reading'
    ).split('|'),
    contents: 'Contents',
    figuresTitle: 'List of Figures',
    tablesTitle: 'List of Tables',
    title: 'Trade, Water and Stone',
    subtitle: 'A study of twelve districts',
    figure: 'Figure',
    table: 'Table',
    see: 'see ',
    onPage: ' on page ',
    chapter: 'Chapter ',
    appendix: 'Appendix: The Survey Sheets',
    index: 'Index',
    item: 'Item',
    place: 'Lantern',
    columns: ['District', 'Year', 'Cargo', 'Share', 'Remark'],
    stop: '.',
    comma: ',',
};

const ARABIC: typeof ENGLISH = {
    word: 'الميناء',
    words: (
        'في من على إلى عن مع بين خلال بعد قبل حول ضمن هذا هذه ذلك التي الذي كان كانت يكون تكون لم لا أن إن قد كل بعض ' +
        'عدة أكثر أول ثاني آخر قديم حديث محلي مركزي عام خاص رسمي سنوي إقليمي شمالي جنوبي شرقي غربي حضري ريفي تجارة ماء ' +
        'حجر خشب سوق نهر طريق جسر حي منطقة مدينة بلدة قرية سفينة بضاعة قمح قطن ملح نحاس تاجر عائلة مجلس أرشيف سجل رسالة ' +
        'دفتر عقد ضريبة سعر أجر عمل موسم شتاء صيف قرن عقد فترة سنة شهر أسبوع منهج نموذج نظرية مفهوم حجة دليل مصدر عينة ' +
        'مسح مقابلة سؤال جواب نتيجة تحليل مقارنة قياس مستوى نسبة عدد شكل قيمة تغير نمو تراجع نمط بنية نظام شبكة عملية ' +
        'ممارسة سياسة إصلاح قانون محكمة مكتب دور مجموعة عضو مجتمع سكان حركة هجرة استيطان بناء بيت جدار بوابة حديقة حقل ' +
        'أرض تربة مناخ مطر فيضان جفاف حصاد عرض طلب نقل مسار مسافة رحلة مسافر وصف رسم خريطة خطة قسم فصل مجلد طبعة مؤلف ' +
        'باحث طالب معلم مدرسة جامعة مكتبة متحف مادة تقنية حرفة أداة تصميم لون سطح حافة مركز حدود إقليم دولة ولاية حاكم ' +
        'موظف كاتب مهندس عامل مالك مستأجر جار يبين يوضح يصف يشرح يقارن يقيس يسجل يؤكد يرفض يتبع يسبق يربط يفصل يشمل ' +
        'يتطلب يسمح يمنع ينتج يقلل يزيد يبقى يصبح يظهر تدريجيا نادرا غالبا عادة تقريبا بوضوح جزئيا مباشرة ببطء بسرعة بعناية'
    ).split(' '),
    titles: (
        'التجارة والعمل|الماء والحجر|الحي القديم|المصادر والمناهج|الأسعار والأجور|عائلات التجار|الجسور والطرق|' +
        'سجلات المجلس|البناء بالخشب|قرن من الإصلاح|الخرائط والمقاييس|الخاتمة'
    ).split('|'),
    heads: (
        'السجلات المبكرة|المسح الأول|الممارسة المحلية|مقارنة إقليمية|العرض والطلب|مسألة المقياس|أنماط التغير|' +
        'شواهد من الرسائل|دور المكتب|العمل الموسمي|النقل والمسافة|المواد والحرف|الوصف الرسمي|إضافات لاحقة|حدود العينة|' +
        'العام والخاص|ملاحظات منهجية|المنطقة الشرقية|النمو والتراجع|قراءة ثانية'
    ).split('|'),
    contents: 'المحتويات',
    figuresTitle: 'قائمة الأشكال',
    tablesTitle: 'قائمة الجداول',
    title: 'التجارة والماء والحجر',
    subtitle: 'دراسة في اثنتي عشرة منطقة',
    figure: 'شكل',
    table: 'جدول',
    see: 'انظر ',
    onPage: ' في الصفحة ',
    chapter: 'الفصل ',
    appendix: 'ملحق: أوراق المسح',
    index: 'الفهرس',
    item: 'بند',
    place: 'فانوس',
    columns: ['المنطقة', 'السنة', 'البضاعة', 'النسبة', 'ملاحظة'],
    stop: '.',
    comma: '،',
};

/** A word that stands nowhere else: the place's name and letters that count. */
const placeWord = (name: string, n: number, letters: string): string =>
    name + letters.charAt(n % letters.length) + letters.charAt(Math.floor(n / letters.length));

/* ---------------------------------------------------------------- xml -- */

const NS =
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" ' +
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" ' +
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" ' +
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"';
const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships/';
const MAIN = 'application/vnd.openxmlformats-officedocument.wordprocessingml.';
const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';

const esc = (s: string): string =>
    s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** A zip of deflated entries, all at once. */
function zip(entries: Array<[name: string, data: Uint8Array | string]>): Uint8Array {
    const locals: Buffer[] = [];
    const centrals: Buffer[] = [];
    let at = 0;
    for (const [name, content] of entries) {
        const data = typeof content === 'string' ? Buffer.from(content, 'utf8') : Buffer.from(content);
        const packed = deflateRawSync(data, { level: 6 });
        const stored = packed.length >= data.length;
        const body = stored ? data : packed;
        const nameBytes = Buffer.from(name, 'utf8');
        const crc = crc32(data);
        const local = Buffer.alloc(30);
        local.writeUInt32LE(0x04034b50, 0);
        local.writeUInt16LE(20, 4);
        local.writeUInt16LE(stored ? 0 : 8, 8);
        local.writeUInt16LE(0x21, 12);
        local.writeUInt32LE(crc, 14);
        local.writeUInt32LE(body.length, 18);
        local.writeUInt32LE(data.length, 22);
        local.writeUInt16LE(nameBytes.length, 26);
        const central = Buffer.alloc(46);
        central.writeUInt32LE(0x02014b50, 0);
        central.writeUInt16LE(20, 4);
        central.writeUInt16LE(20, 6);
        central.writeUInt16LE(stored ? 0 : 8, 10);
        central.writeUInt16LE(0x21, 14);
        central.writeUInt32LE(crc, 16);
        central.writeUInt32LE(body.length, 20);
        central.writeUInt32LE(data.length, 24);
        central.writeUInt16LE(nameBytes.length, 28);
        central.writeUInt32LE(at, 42);
        locals.push(local, nameBytes, body);
        centrals.push(central, nameBytes);
        at += local.length + nameBytes.length + body.length;
    }
    const directory = Buffer.concat(centrals);
    const end = Buffer.alloc(22);
    end.writeUInt32LE(0x06054b50, 0);
    end.writeUInt16LE(entries.length, 8);
    end.writeUInt16LE(entries.length, 10);
    end.writeUInt32LE(directory.length, 12);
    end.writeUInt32LE(at, 16);
    return new Uint8Array(Buffer.concat([...locals, directory, end]));
}

/** A picture nobody has twice: two colours running into each other, with a grid
 *  that shifts from one to the next. */
function picture(n: number, w: number, h: number): Uint8Array {
    const chunk = (type: string, data: Buffer): Buffer => {
        const out = Buffer.alloc(12 + data.length);
        out.writeUInt32BE(data.length, 0);
        out.write(type, 4, 'ascii');
        data.copy(out, 8);
        out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)) >>> 0, 8 + data.length);
        return out;
    };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(w, 0);
    ihdr.writeUInt32BE(h, 4);
    ihdr[8] = 8;
    ihdr[9] = 2;
    const raw = Buffer.alloc((w * 3 + 1) * h);
    for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
            const at = y * (w * 3 + 1) + 1 + x * 3;
            const line = (x + n * 7) % 40 < 2 || (y + n * 11) % 40 < 2 ? 60 : 0;
            raw[at] = 90 + ((n * 53) % 120) - line + ((x * 40) / w);
            raw[at + 1] = 120 + ((n * 31) % 90) - line + ((y * 40) / h);
            raw[at + 2] = 100 + ((n * 17) % 110) - line;
        }
    }
    return new Uint8Array(
        Buffer.concat([
            Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
            chunk('IHDR', ihdr),
            chunk('IDAT', deflateSync(raw, { level: 3 })),
            chunk('IEND', Buffer.alloc(0)),
        ]),
    );
}

/* --------------------------------------------------------------- parts -- */

function stylesPart(rtl: boolean): string {
    const paragraph = (id: string, name: string, based: string, pPr: string, rPr = '', next = ''): string =>
        `<w:style w:type="paragraph" w:styleId="${id}"><w:name w:val="${name}"/>` +
        (based ? `<w:basedOn w:val="${based}"/>` : '') +
        (next ? `<w:next w:val="${next}"/>` : '') +
        `<w:uiPriority w:val="9"/><w:qFormat/><w:pPr>${pPr}</w:pPr>${rPr ? `<w:rPr>${rPr}</w:rPr>` : ''}</w:style>`;
    const heading = (n: number, size: number, before: number): string =>
        paragraph(
            `Heading${n}`,
            `heading ${n}`,
            'Normal',
            `<w:keepNext/><w:keepLines/><w:numPr><w:ilvl w:val="${n - 1}"/><w:numId w:val="1"/></w:numPr>` +
                `<w:spacing w:before="${before}" w:after="120"/><w:outlineLvl w:val="${n - 1}"/>`,
            '<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/><w:b/><w:bCs/>' +
                `<w:sz w:val="${size}"/><w:szCs w:val="${size}"/>`,
            'Normal',
        );
    const toc = (n: number): string =>
        paragraph(
            `TOC${n}`,
            `toc ${n}`,
            'Normal',
            `<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="8630"/></w:tabs><w:spacing w:after="40"/>` +
                `<w:ind w:${rtl ? 'start' : 'left'}="${(n - 1) * 240}"/>`,
            '',
            'Normal',
        );
    return (
        `${XML}<w:styles ${NS}><w:docDefaults><w:rPrDefault><w:rPr>` +
        '<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="Times New Roman" w:cs="Times New Roman"/>' +
        `<w:sz w:val="24"/><w:szCs w:val="${rtl ? 28 : 24}"/><w:lang w:val="en-GB" w:bidi="ar-SA"/>` +
        '</w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults>' +
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/>' +
        '<w:pPr><w:spacing w:after="120" w:line="300" w:lineRule="auto"/><w:jc w:val="both"/></w:pPr></w:style>' +
        '<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/></w:style>' +
        '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr>' +
        '<w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/>' +
        '<w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>' +
        heading(1, 36, 480) +
        heading(2, 28, 320) +
        heading(3, 24, 240) +
        paragraph('Title', 'Title', 'Normal', '<w:spacing w:before="2400" w:after="240"/><w:jc w:val="center"/>', '<w:b/><w:bCs/><w:sz w:val="56"/><w:szCs w:val="56"/>', 'Normal') +
        paragraph('Subtitle', 'Subtitle', 'Normal', '<w:jc w:val="center"/>', '<w:i/><w:iCs/><w:sz w:val="32"/><w:szCs w:val="32"/>', 'Normal') +
        paragraph('TOCHeading', 'TOC Heading', 'Normal', '<w:keepNext/><w:spacing w:before="240" w:after="240"/>', '<w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="32"/>', 'Normal') +
        toc(1) +
        toc(2) +
        toc(3) +
        paragraph('TableofFigures', 'table of figures', 'Normal', '<w:tabs><w:tab w:val="right" w:leader="dot" w:pos="8630"/></w:tabs><w:spacing w:after="40"/>', '', 'Normal') +
        paragraph('Caption', 'caption', 'Normal', '<w:spacing w:after="240" w:line="240" w:lineRule="auto"/><w:jc w:val="center"/>', '<w:i/><w:iCs/><w:sz w:val="20"/><w:szCs w:val="20"/>', 'Normal') +
        paragraph('Quote', 'Quote', 'Normal', '<w:ind w:left="720" w:right="720"/>', '<w:i/><w:iCs/>', 'Normal') +
        paragraph('ListParagraph', 'List Paragraph', 'Normal', '<w:ind w:left="720"/><w:contextualSpacing/>') +
        paragraph('FootnoteText', 'footnote text', 'Normal', '<w:spacing w:after="0" w:line="240" w:lineRule="auto"/>', '<w:sz w:val="20"/><w:szCs w:val="20"/>') +
        paragraph('Header', 'header', 'Normal', '<w:tabs><w:tab w:val="center" w:pos="4320"/><w:tab w:val="right" w:pos="8640"/></w:tabs><w:spacing w:after="0"/>', '<w:sz w:val="20"/><w:szCs w:val="20"/>') +
        paragraph('Footer', 'footer', 'Normal', '<w:spacing w:after="0"/><w:jc w:val="center"/>', '<w:sz w:val="20"/><w:szCs w:val="20"/>') +
        paragraph('Index1', 'index 1', 'Normal', '<w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:jc w:val="left"/>', '<w:sz w:val="20"/><w:szCs w:val="20"/>') +
        paragraph('CommentText', 'annotation text', 'Normal', '<w:spacing w:line="240" w:lineRule="auto"/>', '<w:sz w:val="20"/><w:szCs w:val="20"/>') +
        '<w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>' +
        '<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>' +
        '<w:style w:type="character" w:styleId="CommentReference"><w:name w:val="annotation reference"/><w:rPr><w:sz w:val="16"/><w:szCs w:val="16"/></w:rPr></w:style>' +
        '<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/>' +
        '<w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders>' +
        ['top', 'left', 'bottom', 'right', 'insideH', 'insideV']
            .map((side) => `<w:${side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>`)
            .join('') +
        '</w:tblBorders></w:tblPr></w:style></w:styles>'
    );
}

function numberingPart(): string {
    const level = (n: number, fmt: string, text: string, style: string, left: number, hanging: number): string =>
        `<w:lvl w:ilvl="${n}"><w:start w:val="1"/><w:numFmt w:val="${fmt}"/>${style}<w:lvlText w:val="${text}"/>` +
        `<w:lvlJc w:val="left"/><w:pPr><w:ind w:left="${left}" w:hanging="${hanging}"/></w:pPr></w:lvl>`;
    const headings = Array.from({ length: 9 }, (_, n) =>
        level(
            n,
            'decimal',
            Array.from({ length: n + 1 }, (_, k) => `%${k + 1}`).join('.'),
            n < 3 ? `<w:pStyle w:val="Heading${n + 1}"/>` : '',
            432 + n * 144,
            432 + n * 144,
        ),
    ).join('');
    const formats = ['decimal', 'lowerLetter', 'lowerRoman'];
    const numbers = Array.from({ length: 9 }, (_, n) =>
        level(n, formats[n % 3]!, `%${n + 1}.`, '', 720 * (n + 1), 360),
    ).join('');
    const bullets = Array.from({ length: 9 }, (_, n) => level(n, 'bullet', '•', '', 720 * (n + 1), 360)).join('');
    const abstract = (id: number, levels: string): string =>
        `<w:abstractNum w:abstractNumId="${id}"><w:multiLevelType w:val="multilevel"/>${levels}</w:abstractNum>`;
    return (
        `${XML}<w:numbering ${NS}>${abstract(0, headings)}${abstract(1, numbers)}${abstract(2, bullets)}` +
        '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>' +
        '<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>' +
        '<w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num>' +
        /* A list of its own for the long one, so that it begins at 1. */
        '<w:num w:numId="4"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>' +
        '</w:numbering>'
    );
}

/* ---------------------------------------------------------------- book -- */

export function makeBook(options: BookOptions = {}): Book {
    const { lang = 'en', review = false, chapters = 12, seed = 300 } = options;
    const rtl = lang === 'ar';
    const say = rtl ? ARABIC : ENGLISH;
    const next = random(seed);
    const upTo = (n: number): number => Math.floor(next() * n);
    const oneOf = <T>(list: T[]): T => list[upTo(list.length)]!;
    const letters = rtl ? 'ابتثجحخدذرز' : 'abcdefghijk';

    const facts: BookFacts = {
        headings: [],
        paragraphs: 0,
        footnotes: 0,
        pictures: 0,
        wrapped: 0,
        tables: 0,
        figures: [],
        tableCaptions: [],
        references: 0,
        comments: 0,
        changes: 0,
        word: say.word,
        wordTimes: 0,
        places: [],
        inLongTable: placeWord(say.place, 100, letters),
        inLongList: placeWord(say.place, 101, letters),
    };
    const share = chapters / 12;
    const quota = {
        footnotes: Math.round(150 * share),
        pictures: Math.round(40 * share),
        wrapped: Math.round(10 * share),
        references: Math.round(100 * share),
        comments: review ? Math.round(60 * share) : 0,
        changes: review ? Math.round(400 * share) : 0,
        word: Math.round(2000 * share),
        entries: Math.round(160 * share),
    };

    /* ---- runs ---- */
    const runLook = (look = ''): string => {
        const all = look + (rtl ? '<w:rtl/>' : '');
        return all === '' ? '' : `<w:rPr>${all}</w:rPr>`;
    };
    const run = (text: string, look = ''): string =>
        `<w:r>${runLook(look)}<w:t xml:space="preserve">${esc(text)}</w:t></w:r>`;
    const field = (code: string, result: string, look = ''): string =>
        `<w:r>${runLook(look)}<w:fldChar w:fldCharType="begin"/></w:r>` +
        `<w:r>${runLook(look)}<w:instrText xml:space="preserve"> ${esc(code)} </w:instrText></w:r>` +
        `<w:r>${runLook(look)}<w:fldChar w:fldCharType="separate"/></w:r>` +
        run(result, look) +
        `<w:r>${runLook(look)}<w:fldChar w:fldCharType="end"/></w:r>`;
    const para = (content: string, style = '', more = ''): string => {
        const pPr = (style ? `<w:pStyle w:val="${style}"/>` : '') + more.replace('<!bidi>', rtl ? '<w:bidi/>' : '');
        const bidi = rtl && !more.includes('<!bidi>') ? '<w:bidi/>' : '';
        const all = pPr + bidi;
        return `<w:p>${all ? `<w:pPr>${all}</w:pPr>` : ''}${content}</w:p>`;
    };

    /* ---- text ---- */
    const sentence = (): string => {
        const words = Array.from({ length: 6 + upTo(16) }, () => oneOf(say.words));
        if (words.length > 11) words[5 + upTo(4)] += say.comma;
        if (next() < 0.12) words[2 + upTo(3)] = String(1700 + upTo(250));
        const first = words[0]!;
        words[0] = first.charAt(0).toUpperCase() + first.slice(1);
        return words.join(' ') + say.stop;
    };
    const text = (sentences: number): string => Array.from({ length: sentences }, sentence).join(' ');

    /** The body's paragraphs, written as pieces first: what goes into them (the
     *  word, notes, references, changes) is spread over all of them at the end. */
    type Piece = { text: string; look: string } | { xml: string };
    interface Body {
        pieces: Piece[];
        style: string;
        more: string;
    }
    const blocks: Array<string | Body> = [];
    const bodies: Body[] = [];
    const push = (pieces: Piece[], style = '', more = ''): Body => {
        const body = { pieces, style, more };
        blocks.push(body);
        bodies.push(body);
        facts.paragraphs += 1;
        return body;
    };

    /* ---- headings ---- */
    const counts = [0, 0, 0];
    let bookmark = 100;
    const headingMarks: string[] = [];
    const heading = (level: 1 | 2 | 3, title: string): void => {
        counts[level - 1]! += 1;
        for (let k = level; k < 3; k++) counts[k] = 0;
        const number = counts.slice(0, level).join('.');
        const mark = `_Toc${1000 + facts.headings.length}`;
        headingMarks.push(mark);
        facts.headings.push({ level, number, text: title });
        bookmark += 1;
        blocks.push(
            para(
                `<w:bookmarkStart w:id="${bookmark}" w:name="${mark}"/>${run(title)}<w:bookmarkEnd w:id="${bookmark}"/>`,
                `Heading${level}`,
                level === 1 ? '<w:pageBreakBefore/><!bidi>' : '<!bidi>',
            ),
        );
    };

    /* ---- pictures, tables, captions ---- */
    const media: Array<[string, Uint8Array]> = [];
    const pictureRels: string[] = [];
    const drawing = (wrapped: boolean): string => {
        facts.pictures += 1;
        const n = facts.pictures;
        const [w, h] = wrapped ? [320, 240] : [560 + (n % 4) * 40, 300 + (n % 3) * 40];
        media.push([`word/media/image${n}.png`, picture(n, w, h)]);
        pictureRels.push(`<Relationship Id="rIdP${n}" Type="${REL}image" Target="media/image${n}.png"/>`);
        const cx = wrapped ? 2_286_000 : 4_572_000;
        const cy = Math.round((cx * h) / w);
        const graphic =
            `<wp:docPr id="${n}" name="Picture ${n}"/>` +
            '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>' +
            `<pic:nvPicPr><pic:cNvPr id="${n}" name="image${n}.png"/><pic:cNvPicPr/></pic:nvPicPr>` +
            `<pic:blipFill><a:blip r:embed="rIdP${n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>` +
            `<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="${cx}" cy="${cy}"/></a:xfrm>` +
            '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>';
        if (!wrapped) {
            return (
                '<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">' +
                `<wp:extent cx="${cx}" cy="${cy}"/>${graphic}</wp:inline></w:drawing></w:r>`
            );
        }
        facts.wrapped += 1;
        const side = facts.wrapped % 2 ? 'right' : 'left';
        return (
            '<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" ' +
            `relativeHeight="${n}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">` +
            `<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:align>${side}</wp:align></wp:positionH>` +
            '<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>' +
            `<wp:extent cx="${cx}" cy="${cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/>` +
            `${graphic}</wp:anchor></w:drawing></w:r>`
        );
    };
    const caption = (what: 'figure' | 'table'): void => {
        const list = what === 'figure' ? facts.figures : facts.tableCaptions;
        const words = Array.from({ length: 4 + upTo(5) }, () => oneOf(say.words)).join(' ');
        list.push(words);
        const label = say[what];
        const seq = what === 'figure' ? 'Figure' : 'Table';
        bookmark += 1;
        blocks.push(
            para(
                `<w:bookmarkStart w:id="${bookmark}" w:name="_Ref${seq}${list.length}"/>${run(`${label} `)}` +
                    `${field(`SEQ ${seq} \\* ARABIC`, String(list.length))}<w:bookmarkEnd w:id="${bookmark}"/>` +
                    run(`: ${words}`),
                'Caption',
                what === 'table' ? '<w:keepNext/><!bidi>' : '<!bidi>',
            ),
        );
    };
    const table = (rows: number, columns: number, words: number, named?: { row: number; word: string }): void => {
        facts.tables += 1;
        caption('table');
        const width = Math.floor(8640 / columns);
        const cell = (content: string, look = ''): string =>
            `<w:tc><w:tcPr><w:tcW w:w="${width}" w:type="dxa"/></w:tcPr>${para(run(content, look), '', '<!bidi><w:jc w:val="left"/>')}</w:tc>`;
        const head =
            '<w:tr><w:trPr><w:tblHeader/></w:trPr>' +
            Array.from({ length: columns }, (_, c) => cell(say.columns[c % say.columns.length]!, '<w:b/><w:bCs/>')).join('') +
            '</w:tr>';
        const lines = Array.from({ length: rows - 1 }, (_, r) => {
            const cells = Array.from({ length: columns }, (_, c) => {
                if (c === 1) return cell(String(1700 + upTo(250)));
                if (c === 3) return cell(`${upTo(100)}.${upTo(10)} %`);
                const own = named?.row === r + 1 && c === 0 ? `${named.word} ` : '';
                return cell(own + Array.from({ length: 1 + upTo(words) }, () => oneOf(say.words)).join(' '));
            });
            return `<w:tr>${cells.join('')}</w:tr>`;
        }).join('');
        blocks.push(
            `<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>${rtl ? '<w:bidiVisual/>' : ''}<w:tblW w:w="${width * columns}" w:type="dxa"/>` +
                `<w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>${`<w:gridCol w:w="${width}"/>`.repeat(columns)}</w:tblGrid>` +
                `${head}${lines}</w:tbl>`,
        );
        blocks.push(para('', '', '<!bidi>'));
    };

    /* ---- chapters ---- */
    /* Where the long things stand: the table over six pages in the first half, the
       one with 400 rows and the list with 200 items in the second. */
    const longTable = Math.max(0, Math.round(chapters * 0.75) - 1);
    const sixPages = Math.max(0, Math.round(chapters * 0.33) - 1);
    const longList = Math.max(0, Math.round(chapters * 0.58) - 1);
    let pictures = 0;
    let wrapped = 0;
    let tables = 0;
    const small = Math.max(1, Math.round(30 * share)) - (chapters >= 3 ? 2 : 0);
    const steps = chapters * 15;
    let step = 0;
    for (let c = 0; c < chapters; c++) {
        heading(1, say.titles[c % say.titles.length]!);
        const word = placeWord(say.place, c, letters);
        facts.places.push(word);
        push([{ text: `${word} ${text(4)}`, look: '' }]);
        push([{ text: text(3 + upTo(4)), look: '' }]);
        push([{ text: text(2), look: '' }], 'Quote');
        for (let s = 0; s < 5; s++) {
            heading(2, oneOf(say.heads));
            for (let k = 0; k < 2; k++) push([{ text: text(2 + upTo(5)), look: '' }]);
            for (let t = 0; t < 3; t++) {
                heading(3, oneOf(say.heads));
                step += 1;
                for (let k = 0; k < 8; k++) {
                    const pieces: Piece[] = [{ text: text(1 + upTo(7)), look: '' }];
                    if (next() < 0.25) pieces.push({ text: ` ${sentence()}`, look: '<w:i/><w:iCs/>' });
                    if (next() < 0.2) pieces.push({ text: ` ${sentence()}`, look: '<w:b/><w:bCs/>' });
                    if (k === 3 && wrapped < Math.round((quota.wrapped * step) / steps)) {
                        wrapped += 1;
                        pictures += 1;
                        pieces.unshift({ xml: drawing(true) });
                    }
                    if (k === 5 && s % 2 === 1 && t === 1) {
                        push(pieces);
                        const items = 3 + upTo(5);
                        for (let i = 0; i < items; i++) {
                            push(
                                [{ text: text(1), look: '' }],
                                'ListParagraph',
                                `<w:numPr><w:ilvl w:val="${i % 3 === 2 ? 1 : 0}"/><w:numId w:val="3"/></w:numPr>`,
                            );
                        }
                        continue;
                    }
                    push(pieces);
                }
                if (pictures < Math.round((quota.pictures * step) / steps)) {
                    pictures += 1;
                    blocks.push(para(drawing(false), '', '<w:keepNext/><!bidi><w:jc w:val="center"/>'));
                    caption('figure');
                }
                if (tables < Math.round((small * step) / steps)) {
                    tables += 1;
                    table(4 + upTo(9), 3 + upTo(3), 4);
                }
                if (chapters >= 3 && c === sixPages && s === 2 && t === 1) table(150, 4, 9);
                if (chapters >= 3 && c === longTable && s === 1 && t === 1) {
                    table(400, 4, 3, { row: 200, word: facts.inLongTable });
                }
                if (c === longList && s === 1 && t === 1) {
                    for (let i = 0; i < 200; i++) {
                        const own = i === 0 ? `${facts.inLongList} ` : '';
                        push(
                            [{ text: `${own}${say.item} ${i + 1} ${oneOf(say.words)} ${oneOf(say.words)}`, look: '' }],
                            'ListParagraph',
                            '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="4"/></w:numPr>',
                        );
                    }
                }
            }
        }
    }

    /* ---- what is spread over all of it ---- */
    const plain = bodies.filter((b) => b.style === '');
    /** `times` places among the plain paragraphs, evenly, each with a piece of text in it. */
    const spread = (times: number, at: (body: Body, n: number) => void): void => {
        for (let n = 0; n < times; n++) at(plain[Math.floor(((n + 0.5) * plain.length) / times)]!, n);
    };
    /** Cut the first long enough piece of text between two words and put `xml` there. */
    const between = (body: Body, xml: (word: string) => string, takeWord = false): boolean => {
        const pieces = body.pieces;
        for (let i = pieces.length - 1; i >= 0; i--) {
            const piece = pieces[i]!;
            if (!('text' in piece)) continue;
            const spaces: number[] = [];
            for (let k = piece.text.indexOf(' ', 1); k > 0; k = piece.text.indexOf(' ', k + 1)) spaces.push(k);
            if (spaces.length < 6) continue;
            const at = 2 + upTo(spaces.length - 5);
            const cut = spaces[at]!;
            const until = takeWord ? spaces[at + 2]! : cut;
            pieces.splice(
                i,
                1,
                { text: piece.text.slice(0, cut), look: piece.look },
                { xml: xml(piece.text.slice(cut, until)) },
                { text: piece.text.slice(until), look: piece.look },
            );
            return true;
        }
        return false;
    };

    /* The word first, while the paragraphs are whole: never at the start, where a
       place has its name. */
    for (let n = 0; n < quota.word; n++) {
        const body = plain[n % plain.length]!;
        const piece = body.pieces.find((p): p is { text: string; look: string } => 'text' in p)!;
        const cut = piece.text.indexOf(' ', 8 + upTo(Math.max(1, piece.text.length - 20)));
        if (cut < 0) piece.text = piece.text.replace(/(.)$/, ` ${say.word}$1`);
        else piece.text = `${piece.text.slice(0, cut)} ${say.word}${piece.text.slice(cut)}`;
        facts.wordTimes += 1;
    }
    const notes: string[] = [];
    spread(quota.footnotes, (body) => {
        const id = notes.length + 1;
        const added = between(
            body,
            () => `<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="${id}"/></w:r>`,
        );
        if (!added) return;
        notes.push(
            `<w:footnote w:id="${id}">${para(
                `<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r>${run(` ${text(1 + (id % 3))}`)}`,
                'FootnoteText',
                '<!bidi>',
            )}</w:footnote>`,
        );
        facts.footnotes += 1;
    });
    spread(quota.references, (body, n) => {
        const figure = 1 + (n % Math.max(1, facts.figures.length));
        const tableNo = 1 + (n % Math.max(1, facts.tableCaptions.length));
        const target = facts.headings[(n * 7) % facts.headings.length]!;
        const mark = headingMarks[(n * 7) % facts.headings.length]!;
        const xml =
            n % 3 === 0
                ? field(`REF _RefFigure${figure} \\h`, `${say.figure} ${figure}`) +
                  run(say.onPage) +
                  field(`PAGEREF _RefFigure${figure} \\h`, '1')
                : n % 3 === 1
                  ? field(`REF _RefTable${tableNo} \\h`, `${say.table} ${tableNo}`)
                  : field(`REF ${mark} \\r \\h`, target.number);
        if (between(body, () => `${run(` (${say.see}`)}${xml}${run(')')}`)) facts.references += 1;
    });
    const entries = new Map<string, number>();
    spread(quota.entries, (body, n) => {
        const term = say.words[(40 + n * 3) % say.words.length]!;
        const added = between(
            body,
            () =>
                `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> XE "${esc(term)}" </w:instrText></w:r>` +
                '<w:r><w:fldChar w:fldCharType="end"/></w:r>',
        );
        if (added) entries.set(term, (entries.get(term) ?? 0) + 1);
    });
    const comments: string[] = [];
    const stamp = (n: number): string => `2026-${String(1 + (n % 9)).padStart(2, '0')}-${String(1 + (n % 27)).padStart(2, '0')}T10:00:00Z`;
    spread(quota.comments, (body) => {
        const id = comments.length;
        const added = between(
            body,
            (words) =>
                `<w:commentRangeStart w:id="${id}"/>${run(words)}<w:commentRangeEnd w:id="${id}"/>` +
                `<w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="${id}"/></w:r>`,
            true,
        );
        if (!added) return;
        comments.push(
            `<w:comment w:id="${id}" w:author="Reviewer ${1 + (id % 3)}" w:date="${stamp(id)}" w:initials="R${1 + (id % 3)}">` +
                `${para(run(text(1)), 'CommentText', '<!bidi>')}</w:comment>`,
        );
        facts.comments += 1;
    });
    let change = 5000;
    spread(quota.changes, (body, n) => {
        change += 1;
        const who = `w:id="${change}" w:author="Reviewer ${1 + (n % 2)}" w:date="${stamp(n)}"`;
        const extra = ` ${oneOf(say.words)} ${oneOf(say.words)}`;
        const added =
            n % 5 === 4
                ? between(
                      body,
                      (words) =>
                          `<w:r><w:rPr><w:b/><w:bCs/>${rtl ? '<w:rtl/>' : ''}<w:rPrChange ${who}><w:rPr>${rtl ? '<w:rtl/>' : ''}</w:rPr></w:rPrChange></w:rPr>` +
                          `<w:t xml:space="preserve">${esc(words)}</w:t></w:r>`,
                      true,
                  )
                : n % 5 < 2
                  ? between(body, () => `<w:ins ${who}>${run(extra)}</w:ins>`)
                  : between(
                        body,
                        () => `<w:del ${who}>${run(extra).replace('<w:t ', '<w:delText ').replace('</w:t>', '</w:delText>')}</w:del>`,
                    );
        if (added) facts.changes += 1;
    });

    /* ---- front matter ---- */
    const front: string[] = [
        para(run(say.title), 'Title', '<!bidi>'),
        para(run(say.subtitle), 'Subtitle', '<!bidi>'),
        para('<w:r><w:br w:type="page"/></w:r>', '', '<!bidi>'),
    ];
    /** A list with page numbers made by a field: the first row opens it, the last closes it. */
    const fieldList = (title: string, code: string, rows: Array<{ style: string; mark: string; text: string }>): void => {
        front.push(para(run(title), 'TOCHeading', '<!bidi>'));
        rows.forEach((row, n) => {
            const open =
                n === 0
                    ? `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> ${esc(code)} </w:instrText></w:r>` +
                      '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
                    : '';
            front.push(
                para(
                    `${open}<w:hyperlink w:anchor="${row.mark}" w:history="1">${run(row.text)}<w:r>${runLook()}<w:tab/></w:r>` +
                        `${field(`PAGEREF ${row.mark} \\h`, '1')}</w:hyperlink>`,
                    row.style,
                    '<!bidi>',
                ),
            );
        });
        front.push(para('<w:r><w:fldChar w:fldCharType="end"/></w:r>', '', '<!bidi>'));
    };
    fieldList(
        say.contents,
        'TOC \\o "1-3" \\h \\z \\u',
        facts.headings.map((h, n) => ({
            style: `TOC${h.level}`,
            mark: headingMarks[n]!,
            text: `${h.number} ${h.text}`,
        })),
    );
    fieldList(
        say.figuresTitle,
        'TOC \\h \\z \\c "Figure"',
        facts.figures.map((f, n) => ({
            style: 'TableofFigures',
            mark: `_RefFigure${n + 1}`,
            text: `${say.figure} ${n + 1}: ${f}`,
        })),
    );

    /* ---- sections ---- */
    const section = (o: {
        type?: string;
        landscape?: boolean;
        numbers?: string;
        columns?: number;
        heads?: boolean;
        title?: boolean;
    }): string =>
        '<w:sectPr>' +
        (o.heads
            ? '<w:headerReference w:type="default" r:id="rIdH1"/><w:headerReference w:type="even" r:id="rIdH2"/>' +
              '<w:footerReference w:type="default" r:id="rIdF1"/><w:footerReference w:type="even" r:id="rIdF1"/>'
            : '') +
        (o.type ? `<w:type w:val="${o.type}"/>` : '') +
        (o.landscape
            ? '<w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>'
            : '<w:pgSz w:w="12240" w:h="15840"/>') +
        '<w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="720" w:footer="720" w:gutter="0"/>' +
        (o.numbers ?? '') +
        `<w:cols w:space="720"${o.columns ? ` w:num="${o.columns}"` : ''}/>` +
        (o.title ? '<w:titlePg/>' : '') +
        (rtl ? '<w:bidi/>' : '') +
        '</w:sectPr>';
    const ends = (sectPr: string): string => `<w:p><w:pPr>${rtl ? '<w:bidi/>' : ''}${sectPr}</w:pPr></w:p>`;

    const written = blocks.map((block) => {
        if (typeof block === 'string') return block;
        const content = block.pieces
            .map((p) => ('xml' in p ? p.xml : p.text === '' ? '' : run(p.text, p.look)))
            .join('');
        return para(content, block.style, `${block.more}<!bidi>`);
    });
    const appendix: string[] = [];
    {
        const mark = `_Toc${1000 + facts.headings.length}`;
        appendix.push(
            para(
                `<w:bookmarkStart w:id="99" w:name="${mark}"/>${run(say.appendix)}<w:bookmarkEnd w:id="99"/>`,
                'TOCHeading',
                '<!bidi>',
            ),
        );
        for (let n = 0; n < Math.max(4, Math.round(24 * share)); n++) appendix.push(para(run(text(4 + upTo(5))), '', '<!bidi>'));
    }
    const terms = [...entries.keys()].sort();
    const index = terms.map((term, n) =>
        para(
            (n === 0
                ? '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> INDEX \\e ", " \\c "2" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>'
                : '') +
                run(`${term}${say.comma} 1`) +
                (n === terms.length - 1 ? '<w:r><w:fldChar w:fldCharType="end"/></w:r>' : ''),
            'Index1',
            '<!bidi>',
        ),
    );
    const body =
        front.join('') +
        ends(section({ heads: true, title: true, numbers: '<w:pgNumType w:fmt="lowerRoman" w:start="1"/>' })) +
        written.join('') +
        ends(section({ heads: true, type: 'nextPage', numbers: '<w:pgNumType w:fmt="decimal" w:start="1"/>' })) +
        appendix.join('') +
        ends(section({ type: 'nextPage', landscape: true })) +
        para(run(say.index), 'TOCHeading', '<!bidi>') +
        ends(section({ type: 'nextPage' })) +
        index.join('') +
        section({ type: 'continuous', columns: 2 });

    const header = (even: boolean): string =>
        `${XML}<w:hdr ${NS}>${para(
            even ? `${field('PAGE', '1')}<w:r>${runLook()}<w:tab/><w:tab/></w:r>${run(say.title)}` : `${run(say.subtitle)}<w:r>${runLook()}<w:tab/><w:tab/></w:r>${field('PAGE', '1')}`,
            'Header',
            '<!bidi>',
        )}</w:hdr>`;
    const footer = `${XML}<w:ftr ${NS}>${para(field('PAGE', '1'), 'Footer', '<!bidi>')}</w:ftr>`;
    const footnotes =
        `${XML}<w:footnotes ${NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>` +
        `<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>${notes.join('')}</w:footnotes>`;
    const parts: Array<[name: string, kind: string, xml: string]> = [
        ['styles', 'styles', stylesPart(rtl)],
        ['numbering', 'numbering', numberingPart()],
        [
            'settings',
            'settings',
            `${XML}<w:settings ${NS}><w:evenAndOddHeaders/><w:defaultTabStop w:val="720"/><w:compat>` +
                '<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>',
        ],
        ['footnotes', 'footnotes', footnotes],
        ['header1', 'header', header(false)],
        ['header2', 'header', header(true)],
        ['footer1', 'footer', footer],
    ];
    if (review) parts.push(['comments', 'comments', `${XML}<w:comments ${NS}>${comments.join('')}</w:comments>`]);
    const ids: Record<string, string> = { header1: 'rIdH1', header2: 'rIdH2', footer1: 'rIdF1' };

    const bytes = zip([
        [
            '[Content_Types].xml',
            `${XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">` +
                '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
                '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>' +
                `<Override PartName="/word/document.xml" ContentType="${MAIN}document.main+xml"/>` +
                parts.map(([name, kind]) => `<Override PartName="/word/${name}.xml" ContentType="${MAIN}${kind}+xml"/>`).join('') +
                '</Types>',
        ],
        [
            '_rels/.rels',
            `${XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">` +
                `<Relationship Id="rId1" Type="${REL}officeDocument" Target="word/document.xml"/></Relationships>`,
        ],
        ['word/document.xml', `${XML}<w:document ${NS}><w:body>${body}</w:body></w:document>`],
        [
            'word/_rels/document.xml.rels',
            `${XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">` +
                parts.map(([name, kind], n) => `<Relationship Id="${ids[name] ?? `rId${n + 1}`}" Type="${REL}${kind}" Target="${name}.xml"/>`).join('') +
                `${pictureRels.join('')}</Relationships>`,
        ],
        ...parts.map(([name, , xml]): [string, string] => [`word/${name}.xml`, xml]),
        ...media,
    ]);
    return { bytes, facts };
}
