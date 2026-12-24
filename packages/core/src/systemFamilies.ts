/**
 * Issue #907 — the families a computer writes in where no font of the editor
 * has the letters: those that come with Windows, macOS and most Linux systems.
 * Of each row the first one the computer has is taken.
 */
const ROWS: readonly (readonly [RegExp, string])[] = [
    [
        /[\p{sc=Hiragana}\p{sc=Katakana}]/u,
        'Yu Gothic, Meiryo, MS Gothic, Hiragino Sans, Noto Sans CJK JP, Noto Sans JP',
    ],
    [
        /[\p{sc=Han}\p{sc=Bopomofo}]/u,
        'Microsoft YaHei, PingFang SC, Noto Sans CJK SC, Noto Sans SC, SimSun, ' +
            'Microsoft JhengHei, PingFang TC, Noto Sans CJK TC, Yu Gothic, Noto Sans CJK JP',
    ],
    [/\p{sc=Hangul}/u, 'Malgun Gothic, Apple SD Gothic Neo, Noto Sans CJK KR, Noto Sans KR'],
    [/\p{sc=Thai}/u, 'Leelawadee UI, Thonburi, Noto Sans Thai, Tahoma'],
    [/\p{sc=Lao}/u, 'Leelawadee UI, Lao MN, Noto Sans Lao'],
    [/\p{sc=Khmer}/u, 'Leelawadee UI, Khmer MN, Noto Sans Khmer'],
    [/\p{sc=Devanagari}/u, 'Nirmala UI, Kohinoor Devanagari, Noto Sans Devanagari'],
    [/\p{sc=Bengali}/u, 'Nirmala UI, Kohinoor Bangla, Noto Sans Bengali'],
    [/\p{sc=Tamil}/u, 'Nirmala UI, Tamil MN, Noto Sans Tamil'],
    [/\p{sc=Telugu}/u, 'Nirmala UI, Kohinoor Telugu, Noto Sans Telugu'],
    [/\p{sc=Malayalam}/u, 'Nirmala UI, Malayalam MN, Noto Sans Malayalam'],
    [/\p{sc=Kannada}/u, 'Nirmala UI, Kannada MN, Noto Sans Kannada'],
    [/\p{sc=Gujarati}/u, 'Nirmala UI, Kohinoor Gujarati, Noto Sans Gujarati'],
    [/\p{sc=Gurmukhi}/u, 'Nirmala UI, Gurmukhi MN, Noto Sans Gurmukhi'],
    [/\p{sc=Sinhala}/u, 'Nirmala UI, Sinhala MN, Noto Sans Sinhala'],
    [/\p{sc=Myanmar}/u, 'Myanmar Text, Myanmar MN, Noto Sans Myanmar'],
    [/\p{sc=Tibetan}/u, 'Microsoft Himalaya, Kailasa, Noto Serif Tibetan'],
    [/\p{sc=Ethiopic}/u, 'Ebrima, Nyala, Kefa, Noto Sans Ethiopic'],
    [/\p{sc=Armenian}/u, 'Segoe UI, Sylfaen, Mshtakan, Noto Sans Armenian'],
    [/\p{sc=Georgian}/u, 'Segoe UI, Sylfaen, Helvetica Neue, Noto Sans Georgian'],
    [/\p{sc=Hebrew}/u, 'Segoe UI, Arial Hebrew, Noto Sans Hebrew'],
];

/** The rows for these characters. */
export const systemFamilies = (chars: string): string[][] =>
    ROWS.filter(([script]) => script.test(chars)).map(([, names]) => names.split(', '));
