#!/usr/bin/env python3
"""Twelve ordinary documents, made in code, for `compare.py`: make_documents.py <output folder>

A CV, a letter, a report, an Arabic contract, a two-language agreement, an invoice, minutes, a newsletter, a chapter of a
thesis, a form, a price list and a certificate, each with the parts and settings Word writes for them. The people, firms
and numbers are invented.
"""
import random
import sys
from pathlib import Path

from wordml import *  # noqa: F403

ENGLISH = """
The harbour handled eleven percent more containers than in the year before, although two of the four cranes stood still for most of the spring.
Every figure in this section comes from the monthly returns, which the terminals send in by the fifth working day.
We asked the three largest shippers what mattered most to them, and all of them named the same two things: certainty about the berth and a short wait at the gate.
A shorter wait does not need a wider road; it needs a better forecast of who arrives when.
The night shift was reduced to one crew in October.
Energy use fell by a sixth after the old lamps along the quay had been replaced, and the saving paid for the work within fourteen months.
Neither the insurer nor the port authority raised an objection to the revised plan.
Trucks that had booked a slot spent twenty-three minutes on the site, those without one spent an hour and ten.
It would be wrong to read too much into a single quarter, but the direction is clear.
Maintenance was planned around the tides and not, as before, around the calendar.
The committee visited both sites on a wet Tuesday morning and saw for itself how little room there is between the tracks and the fence.
Costs rose more slowly than traffic for the first time since 2019.
Staff turnover remains the weak point: one in five of the drivers hired last year has already left.
The new software shows each planner the same picture at the same time, which ended a long quarrel about whose list was the right one.
Several members of the council would rather wait for the results of the noise survey.
Where the ground is soft, the slabs were laid on a bed of crushed stone forty centimetres deep.
An independent engineer checked the calculations and found them sound.
In the third week the pumps failed twice, and both times the spare set took over within a minute.
The savings are real but uneven, since most of them come from a handful of large customers.
Half of the budget is spent on people, a quarter on power and fuel, and the rest on everything else.
Nothing in the agreement prevents either side from asking for a review after two years.
The survey reached 1,240 households, of which 612 answered every question.
Older residents worry about the noise, younger ones about the lack of a bus after ten in the evening.
What began as a trial with nine lorries now carries a third of all inland freight.
There was no money left for the second phase, so the first was made to work harder.
Most of the delays had one cause: papers that did not match the cargo.
For the coming year the plan foresees a second gate, a covered inspection area and a rest room for the drivers.
The results were presented to the public in June and are available from the port office on request.
Such a comparison is only fair when the weather is taken into account.
Six of the ten measures have been completed, three are under way, and one has been dropped.
""".strip().split('\n')

SCHOLARLY = """
The earliest charters say nothing about tolls, and it is only in the second half of the century that the word appears in the accounts of the town.
Historians have long assumed that the river trade declined because of the wars, yet the surviving registers tell a different story.
Between 1482 and 1497 the number of boats that passed the upper bridge almost doubled, while the value of the average cargo fell by a third.
This is not the pattern of a trade in decline but of one that had opened itself to smaller merchants.
Whether the council understood what was happening is another matter.
Its minutes return again and again to the same complaints: false weights, boats moored without leave, and strangers who sold directly to the villages.
The ordinance of 1491 answered all three at once, and it did so with a severity that surprised even its supporters.
A merchant who was caught twice lost not only his goods but the right to enter the market for a year and a day.
Enforcement, however, depended on two officers and a boy, and the officers were themselves the sons of merchants.
It is hardly surprising that the fines recorded in the following decade would not have paid for the parchment on which they were written.
What the registers do show is a slow change in the kind of goods that travelled downstream.
Salt and iron gave way to paper, glass and finished cloth, and with them came a different class of customer.
The archive of the chapter house preserves forty-one letters from these years, most of them unpublished.
They were written in haste, often in a mixture of two languages, and they assume a reader who already knew the persons and the quarrels.
Read together with the accounts they allow us to follow a single consignment from the workshop to the buyer.
Such a reading has its limits, because the letters that survive are those that somebody had a reason to keep.
A dispute left a file; an agreement kept left nothing at all.
The sample is therefore weighted towards failure, and any conclusion about ordinary practice must allow for that.
Even so, three observations seem safe.
Credit was given more freely than the ordinances permitted, the terms were longer than the theologians would have approved, and default was rarer than either expected.
The second observation deserves particular attention, since it contradicts the view that the market was held together by family ties alone.
Of the ninety-three debts that can be traced to their settlement, only nineteen were owed to a relative.
The remainder rested on reputation, on written obligations and, in a few cases, on the word of a priest.
In this respect the town was less unusual than its own chroniclers liked to believe.
""".strip().split('\n')

ARABIC = """
يلتزم الطرف الثاني بتنفيذ جميع الأعمال المتفق عليها في هذا العقد وفقا للمواصفات الفنية المعتمدة وفي المواعيد المحددة في الجدول الزمني المرفق.
لا يجوز لأي من الطرفين التنازل عن هذا العقد أو عن أي جزء منه للغير إلا بموافقة خطية مسبقة من الطرف الآخر.
يدفع الطرف الأول للطرف الثاني مبلغا إجماليا قدره 480,000 ريال على أربع دفعات متساوية خلال مدة العقد.
تبدأ مدة هذا العقد من تاريخ 15/01/2026 وتنتهي بتاريخ 14/01/2027 ما لم يتفق الطرفان على تمديدها كتابة.
يحق للطرف الأول معاينة الأعمال في أي وقت يراه مناسبا وإبداء ملاحظاته عليها خلال سبعة أيام عمل من تاريخ المعاينة.
يتحمل الطرف الثاني مسؤولية الأخطاء التي تقع منه أو من العاملين لديه أثناء تنفيذ الأعمال وما يترتب عليها من أضرار.
تعد المراسلات المرسلة بالبريد الإلكتروني إلى العناوين المذكورة في هذا العقد مراسلات صحيحة ومنتجة لآثارها.
في حال تأخر الطرف الثاني عن التسليم تحسب غرامة قدرها 1% من قيمة العقد عن كل أسبوع تأخير وبحد أقصى 10%.
يحافظ الطرفان على سرية المعلومات التي يطلعان عليها بسبب هذا العقد ولا يجوز الإفصاح عنها إلا بحكم القانون.
إذا تعذر تنفيذ العقد بسبب قوة قاهرة وجب على الطرف المتضرر إبلاغ الطرف الآخر خلال ثلاثة أيام من وقوعها.
تكون جميع التقارير باللغة العربية ويجوز إرفاق نسخة باللغة الإنجليزية عند الحاجة إلى ذلك.
تسلم النسخة النهائية من الأعمال على نظام Oracle Database 19c مع دليل التشغيل وخطة التدريب.
يقدم الطرف الثاني ضمانا بنكيا نهائيا بنسبة 5% من قيمة العقد خلال عشرة أيام من تاريخ التوقيع.
تختص المحاكم المختصة في مدينة الرياض بالنظر في أي نزاع ينشأ عن تفسير هذا العقد أو تنفيذه بعد تعذر الحل الودي.
يجوز للطرف الأول إنهاء العقد إذا أخل الطرف الثاني بأحد التزاماته الجوهرية ولم يصحح الإخلال خلال خمسة عشر يوما من إنذاره.
حرر هذا العقد من نسختين أصليتين متطابقتين بيد كل طرف نسخة منها للعمل بموجبها.
""".strip().split('\n')

CLAUSES_EN = """
The Supplier shall carry out the Services with reasonable care and skill, in accordance with the specification in Schedule 1 and within the times stated in the programme.
Neither party may assign this Agreement or any part of it without the prior written consent of the other, which shall not be unreasonably withheld.
The Client shall pay the Supplier a total of SAR 480,000 in four equal instalments over the term of this Agreement.
This Agreement begins on 15 January 2026 and ends on 14 January 2027 unless the parties agree in writing to extend it.
The Client may inspect the work at any reasonable time and shall give its comments within seven working days of the inspection.
The Supplier is liable for errors made by itself or by its staff in the course of the work and for the loss that follows from them.
Messages sent by electronic mail to the addresses stated in this Agreement are valid notices.
If delivery is late, damages of 1% of the price are due for each week of delay, up to a limit of 10%.
Each party shall keep confidential the information it learns because of this Agreement and shall disclose it only where the law requires.
If performance is prevented by an event beyond a party's control, that party shall inform the other within three days.
All reports shall be written in Arabic; a copy in English may be attached where it is needed.
The final version shall be delivered on Oracle Database 19c together with the operating manual and the training plan.
""".strip().split('\n')


class Text:
    """Sentences in an order that is the same in every run."""

    def __init__(self, seed, bank):
        self.random, self.bank, self.left = random.Random(seed), bank, []

    def __call__(self, sentences):
        out = []
        for _ in range(sentences):
            if not self.left:
                self.left = self.random.sample(self.bank, len(self.bank))
            out.append(self.left.pop())
        return ' '.join(out)


def cv(path):
    k = Package(size=10.5, after=80, line=252)
    rule = line_border('bottom', 6, 1, '2F5496')
    head = lambda t: p(t, style='Heading2', borders=rule, before=240, after=80)
    job = lambda what, when: p(r(what, b=True), '\t', r(when, color='5A5A5A'), tabs=[('right', 9746)], keep_next=True, after=0)
    where = lambda t: p(r(t, i=True), keep_next=True, after=40)
    dot = lambda t: p(t, style='ListParagraph', num=(1, 0), after=20)
    skill = lambda a, c: row(cell(2400, p(r(a, b=True), after=40)), cell(7346, p(c, after=40)))
    body = [
        p('Layla Haddad', style='Title', jc='center'),
        p('Riyadh, Saudi Arabia  |  +966 11 555 0143  |  layla.haddad@example.com  |  example.com/in/layla-haddad', jc='center', after=200,
          borders=line_border('bottom', 4, 6, 'A5A5A5')),
        head('Profile'),
        p('Operations manager with fourteen years of experience in ports, warehousing and inland transport. Has led teams of up to '
          'sixty people, opened two terminals on time and within budget, and introduced booking systems that cut waiting times by '
          'more than half. Works in English, Arabic and French, and enjoys turning a pile of numbers into a decision that people '
          'on the floor can use the next morning.'),
        head('Experience'),
        job('Head of Terminal Operations', 'March 2021 – present'), where('Meridian Harbour Services, Jeddah'),
        dot('Responsible for three berths, 140 employees and an annual budget of 62 million riyals.'),
        dot('Introduced appointment slots for lorries; the average time on site fell from seventy minutes to twenty-three within a year, and complaints from hauliers fell by eighty percent.'),
        dot('Negotiated a new shift agreement with the works council, which ended weekend overtime.'),
        dot('Built a daily report that shows berth, crane and gate figures on one page; it is now used at four other sites.'),
        job('Operations Manager', 'June 2016 – February 2021'), where('Gulf Inland Logistics, Dammam'),
        dot('Planned the move of a 22,000 square metre warehouse without a single day of closure.'),
        dot('Reduced damage to goods in transit from 1.9% to 0.4% by changing how pallets are wrapped, labelled and checked at the loading ramp.'),
        dot('Trained eleven supervisors, seven of whom now lead departments of their own.'),
        job('Transport Planner', 'September 2012 – May 2016'), where('Desert Line Freight, Riyadh'),
        dot('Scheduled forty vehicles a day across five regions.'),
        dot('Replaced paper route sheets with a shared plan, saving each driver about half an hour per day.'),
        head('Education'),
        job('MSc Supply Chain Management', '2010 – 2012'), where('University of Southampton, United Kingdom'),
        job('BSc Industrial Engineering, second class honours, upper division', '2006 – 2010'), where('King Saud University, Riyadh'),
        head('Skills'),
        table([2400, 7346],
              skill('Languages', 'Arabic (native), English (fluent), French (good working knowledge)'),
              skill('Software', 'SAP EWM, Oracle Transportation Management, Power BI, Excel including macros, SQL for reporting'),
              skill('Certificates', 'Lean Six Sigma Black Belt (2019), PMP (2017), Dangerous Goods Safety Adviser (2015, renewed 2020)'),
              skill('Interests', 'Long-distance running, restoring old radios, volunteer teacher of mathematics on Saturday mornings'),
              style='TableNormal', look='0000'),
        head('References'), p('Available on request.'),
    ]
    k.save(path, ''.join(body), section(margins=(1080, 1080, 1080, 1080)), lists=[BULLETS])


def letter(path):
    k = Package(size=11, after=160, line=259, fonts='Arial')
    logo = k.add_picture(120, 60, (47, 84, 150))
    small = dict(size=8.5, color='5A5A5A')
    top = k.band('header', table([5400, 3626], row(
        cell(5400, p(picture(logo, 1, 90, 45), style='Header')),
        cell(3626, p(r('Meridian Harbour Services Ltd', b=True, size=10), style='Header', jc='right'),
             p(r('14 Quay Road, Jeddah 23513', **small), style='Header', jc='right'),
             p(r('Telephone +966 12 555 0100', **small), style='Header', jc='right'),
             p(r('www.meridian-harbour.example', **small), style='Header', jc='right'), valign='center')),
        style='TableNormal', look='0000') + p(style='Header', borders=line_border('bottom', 12, 1, '2F5496')))
    bottom = k.band('footer', p(r('Registered in Jeddah, No. 4030 118 552\tVAT 300 118 552 900 003\tBank SA03 8000 0000 6080 1016 7519', size=7.5),
                                style='Footer', borders=line_border('top', 4, 4, 'A5A5A5')))
    plain = dict(after=0, line=240)
    body = [
        p('Ms Hanna Lindqvist', **plain), p('Purchasing Department', **plain), p('Nordic Paper AB', **plain),
        p('Storgatan 48', **plain), p('852 30 Sundsvall', **plain), p('Sweden', after=480, line=240),
        p('Jeddah, 24 December 2026', jc='right', after=360),
        p(r('Your enquiry of 3 December: storage and onward transport of paper reels', b=True), after=240),
        p('Dear Ms Lindqvist,'),
        p('Thank you for your enquiry and for the time you gave us on the telephone last week. We have looked at the volumes you expect '
          'for the coming year and are pleased to offer you covered storage for up to 1,800 reels at our southern terminal, together with '
          'onward transport to your customers in Riyadh, Dammam and Buraydah.', jc='both'),
        p('Paper is a sensitive cargo. The hall we have in mind was refitted in the spring: it has a sealed floor, humidity control between '
          '45 and 55 percent, and clamp trucks with pressure sensors, so that the reels are neither crushed nor marked. Two of our '
          'supervisors have been trained by a manufacturer in Finland and would be your daily contacts. You are welcome to see the hall '
          'at any time; the quietest hours are before nine in the morning.', jc='both'),
        p('Our prices are as follows. They hold until 31 January 2027 and do not include customs duties:', jc='both', keep_next=True),
        table([4800, 2113, 2113],
              row(cell(4800, p(r('Service', b=True), after=60, before=60), fill='E7E6E6'), cell(2113, p(r('Unit', b=True), after=60, before=60), fill='E7E6E6'),
                  cell(2113, p(r('Price (SAR)', b=True), after=60, before=60, jc='right'), fill='E7E6E6')),
              *(row(cell(4800, p(a, after=60, before=60)), cell(2113, p(u, after=60, before=60)), cell(2113, p(v, after=60, before=60, jc='right')))
                for a, u, v in (('Unloading and inspection', 'reel', '18.50'), ('Storage with humidity control', 'reel per week', '6.20'),
                                ('Transport to Riyadh', 'lorry of 24 reels', '2,950.00')))),
        p('If the offer suits you, please return the enclosed copy with your signature. We would then reserve the hall from 1 February. Should '
          'your plans change, a message two weeks ahead is enough; we do not charge for space that was reserved but not used.', jc='both', before=240),
        p('We would be glad to work with you.', jc='both'),
        p('Yours sincerely,', after=960, keep_next=True),
        p('Omar Al-Fahad', keep_next=True, **plain), p('Commercial Director', after=360, line=240),
        p(r('Enclosures: copy for signature, plan of the hall, general terms', size=9)),
    ]
    refs = top + bottom
    k.save(path, ''.join(body), section(margins=(2268, 1440, 1440, 1440), refs=refs), fonts=dict(minor='Arial', major='Arial'))


def report(path):
    k = Package(numbered_headings=True)
    text = Text(3, ENGLISH)
    chart = k.add_picture(300, 150, (91, 155, 213))
    top = k.band('header', p('Meridian Harbour Services\t\tAnnual report 2026', style='Header'))
    bottom = k.band('footer', p('\tPage ', field('PAGE', '2'), ' of ', field('NUMPAGES', '9'), style='Footer'))
    marks = iter(range(1, 99))
    index = []

    def head(depth, name, number, page):
        mark = f'_Toc{190000 + len(index)}'
        index.append((depth, number, name, page, mark))
        return p(bookmark(next(marks), mark, r(name)), style=f'Heading{depth}')

    def caption(kind, number, words):
        return p(r(f'{kind} '), field(f'SEQ {kind} \\* ARABIC', str(number)), r(f': {words}'), style='Caption', keep_next=kind == 'Table')

    figures = lambda *rows: table(
        [3005, 2003, 2004, 2004],
        row(*(cell(w, p(r(t, b=True), jc=None if n == 0 else 'right')) for n, (w, t) in enumerate(zip([3005, 2003, 2004, 2004], rows[0])))),
        *(row(*(cell(w, p(t, jc=None if n == 0 else 'right')) for n, (w, t) in enumerate(zip([3005, 2003, 2004, 2004], x)))) for x in rows[1:]))
    text_body = [
        head(1, 'Summary', '1', 3), p(text(5)), p(text(4)),
        head(1, 'The year in figures', '2', 3),
        p(text(3)), head(2, 'Traffic', '2.1', 3),
        p(text(2), k.note('Port statistics are published by the authority in March; the figures for December are estimates.'), ' ', text(3)),
        caption('Table', 1, 'Containers handled, in thousands'),
        figures(('Terminal', '2024', '2025', '2026'), ('North quay', '212.4', '220.9', '241.7'), ('South quay', '148.0', '151.2', '176.3'),
                ('Inland depot', '61.5', '66.0', '80.1'), ('Total', '421.9', '438.1', '498.1')),
        p(text(5), before=240), head(2, 'Energy', '2.2', 4), p(text(4)), p(picture(chart, 2, 300, 150), keep_next=True, jc='center'),
        caption('Figure', 1, 'Energy use per container, by month'), p(text(6)),
        head(3, 'Lighting', '2.2.1', 5), p(text(4)), head(3, 'Cranes', '2.2.2', 5), p(text(3)),
        p(r('The old cranes use '), r('more than twice', i=True), r(' as much power per lift as the new ones. '), text(3)),
        head(1, 'People', '3', 5), p(text(5)), p(text(2), keep_next=True),
        *(p(t, style='ListParagraph', num=(2, 0)) for t in (
            'Drivers: 38 hired, 9 left within the year.', 'Planners: the team was brought together in one room, next to the gate, and now works in three shifts instead of two.',
            'Apprentices: six, of whom two are women.', 'Safety: 214 days without an accident, the longest period since records began.')),
        p(text(4)),
        head(2, 'Training', '3.1', 6), p(text(3), k.note('The course is described in the staff handbook, chapter 4.'), ' ', text(3)), p(text(5)),
        head(1, 'Projects', '4', 6), p(text(3)), head(2, 'Second gate', '4.1', 6), p(text(6)), p(text(4)),
        caption('Table', 2, 'State of the ten measures'),
        table([700, 5316, 3000],
              row(cell(700, p('No.')), cell(5316, p('Measure')), cell(3000, p('State')), header=True),
              *(row(cell(700, p(str(n))), cell(5316, p(a)), cell(3000, p(s))) for n, (a, s) in enumerate((
                  ('Appointment slots for lorries', 'Completed in March'), ('Covered inspection area with room for four lorries side by side', 'Under way'),
                  ('New lamps along the quay', 'Completed in June'), ('Second gate, with its own weighbridge and a separate lane for empty vehicles', 'Under way'),
                  ('Noise barrier on the eastern side', 'Dropped'), ('Shared planning screen', 'Completed in January'),
                  ('Rest room for drivers', 'Under way'), ('Training for supervisors', 'Completed'),
                  ('Spare pumps', 'Completed'), ('Monthly report to the council', 'Completed')), 1)),
              style='GridTable4-Accent1', look='04A0'),
        p(text(4), before=240), head(2, 'Inspection area', '4.2', 7), p(text(6)), p(text(5), k.note(
            'Drawings can be seen at the port office on weekdays between eight and two. A copy is sent on request; please allow a week, because the plans are large and have to be printed outside the house.')),
        head(1, 'Outlook', '5', 8), p(text(6)), p(text(6)), p(text(3)),
    ]
    entry = lambda depth, number, name, page, mark: p(
        r(f'{number}\t{name}'), r('\t'), field(f'PAGEREF {mark} \\h', str(page)), style=f'TOC{depth}',
        tabs=[('left', (440, 880, 1320)[depth - 1]), ('right', 9016, 'dot')])
    toc = ('<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \\o "1-3" \\h \\z \\u </w:instrText></w:r>'
           '<w:r><w:fldChar w:fldCharType="separate"/></w:r>')
    entries = [entry(*x) for x in index]
    entries[0] = entries[0].replace('</w:pPr>', '</w:pPr>' + toc, 1)
    body = [
        *(p() for _ in range(8)), p('Annual report 2026', style='Title', jc='center'),
        p('Terminals, traffic and people', style='Subtitle', jc='center'), *(p() for _ in range(10)),
        p('Meridian Harbour Services Ltd', jc='center'), p('Jeddah, December 2026', jc='center'), p(PAGE_BREAK),
        p('Contents', style='TOCHeading'), *entries, p('<w:r><w:fldChar w:fldCharType="end"/></w:r>'), p(PAGE_BREAK), *text_body,
    ]
    k.save(path, ''.join(body), section(margins=(1440, 1440, 1440, 1440), refs=top + bottom, title=True), lists=[HEADINGS, BULLETS])


def contract_arabic(path):
    k = Package(size=12, after=120, line=276, fonts='Arial')
    text = Text(4, ARABIC)
    say = lambda t, **o: p(ar(t), bidi=True, **{'jc': 'both', **o})
    bold = lambda t, **o: p(ar(t, b=True), bidi=True, **o)
    clause = lambda name: p(ar(name, b=True), bidi=True, style='ListParagraph', num=(1, 0), keep_next=True, before=200, after=80)
    item = lambda t: p(ar(t), bidi=True, style='ListParagraph', num=(1, 1), jc='both', after=80)
    names = ['التعريفات', 'موضوع العقد', 'مدة العقد', 'قيمة العقد وطريقة الدفع', 'التزامات الطرف الثاني', 'التزامات الطرف الأول', 'السرية', 'القوة القاهرة',
             'إنهاء العقد', 'القانون الواجب التطبيق', 'أحكام عامة']
    side = lambda a, c: row(cell(2600, bold(a, after=60, before=60), fill='E7E6E6'), cell(6426, say(c, after=60, before=60, jc=None)))
    body = [
        p(ar('عقد تقديم خدمات تقنية المعلومات', b=True, size=18), bidi=True, jc='center', after=80),
        p(ar('رقم العقد: 2026/114', size=11), bidi=True, jc='center', after=240),
        say('بعون الله تعالى تم الاتفاق في يوم الخميس الموافق 24/12/2026 في مدينة الرياض بين كل من:'),
        table([2600, 6426], side('الطرف الأول', 'شركة ميريديان للخدمات البحرية المحدودة (Meridian Harbour Services Ltd)'),
              side('السجل التجاري', '4030118552'), side('العنوان', 'جدة، طريق الميناء، مبنى 14، الرمز البريدي 23513'),
              side('الطرف الثاني', 'مؤسسة الأفق الرقمي لتقنية المعلومات (Digital Horizon Est.)'), side('السجل التجاري', '1010734401'),
              side('العنوان', 'الرياض، حي العليا، شارع الأمير محمد بن عبدالعزيز، مكتب رقم 27'), bidi=True, width=9026),
        say('وقد اتفق الطرفان وهما بكامل الأهلية المعتبرة شرعا ونظاما على ما يلي:', before=200),
    ]
    for name in names:
        body.append(clause(name))
        body += [item(text(1 + k2 % 2)) for k2 in range(3)]
    sign = lambda t: p(ar(t), bidi=True, after=60, before=60)
    body += [
        say('وتوثيقا لما تقدم وقع الطرفان على هذا العقد في التاريخ المذكور أعلاه.', before=240, keep_next=True),
        table([4513, 4513], row(cell(4513, bold('الطرف الأول', jc='center', after=60)), cell(4513, bold('الطرف الثاني', jc='center', after=60)), whole=True),
              row(cell(4513, sign('الاسم: عمر الفهد'), sign('الصفة: المدير التجاري'), sign('التوقيع: ........................'), sign('التاريخ:    /    /    ')),
                  cell(4513, sign('الاسم: سارة القحطاني'), sign('الصفة: المدير العام'), sign('التوقيع: ........................'), sign('التاريخ:    /    /    ')), whole=True),
              bidi=True, borders=NO_LINES),
    ]
    bottom = k.band('footer', p(ar('صفحة '), field('PAGE', '1', rtl=True), ar(' من '), field('NUMPAGES', '4', rtl=True), style='Footer', bidi=True, jc='center'))
    k.save(path, ''.join(body), section(refs=bottom, bidi=True), lists=[CLAUSES], fonts=dict(minor='Arial', major='Arial'))


def agreement(path):
    k = Package(size=11, after=100, line=252, fonts='Times New Roman')
    english, arabic = Text(5, CLAUSES_EN), Text(5, ARABIC)
    names = [('Definitions', 'التعريفات'), ('Services', 'الخدمات'), ('Price and payment', 'السعر والدفع'), ('Term', 'المدة'), ('Delay', 'التأخير'),
             ('Confidentiality', 'السرية'), ('Liability', 'المسؤولية'), ('Notices', 'الإشعارات'), ('Governing law', 'القانون الواجب التطبيق'), ('Copies', 'النسخ')]
    pair = lambda left, right, **o: row(cell(4508, *left), cell(4508, *right), **o)
    rows = [pair([p(r('SERVICES AGREEMENT', b=True, size=14), jc='center')], [p(ar('اتفاقية خدمات', b=True, size=14), bidi=True, jc='center')], header=True)]
    for n, (en, arb) in enumerate(names, 1):
        rows.append(pair([p(r(f'{n}. {en}', b=True), keep_next=True)], [p(ar(f'{n}. {arb}', b=True), bidi=True, keep_next=True)]))
        rows.append(pair([p(english(1 + (n + m) % 2), jc='both') for m in range(3)], [p(ar(arabic(1 + (n + m) % 2)), bidi=True, jc='both') for m in range(3)]))
    body = [
        table([4508, 4508], *rows), p(),
        table([4508, 4508], pair([p('For the Client: ______________________'), p('Name: Omar Al-Fahad')], [p(ar('عن العميل: ______________________'), bidi=True), p(ar('الاسم: عمر الفهد'), bidi=True)], whole=True),
              pair([p('For the Supplier: ____________________'), p('Name: Sara Al-Qahtani')], [p(ar('عن المورد: ______________________'), bidi=True), p(ar('الاسم: سارة القحطاني'), bidi=True)], whole=True), borders=NO_LINES),
    ]
    bottom = k.band('footer', p('Page ', field('PAGE', '1'), ' / ', ar('صفحة '), field('PAGE', '1'), style='Footer', jc='center'))
    k.save(path, ''.join(body), section(refs=bottom), fonts=dict(minor='Times New Roman', major='Times New Roman'))


def invoice(path):
    k = Package(size=10, after=0, line=240)
    logo = k.add_picture(80, 80, (112, 173, 71))
    items = [('Unloading of containers, 40 ft', 24, 310.00), ('Inspection with customs, including two days of storage in the bonded hall', 6, 485.50),
             ('Storage, covered, per pallet and week', 312, 11.25), ('Transport Jeddah – Riyadh, full lorry', 9, 2950.00),
             ('Transport Riyadh – Buraydah, part load', 4, 1120.00), ('Repacking on site: new film, corner boards and labels in two languages', 85, 7.40),
             ('Weekend surcharge', 2, 640.00), ('Documents and seals', 24, 15.00)]
    money = lambda v: f'{v:,.2f}'
    widths = [540, 4680, 900, 1440, 1440]
    pad = dict(before=60, after=60)
    lines = [row(*(cell(w, p(r(t, b=True, color='FFFFFF'), jc=j, **pad), fill='2F5496') for w, t, j in zip(widths, ('#', 'Description', 'Quantity', 'Unit price', 'Amount'), (None, None, 'right', 'right', 'right'))), header=True)]
    total = 0
    for n, (what, count, price) in enumerate(items, 1):
        total += count * price
        lines.append(row(*(cell(w, p(t, jc=j, **pad), fill='F2F2F2' if n % 2 == 0 else None) for w, t, j in zip(
            widths, (str(n), what, str(count), money(price), money(count * price)), ('center', None, 'right', 'right', 'right')))))
    for name, value, strong in (('Subtotal', total, False), ('VAT 15%', total * .15, False), ('Total due (SAR)', total * 1.15, True)):
        lines.append(row(cell(6120, p(), span=3, borders='<w:left w:val="nil"/><w:bottom w:val="nil"/>'), cell(1440, p(r(name, b=strong), jc='right', **pad), fill='D9E2F3' if strong else None),
                         cell(1440, p(r(money(value), b=strong), jc='right', **pad), fill='D9E2F3' if strong else None)))
    who = lambda *t: [p(r(x, b=n == 0), after=20) for n, x in enumerate(t)]
    body = [
        table([4500, 4500], row(cell(4500, p(picture(logo, 1, 54, 54))), cell(4500, p(r('INVOICE', size=26, color='2F5496'), jc='right'), p('No. 2026-1187', jc='right'),
                                                                               p('24 December 2026', jc='right'))), style='TableNormal', look='0000'),
        p(after=240),
        table([4500, 4500], row(cell(4500, *who('Bill to', 'Nordic Paper AB', 'Ms Hanna Lindqvist', 'Storgatan 48', '852 30 Sundsvall, Sweden')),
                                cell(4500, *who('Ship to', 'Riyadh Print House', 'Second Industrial City, Street 124', '14334 Riyadh', 'Saudi Arabia'))), style='TableNormal', look='0000'),
        p(after=240),
        table([2250] * 4, row(*(cell(2250, p(r(t, b=True), jc='center', **pad), fill='D9E2F3') for t in ('Order', 'Sales person', 'Shipped by', 'Terms'))),
              row(*(cell(2250, p(t, jc='center', **pad)) for t in ('PO 77310', 'O. Al-Fahad', 'Road', '30 days net')))),
        p(after=200), table(widths, *lines), p(after=240),
        p(r('Payment. ', b=True), 'Please pay within thirty days to account SA03 8000 0000 6080 1016 7519 and state the number of the invoice. '
          'After that date we charge interest of one percent per month on the amount that is still open.', after=120, line=264),
        p(r('Questions? ', b=True), 'Call +966 12 555 0100 or write to accounts@meridian-harbour.example. Thank you for your business!', line=264),
    ]
    k.save(path, ''.join(body), section(LETTER, margins=(1080, 1620, 1080, 1620)))


def minutes(path):
    k = Package()
    text = Text(7, ENGLISH)
    point = lambda depth, t, **o: p(t, style='ListParagraph', num=(1, depth), **o)
    dot = lambda depth, t: p(t, style='ListParagraph', num=(2, depth))
    meta = lambda a, c: row(cell(1700, p(r(a, b=True), after=40, before=40), fill='E7E6E6'), cell(7316, p(c, after=40, before=40)))
    actions = [('Send the revised budget to all members and ask for written comments', 'L. Haddad', '8 January'),
               ('Get three offers for the noise barrier; one of them from a local firm', 'O. Al-Fahad', '15 January'), ('Book the hall for the public meeting', 'S. Al-Qahtani', '10 January'),
               ('Check with the insurer whether the temporary fence is enough while the second gate is being built, and report by e-mail', 'M. Tazi', '12 January'),
               ('Write to the bus company', 'L. Haddad', 'done')]
    body = [
        p('Minutes of the project committee', style='Heading1'),
        table([1700, 7316], meta('Date', 'Thursday, 24 December 2026, 9:30 AM to 12:15 PM'), meta('Place', 'Port office, room 2.14, and by video'),
              meta('Present', 'Layla Haddad (chair), Omar Al-Fahad, Sara Al-Qahtani, Mehdi Tazi, Ingrid Solberg, Tomás Ferreira, Yusuf Demir, Anna Kowalska (minutes)'),
              meta('Excused', 'Peter Novak')),
        p('Agenda', style='Heading2', before=240),
        point(0, 'Minutes of the last meeting'), point(0, 'Second gate'), point(1, 'Progress'), point(1, 'Costs'), point(2, 'Ground works'), point(2, 'Electrical works'),
        point(1, 'Open questions'), point(0, 'Noise'), point(0, 'Any other business'),
        p('1. Minutes of the last meeting', style='Heading2', before=240), p('The minutes of 26 November were approved without changes.'),
        p('2. Second gate', style='Heading2'), p(text(4)), dot(0, text(1)), dot(0, text(2)), dot(1, text(1)), dot(1, text(2)), dot(2, text(1)), dot(2, text(1)), dot(0, text(1)),
        p(text(3), before=160), p(r('Decision: ', b=True), 'the committee approves the revised plan with six votes in favour and one abstention.', borders=''.join(
            line_border(s, 8, 4, '2F5496') for s in ('top', 'left', 'bottom', 'right')), shade='DEEAF6'),
        p('3. Noise', style='Heading2'), p(text(4)), dot(0, text(1)), dot(0, text(1)), dot(1, text(2)), dot(0, text(1)), p(text(4), before=160),
        p('4. Any other business', style='Heading2'), p(text(2)), p('Actions', style='Heading2'),
        table([500, 5216, 1700, 1600],
              row(*(cell(w, p(r(t, b=True), after=60, before=60), fill='D9E2F3') for w, t in zip((500, 5216, 1700, 1600), ('No.', 'What', 'Who', 'By when'))), header=True, whole=True),
              *(row(*(cell(w, p(t, after=60, before=60)) for w, t in zip((500, 5216, 1700, 1600), (str(n), *x))), whole=True) for n, x in enumerate(actions, 1))),
        p('Next meeting: Thursday, 28 January 2027, 9:30 AM, same place.', before=240),
    ]
    k.save(path, ''.join(body), section(), lists=[NUMBERS, BULLETS])


def newsletter(path):
    k = Package(size=10.5, after=120, line=252)
    text = Text(8, ENGLISH)
    photo, small = k.add_picture(200, 150, (237, 125, 49)), k.add_picture(120, 160, (165, 165, 165))
    banner = [
        p(r('The Quayside', size=40, color='2F5496', font='Cambria'), jc='center', after=0, line=240),
        p(r('News for neighbours, staff and friends of the port\tWinter 2026\tNo. 41', size=9.5), tabs=[('center', 5000), ('right', 10082)], after=200,
          borders=line_border('top', 8, 4, '2F5496') + line_border('bottom', 8, 4, '2F5496')),
    ]
    head = lambda t: p(t, style='Heading2', before=160, after=60)
    first = text(5)
    body = [
        *banner, p(section=section(margins=(1080, 912, 1080, 912), kind='continuous'), after=0, line=20, rule='exact'),
        head('A second gate at last'), drop_cap(first[0], pitch=269), p(first[1:], jc='both'), p(text(5), jc='both'),
        p(floating_picture(photo, 3, 120, 90, ('column', 'right'), ('paragraph', 0)), text(6), jc='both'), p(text(4), jc='both'),
        head('Six questions for the harbour master'), p(text(5), jc='both'),
        p(text_box(4, 150, 120, ('column', 'left'), ('paragraph', 20),
                   p(r('Did you know?', b=True, color='2F5496'), after=60) + p(r('The oldest crane was built in 1911 and still turns, by hand, every first Sunday of the month. Children may help.', size=9.5), after=0)),
          text(7), jc='both'),
        p(text(6), jc='both'), head('In the workshop'), p(text(4), jc='both'), p(floating_picture(small, 5, 84, 112, ('column', 60), ('paragraph', 30)), text(9), jc='both'),
        p(text(5), jc='both'), head('Dates'), *(p(r(d, b=True), f'\t{t}', tabs=[('left', 1100)], left=1100, hanging=1100, after=60) for d, t in (
            ('9 January', 'Guided walk along the quay, 10:00 AM, meeting point at the clock'), ('17 January', 'Evening for new neighbours'),
            ('28 January', 'Public meeting on the noise survey, with time for questions'), ('5 February', 'Open day in the training centre'))),
        head('Letters'), p(text(6), jc='both'), p(text(5), jc='both'),
    ]
    k.save(path, ''.join(body), section(margins=(1080, 912, 1080, 912), kind='continuous', columns=2, gap=482, rule=True))


def thesis(path):
    body_style = _paragraph_style('BodyText', 'Body Text', '<w:spacing w:after="0" w:line="360" w:lineRule="auto"/><w:ind w:firstLine="567"/><w:jc w:val="both"/>')
    k = Package(size=12, after=0, line=360, fonts='Times New Roman', numbered_headings=True, more=body_style)
    text = Text(9, SCHOLARLY)
    para = lambda *x: p(*x, style='BodyText')
    head = lambda d, t, mark=None: p(bookmark(40 + d, mark, r(t)) if mark else t, style=f'Heading{d}', before=360 if d == 1 else 240, after=120)
    quote = lambda t: p(r(t, size=11), left=567, right=567, before=120, after=120, line=240, jc='both')
    notes = iter(['Town Archive, Accounts, vol. 12, fol. 31r–44v.', 'The older view is summarised in the standard handbooks; for a criticism see the literature named in chapter 1, note 17.',
                  'Town Archive, Council Minutes, 1489–1493, entries for the weeks after Easter. The clerk changed in the summer of 1490, and with him the spelling of almost every proper name, so that the same person can appear in three different forms on one page.',
                  'Ibid., fol. 88v.', 'Chapter House, Letters, no. 7, 12 and 29.', 'The sum corresponds to about nine weeks of a mason’s wages.',
                  'On the dating of the undated letters see the appendix, table A.3.', 'Compare the ordinances of the two neighbouring towns, which were copied almost word for word.',
                  'Town Archive, Register of Debts, no. 211–303.', 'Ibid., no. 240, 251, 266 and 270 concern the same family.', 'The exceptions are discussed in section 2.4.',
                  'This was already suspected by the editor of the first volume, who, however, did not have access to the letters.'])
    note = lambda: k.note(next(notes))
    ref = lambda name, shown: field(f'REF {name} \\r \\h', shown)
    body = [
        head(1, 'The river trade and its records'), para(text(6), note(), ' ', text(3)), para(text(5)), para(text(4), note(), ' ', text(4)),
        head(2, 'The council and its officers', '_Ref501'), para(text(5), note(), ' ', text(2)), para(text(7)),
        quote('And whoever is found to have used a false measure for the second time shall lose the goods and the boat, and shall not come to the market for a year and a day, be he burgher or stranger, and nobody shall lodge him or eat with him.'),
        para(text(4), note(), ' ', text(5)), para('As section ', ref('_Ref502', '1.3'), ' will show, the rule was seldom applied. ', text(5)),
        head(2, 'Letters as a source'), para(text(8), note()), para(text(3), note(), ' ', text(5)), para(text(6)),
        head(3, 'Language'), para(text(5)), para(text(4), note(), ' ', text(3)),
        head(3, 'Dating'), para(text(6)), para(text(5), note()),
        head(2, 'Credit and trust', '_Ref502'), para(text(7), note(), ' ', text(3)), para(text(4)), para(text(8), note(), ' ', text(2)),
        quote('I have sent you by the boat of Peter two barrels and ask you to give him nothing before you have opened both.'),
        para('Compare section ', ref('_Ref501', '1.1'), '. ', text(6), note()), para(text(9)),
        head(2, 'Conclusion'), para(text(6)), para(text(7), note(), ' ', text(4)), para(text(5)),
    ]
    bottom = k.band('footer', p(field('PAGE', '1'), style='Footer', jc='center'))
    k.save(path, ''.join(body), section(margins=(1418, 1418, 1418, 1985), refs=bottom, start=23), lists=[HEADINGS], fonts=dict(minor='Times New Roman', major='Times New Roman'))


def _paragraph_style(name, title, ppr):
    return f'<w:style w:type="paragraph" w:styleId="{name}"><w:name w:val="{title}"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr>{ppr}</w:pPr></w:style>'


def form(path):
    k = Package(size=11, after=120, line=259)
    fill_in = lambda label, stop=9026, leader='underscore': p(f'{label} \t', tabs=[('right', stop, leader)])
    two = lambda a, c: p(f'{a} \t {c} \t', tabs=[('left', 4800, 'underscore'), ('right', 9026, 'underscore')])
    box = lambda on, t: check_box(on) + r(f' {t}')
    body = [
        p('Registration for the open day', style='Title', after=120), p('Please fill in both pages in block letters and send them to the port office by 29 January 2027. One form per family is enough.'),
        p('1. Your details', style='Heading2', before=240, after=120), fill_in('Name'), fill_in('Address'), two('Postcode', 'Town'), two('Telephone', 'E-mail'),
        p('2. What would you like to see?', style='Heading2', before=240, after=120),
        p(box(True, 'The new gate'), '\t', box(False, 'The training centre'), '\t', box(False, 'The old crane'), tabs=[('left', 3000), ('left', 6000)]),
        p(box(False, 'The workshop'), '\t', box(True, 'A tug boat'), '\t', box(False, 'The control room'), tabs=[('left', 3000), ('left', 6000)]),
        p('3. Who is coming?', style='Heading2', before=240, after=120),
        table([3400, 1200, 2226, 2200], row(*(cell(w, p(r(t, b=True), after=0), fill='E7E6E6') for w, t in zip((3400, 1200, 2226, 2200), ('Name', 'Age', 'Shoe size', 'Remarks')))),
              *(row(*(cell(w, p(after=0)) for w in (3400, 1200, 2226, 2200)), height=480) for _ in range(5))),
        p('4. Costs', style='Heading2', before=240, after=120), p('Entry\tfree', tabs=[('right', 9026, 'dot')]), p('Lunch in the canteen, per adult\tSAR 25.00', tabs=[('right', 9026, 'dot')]),
        p('Lunch in the canteen, per child under twelve\tSAR 10.00', tabs=[('right', 9026, 'dot')]), p('Trip on the tug boat (places are limited and are given out in the order in which the forms arrive)\tSAR 15.00', tabs=[('right', 9026, 'dot')], right=1400),
        p('5. Consent', style='Heading2', before=240, after=120),
        p(box(False, 'I agree that photographs taken on the day may be used in the newsletter of the port. I can take this back at any time by a short message to the port office.'), left=425, hanging=425),
        p(box(False, 'I have read the safety rules. Children under fourteen stay with an adult on the quay, closed shoes are worn everywhere, and the yellow lines are not crossed.'), left=425, hanging=425),
        p(before=600), p('\t\t\t', tabs=[('left', 3400, 'underscore'), ('left', 5600), ('right', 9026, 'underscore')], after=0),
        p('Place and date\t\tSignature', tabs=[('left', 3400), ('left', 5600)]),
    ]
    k.save(path, ''.join(body), section())


def price_list(path):
    k = Package(size=10, after=0, line=240)
    draw = random.Random(11)
    things = ['Bolt M8 × 40, stainless', 'Bolt M10 × 60, stainless', 'Washer 10.5 mm', 'Shackle, bow type, 3.25 t', 'Wire rope, 12 mm, per metre', 'Rope thimble 12 mm', 'Turnbuckle, hook and eye, M16',
              'Fender, cylindrical, 300 × 600 mm, black, with chain', 'Mooring line, polyester, 32 mm, per metre', 'Safety vest, yellow, sizes S to XXL', 'Helmet with chin strap', 'Gloves, leather, reinforced palm (pack of twelve pairs)',
              'Lamp, LED, 200 W, for masts up to twelve metres, with bracket and three metres of cable', 'Paint, marine grade, grey, 5 l', 'Brush, 75 mm', 'Grease, lithium, 400 g cartridge']
    widths = [1100, 4826, 900, 1000, 1200]
    pad = dict(before=40, after=40)
    rows = [row(*(cell(w, p(r(t, b=True), jc=j, **pad), fill='D9E2F3') for w, t, j in zip(widths, ('Article', 'Description', 'Unit', 'Stock', 'Price'), (None, None, 'center', 'right', 'right'))), header=True, whole=True)]
    for group in range(9):
        rows.append(row(cell(sum(widths), p(r(f'Group {group + 1}: {("Fasteners", "Lifting", "Mooring", "Safety", "Light", "Paint", "Tools", "Spare parts", "Second hand")[group]}', b=True), keep_next=True, **pad), span=5, fill='F2F2F2')))
        for n in range(draw.randint(17, 24)):
            rows.append(row(*(cell(w, p(t, jc=j, **pad)) for w, t, j in zip(widths, (f'{group + 1}{n + 1:02}-{draw.randint(100, 999)}', draw.choice(things), draw.choice(('pc', 'm', 'pack', 'set')),
                                                                                   str(draw.randint(0, 900)), f'{draw.randint(80, 99999) / 100:,.2f}'), (None, None, 'center', 'right', 'right'))), whole=True))
    top = k.band('header', p('Price list 2027\t\tValid from 1 January', style='Header'))
    bottom = k.band('footer', p('Prices in SAR without VAT\t\t', field('PAGE', '1'), '/', field('NUMPAGES', '5'), style='Footer'))
    k.save(path, p('Ship chandler’s price list', style='Heading1', after=120) + p('All prices are per unit. For more than one hundred pieces of an article ask for an offer.', after=160)
           + table(widths, *rows) + p(), section(refs=top + bottom))


def certificate(path):
    k = Package(size=12, after=120, line=259)
    seal = k.add_picture(90, 90, (255, 192, 0))
    edge = ''.join(line_border(s, 24, 24, '2F5496', 'thinThickSmallGap') for s in ('top', 'left', 'bottom', 'right'))
    face = dict(font='Georgia')
    body = [
        p(picture(seal, 1, 60, 60), jc='center'), p(r('Certificate of Completion', size=36, color='2F5496', **face), jc='center', after=240, line=240),
        p(r('This is to certify that', size=14, i=True, **face), jc='center'), p(r('Layla Haddad', size=30, **face), jc='center', before=120, after=120, borders=line_border('bottom', 6, 4, 'A5A5A5'), left=2400, right=2400),
        p(r('has taken part in the course “Leading a Terminal Safely” from 7 to 18 December 2026, forty lessons of forty-five minutes each, and has passed the final examination with distinction.', size=14, **face), jc='center', left=1000, right=1000, after=480),
        table([5200, 3000, 5200], row(cell(5200, p('_' * 30, jc='center', after=0), p(r('Omar Al-Fahad', b=True), jc='center', after=0), p('Commercial Director', jc='center')), cell(3000, p()),
                                      cell(5200, p('_' * 30, jc='center', after=0), p(r('Ingrid Solberg', b=True), jc='center', after=0), p('Head of the Training Centre', jc='center'))), style='TableNormal', look='0000', jc='center'),
    ]
    k.save(path, ''.join(body), section(landscape=True, margins=(1440, 1440, 1440, 1440), borders=edge, valign='center'))


DOCUMENTS = dict(cv=cv, letter=letter, report=report, contract_arabic=contract_arabic, agreement=agreement, invoice=invoice, minutes=minutes,
                 newsletter=newsletter, thesis=thesis, form=form, price_list=price_list, certificate=certificate)

if __name__ == '__main__':
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else sys.exit(__doc__))
    folder.mkdir(parents=True, exist_ok=True)
    for name, make in DOCUMENTS.items():
        make(folder / f'{name.replace("_", "-")}.docx')
        print(name)
