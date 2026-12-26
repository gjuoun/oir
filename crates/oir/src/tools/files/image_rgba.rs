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

//! Compact RGBA8 pixel buffer, EXIF orientation transforms and bilinear
//! resampling for the read-tool image pipeline (replaces the `image` crate).

/// Tightly packed RGBA8 image (`px.len() == w * h * 4`).
#[derive(Clone)]
pub(crate) struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Rgba {
    pub(crate) fn new(w: u32, h: u32, px: Vec<u8>) -> Option<Self> {
        let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if w == 0 || h == 0 || px.len() != len {
            return None;
        }
        Some(Self { w, h, px })
    }

    pub(crate) fn filled(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            px: vec![0; w as usize * h as usize * 4],
        }
    }

    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    fn remap<F: Fn(u32, u32) -> (u32, u32)>(&self, nw: u32, nh: u32, f: F) -> Self {
        let mut px = vec![0u8; nw as usize * nh as usize * 4];
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = f(x, y);
                let si = ((sy as usize * self.w as usize) + sx as usize) * 4;
                let di = ((y as usize * nw as usize) + x as usize) * 4;
                if let (Some(d), Some(s)) = (px.get_mut(di..di + 4), self.px.get(si..si + 4)) {
                    d.copy_from_slice(s);
                }
            }
        }
        Self { w: nw, h: nh, px }
    }

    pub(crate) fn apply_orientation(self, orientation: u8) -> Self {
        let (w, h) = (self.w, self.h);
        match orientation {
            2 => self.remap(w, h, |x, y| (w - 1 - x, y)),
            3 => self.remap(w, h, |x, y| (w - 1 - x, h - 1 - y)),
            4 => self.remap(w, h, |x, y| (x, h - 1 - y)),
            5 => self.remap(h, w, |x, y| (y, x)),
            6 => self.remap(h, w, |x, y| (y, h - 1 - x)),
            7 => self.remap(h, w, |x, y| (w - 1 - y, h - 1 - x)),
            8 => self.remap(h, w, |x, y| (w - 1 - y, x)),
            _ => self,
        }
    }

    fn sample(&self, x: u32, y: u32, c: usize) -> f64 {
        let i = ((y as usize * self.w as usize) + x as usize) * 4 + c;
        f64::from(self.px.get(i).copied().unwrap_or(0))
    }

    /// Bilinear resampling to an exact target size.
    pub(crate) fn resize_exact(&self, tw: u32, th: u32) -> Self {
        let mut px = vec![0u8; tw as usize * th as usize * 4];
        let sx_ratio = f64::from(self.w) / f64::from(tw);
        let sy_ratio = f64::from(self.h) / f64::from(th);
        for y in 0..th {
            let fy = ((f64::from(y) + 0.5) * sy_ratio - 0.5).clamp(0.0, f64::from(self.h - 1));
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(self.h - 1);
            let wy = fy - f64::from(y0);
            for x in 0..tw {
                let fx = ((f64::from(x) + 0.5) * sx_ratio - 0.5).clamp(0.0, f64::from(self.w - 1));
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(self.w - 1);
                let wx = fx - f64::from(x0);
                let di = ((y as usize * tw as usize) + x as usize) * 4;
                for c in 0..4 {
                    let v00 = self.sample(x0, y0, c);
                    let v10 = self.sample(x1, y0, c);
                    let v01 = self.sample(x0, y1, c);
                    let v11 = self.sample(x1, y1, c);
                    let top = v00 + (v10 - v00) * wx;
                    let bot = v01 + (v11 - v01) * wx;
                    let v = top + (bot - top) * wy;
                    px[di + c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Self { w: tw, h: th, px }
    }

    pub(crate) fn has_alpha(&self) -> bool {
        self.px.chunks_exact(4).any(|p| p[3] != 255)
    }
}
