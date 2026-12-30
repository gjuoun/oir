#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::comparison_chain,
    clippy::if_same_then_else,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::manual_midpoint,
    clippy::many_single_char_names,
    clippy::match_same_arms,
    clippy::never_loop,
    clippy::question_mark,
    clippy::similar_names,
    clippy::struct_field_names,
    clippy::too_many_arguments,
    clippy::trivially_copy_pass_by_ref
)]

//! JPEG marker segment parsing (DHT, DQT, SOF0/1, SOS).

use super::image_jpeg_bits::Huff;

pub(crate) struct Comp {
    pub(crate) id: u8,
    pub(crate) h: u32,
    pub(crate) v: u32,
    pub(crate) tq: usize,
    pub(crate) stride: usize,
    pub(crate) plane: Vec<u8>,
}

pub(crate) struct ScanComp {
    pub(crate) idx: usize,
    pub(crate) dc: usize,
    pub(crate) ac: usize,
}

pub(crate) fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

pub(crate) fn segment<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = usize::from(be16(data.get(*pos..*pos + 2)?));
    if len < 2 {
        return None;
    }
    let body = data.get(*pos + 2..*pos + len)?;
    *pos += len;
    Some(body)
}

pub(crate) fn parse_dht(
    body: &[u8],
    dc: &mut [Option<Huff>; 4],
    ac: &mut [Option<Huff>; 4],
) -> Option<()> {
    let mut o = 0usize;
    while o < body.len() {
        let tcth = *body.get(o)?;
        let bits = body.get(o + 1..o + 17)?;
        let sum: usize = bits.iter().map(|&b| usize::from(b)).sum();
        let symbols = body.get(o + 17..o + 17 + sum)?;
        let h = Huff::new(bits, symbols)?;
        let id = usize::from(tcth & 15);
        if tcth >> 4 == 0 {
            *dc.get_mut(id)? = Some(h);
        } else {
            *ac.get_mut(id)? = Some(h);
        }
        o += 17 + sum;
    }
    Some(())
}

pub(crate) fn parse_dqt(body: &[u8], qt: &mut [[u16; 64]; 4]) -> Option<()> {
    let mut o = 0usize;
    while o < body.len() {
        let pqtq = *body.get(o)?;
        o += 1;
        let prec = pqtq >> 4;
        let id = usize::from(pqtq & 15);
        let table = qt.get_mut(id)?;
        for v in table.iter_mut() {
            *v = if prec == 0 {
                o += 1;
                u16::from(*body.get(o - 1)?)
            } else {
                let b = body.get(o..o + 2)?;
                o += 2;
                be16(b)
            };
        }
    }
    Some(())
}

pub(crate) fn parse_sof(body: &[u8], comps: &mut Vec<Comp>) -> Option<(u32, u32, u32, u32)> {
    if body.len() < 6 || *body.first()? != 8 {
        return None;
    }
    let height = u32::from(be16(body.get(1..3)?));
    let width = u32::from(be16(body.get(3..5)?));
    let n = usize::from(*body.get(5)?);
    if width == 0 || height == 0 || !(1..=4).contains(&n) || body.len() < 6 + n * 3 {
        return None;
    }
    let mut max_h = 1u32;
    let mut max_v = 1u32;
    let mut raw = Vec::new();
    for i in 0..n {
        let o = 6 + i * 3;
        let id = *body.get(o)?;
        let hv = *body.get(o + 1)?;
        let hh = (hv >> 4) as u32;
        let vv = (hv & 15) as u32;
        if !(1..=4).contains(&hh) || !(1..=4).contains(&vv) {
            return None;
        }
        max_h = max_h.max(hh);
        max_v = max_v.max(vv);
        raw.push((id, hh, vv, usize::from(*body.get(o + 2)?)));
    }
    let mcu_cols = (width + 8 * max_h - 1) / (8 * max_h);
    let mcu_rows = (height + 8 * max_v - 1) / (8 * max_v);
    for (id, hh, vv, tq) in raw {
        let stride = (mcu_cols as usize)
            .checked_mul(hh as usize)?
            .checked_mul(8)?;
        let rows = (mcu_rows as usize)
            .checked_mul(vv as usize)?
            .checked_mul(8)?;
        let len = stride.checked_mul(rows)?;
        comps.push(Comp {
            id,
            h: hh,
            v: vv,
            tq,
            stride,
            plane: vec![0; len],
        });
    }
    Some((width, height, max_h, max_v))
}

pub(crate) fn parse_sos(body: &[u8], comps: &[Comp]) -> Option<Vec<ScanComp>> {
    let ns = usize::from(*body.first()?);
    if body.len() < 1 + ns * 2 + 3 || ns == 0 || ns != comps.len() {
        return None;
    }
    let mut scan = Vec::with_capacity(ns);
    for i in 0..ns {
        let id = *body.get(1 + i * 2)?;
        let t = *body.get(2 + i * 2)?;
        let idx = comps.iter().position(|c| c.id == id)?;
        scan.push(ScanComp {
            idx,
            dc: usize::from(t >> 4),
            ac: usize::from(t & 15),
        });
    }
    let tail = body.get(1 + ns * 2..1 + ns * 2 + 3)?;
    if tail[0] != 0 || tail[1] != 63 || tail[2] != 0 {
        return None;
    }
    Some(scan)
}
