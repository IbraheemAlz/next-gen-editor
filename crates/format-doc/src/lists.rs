//! Lists ([MS-DOC] 2.9.201 `PlfLst`, 2.9.200 `PlfLfo`) as the engine's
//! numbering definitions: a list (`LSTF`, 2.9.147) with its levels (`LVL`,
//! 2.9.149) is what a `.docx` calls an `<w:abstractNum>`, a list override
//! (`LFO`, 2.9.131), which is what a paragraph names, a `<w:num>` over it.
//! Counting, restarts and the markers are the engine's
//! (`engine::list_count`), as for a `.docx`.

use std::collections::HashMap;

use engine::SpanStyle;
use engine::numbering::{
    AbstractNum, LvlAlign, LvlDef, LvlOverride, LvlSuffix, NumFmt, NumInstance,
    NumberingDefinitions,
};
use engine::text_input::is_xml_char;

use crate::ffn::FontTable;
use crate::fib::{Fib, pair};
use crate::le::{u16_at, u32_at};
use crate::nfc;
use crate::plc::{Damaged, counted_units};
use crate::props::{CharProps, ParaProps};
use crate::sprm::prls;

/// The size of an `LSTF`, of an `LVLF` (2.9.150) and of an `LFO`.
const CB_LSTF: usize = 28;
const CB_LVLF: usize = 28;
const CB_LFO: usize = 16;
/// The levels of a list that is not a simple one.
const LEVELS: usize = 9;
/// The largest first number (`LVLF.iStartAt`).
const MAX_START: i32 = 0x7FFF;

/// The bytes of a structure being read: each step gives what it read and the
/// rest, or `None` past the end.
fn at(b: &[u8], from: usize) -> Option<&[u8]> {
    b.get(from..)
}

/// The list definitions of the document. The second value is `true` when a
/// table is damaged: what could be read of it is used.
pub(crate) fn read(table: &[u8], fib: &Fib, fonts: &FontTable) -> (NumberingDefinitions, bool) {
    let mut defs = NumberingDefinitions::default();
    let damaged = lists(table, fib, fonts, &mut defs)
        .and_then(|ids| overrides(table, fib, fonts, &ids, &mut defs))
        .is_err();
    (defs, damaged)
}

/// Read `PlfLst` and the levels behind it; answers with each list's `lsid`,
/// which is what an override names it by.
fn lists(
    table: &[u8],
    fib: &Fib,
    fonts: &FontTable,
    defs: &mut NumberingDefinitions,
) -> Result<Vec<i32>, Damaged> {
    let (fc, lcb) = fib.pair(pair::PLF_LST);
    if lcb == 0 {
        return Ok(Vec::new());
    }
    let b = at(table, fc as usize).ok_or(Damaged)?;
    let count = usize::from(u16_at(b, 0).ok_or(Damaged)?);
    let heads = b.get(2..2 + count * CB_LSTF).ok_or(Damaged)?;
    /* The levels of all lists follow, which `lcbPlfLst` does not count. */
    let mut rest = &b[2 + count * CB_LSTF..];
    let mut ids = Vec::new();
    for (i, lstf) in heads.chunks_exact(CB_LSTF).enumerate() {
        ids.push(u32_at(lstf, 0).unwrap_or(0) as i32);
        let simple = lstf[26] & 1 != 0;
        let mut levels = Vec::new();
        for ilvl in 0..if simple { 1 } else { LEVELS } {
            let (level, behind) = level(rest, ilvl as u8, fonts).ok_or(Damaged)?;
            levels.push(level);
            rest = behind;
        }
        let id = i as u32;
        defs.abstract_nums.insert(id, AbstractNum::new(id, levels));
    }
    Ok(ids)
}

/// Read `PlfLfo`: the overrides, then what each changes.
fn overrides(
    table: &[u8],
    fib: &Fib,
    fonts: &FontTable,
    ids: &[i32],
    defs: &mut NumberingDefinitions,
) -> Result<(), Damaged> {
    let (fc, lcb) = fib.pair(pair::PLF_LFO);
    if lcb == 0 {
        return Ok(());
    }
    let b = crate::le::slice(table, fc, lcb).ok_or(Damaged)?;
    let count = u32_at(b, 0).ok_or(Damaged)? as usize;
    let size = count.checked_mul(CB_LFO).ok_or(Damaged)?;
    let heads = b
        .get(4..size.checked_add(4).ok_or(Damaged)?)
        .ok_or(Damaged)?;
    let mut rest = &b[4 + size..];
    let mut whole = true;
    /* The place of each list; the first of a number twice given counts. */
    let mut places = HashMap::new();
    for (place, id) in ids.iter().enumerate() {
        places.entry(*id).or_insert(place as u32);
    }
    for (i, lfo) in heads.chunks_exact(CB_LFO).enumerate() {
        /* What a list changes begins with a position to ignore. */
        let mut changes = Vec::new();
        whole = whole && {
            let read = at(rest, 4).and_then(|r| changed_levels(r, lfo[12], fonts, &mut changes));
            rest = read.unwrap_or_default();
            read.is_some()
        };
        let lsid = u32_at(lfo, 0).unwrap_or(0) as i32;
        /* One that names no list of the document is no list. */
        if let Some(&abstract_num_id) = places.get(&lsid) {
            let num_id = i as u32 + 1;
            let num = NumInstance {
                num_id,
                abstract_num_id,
                overrides: changes,
            };
            defs.num_instances.insert(num_id, num);
        }
    }
    if whole { Ok(()) } else { Err(Damaged) }
}

/// The `count` `LFOLVL`s (2.9.133) at the start of `b`: another first number
/// for a level, or another level altogether.
fn changed_levels<'b>(
    mut b: &'b [u8],
    count: u8,
    fonts: &FontTable,
    changes: &mut Vec<LvlOverride>,
) -> Option<&'b [u8]> {
    for _ in 0..usize::from(count).min(LEVELS) {
        let (start, flags) = (u32_at(b, 0)? as i32, u32_at(b, 4)?);
        b = at(b, 8)?;
        let ilvl = (flags & 0xF) as u8;
        let (restarts, replaced) = (flags & 0x10 != 0, flags & 0x20 != 0);
        let lvl = match replaced {
            true => {
                let (lvl, behind) = level(b, ilvl, fonts)?;
                b = behind;
                Some(lvl)
            }
            false => None,
        };
        /* The number a replaced level starts at is its own. */
        let start = lvl.as_ref().map_or(start, |l| l.start);
        if usize::from(ilvl) < LEVELS && !changes.iter().any(|c| c.ilvl == ilvl) {
            changes.push(LvlOverride {
                ilvl,
                start_override: restarts.then_some(start.clamp(0, MAX_START)),
                lvl,
                lvl_from: None,
            });
        }
    }
    engine::sort::by_key(changes, |c| c.ilvl);
    Some(b)
}

/// The `LVL` at the start of `b` as level `ilvl`, and what follows it.
fn level<'b>(b: &'b [u8], ilvl: u8, fonts: &FontTable) -> Option<(LvlDef, &'b [u8])> {
    let lvlf = b.get(..CB_LVLF)?;
    let (cb_chpx, cb_papx) = (usize::from(lvlf[24]), usize::from(lvlf[25]));
    let papx = b.get(CB_LVLF..CB_LVLF + cb_papx)?;
    let chpx = b.get(CB_LVLF + cb_papx..CB_LVLF + cb_papx + cb_chpx)?;
    let (units, end) = counted_units(b, CB_LVLF + cb_papx + cb_chpx)?;

    let mut para = ParaProps::default();
    prls(papx).for_each(|p| para.apply(&p));
    let mut marker = CharProps::default();
    prls(chpx).for_each(|p| marker.apply(&p));
    let flags = lvlf[5];
    let plain = SpanStyle::default();
    let look = marker.resolve(&plain, &plain, fonts);
    let level = LvlDef {
        ilvl,
        start: (u32_at(lvlf, 0)? as i32).clamp(0, MAX_START),
        num_fmt: NumFmt::from_token(nfc::token(lvlf[4])),
        lvl_text: text(&units, &lvlf[6..15]),
        /* `ilvlRestartLim`: the first level whose items do not restart this
        one, counted from 0, so the last one that does counted from 1. */
        lvl_restart: (flags & 0x08 != 0).then_some(lvlf[26].min(ilvl)),
        is_legal: flags & 0x04 != 0,
        indent: para.props.indent,
        marker_font: marker.font().and_then(|f| fonts.name(f)).map(str::to_owned),
        /* `ixchFollow` and `jc`. */
        suffix: match lvlf[15] {
            1 => LvlSuffix::Space,
            2 => LvlSuffix::Nothing,
            _ => LvlSuffix::Tab,
        },
        align: match flags & 0x03 {
            1 => LvlAlign::Center,
            2 => LvlAlign::End,
            _ => LvlAlign::Start,
        },
        tab_stops: para.own_tab_stops(),
        marker_style: (look != plain).then(|| Box::new(look)),
        style: None,
    };
    Some((level, b.get(end..)?))
}

/// The marker's text: `places` are the positions, counted from 1, at which a
/// level's number stands instead of a character.
fn text(units: &[u16], places: &[u8]) -> String {
    let mut out = Vec::with_capacity(units.len());
    for (i, &unit) in units.iter().enumerate() {
        let quoted = usize::from(unit) < LEVELS && places.iter().any(|&p| usize::from(p) == i + 1);
        if quoted {
            out.extend([u16::from(b'%'), u16::from(b'1') + unit]);
        } else {
            out.push(unit);
        }
    }
    char::decode_utf16(out)
        .filter_map(Result::ok)
        .filter(|&c| c >= ' ' && is_xml_char(c) && c != '\u{FFFC}')
        .collect()
}
