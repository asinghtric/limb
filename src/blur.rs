pub(crate) const MAX_SAMPLES: usize = 512;
pub(crate) const MAX_COPIES: usize = 100;
pub(crate) const COPY_BUF: usize = MAX_SAMPLES + MAX_COPIES;
pub(crate) const MAX_CURSOR_DIM: u32 = 256;
pub(crate) const COVER_PX: f64 = 10.0;

pub(crate) const TRAIL_OPACITY_PCT: u32 = 50;
pub(crate) const DRAW_SPEED_CM: u32 = 29;
pub(crate) const TRAIL_MS: f64 = 25.0;
pub(crate) const HIDE_WHEN_FAST: bool = true;
pub(crate) const HIDE_SPEED_CM: u32 = 30;
pub(crate) const HOLD_MS: f64 = 10.0;
pub(crate) const SHOW_WINDOW_MS: f64 = 12.0;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sample {
    pub(crate) pos_x: i32,
    pub(crate) pos_y: i32,
    pub(crate) time_ms: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CopyCmd {
    pub(crate) off_x: i32,
    pub(crate) off_y: i32,
    pub(crate) alpha: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameBounds {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlendTarget {
    pub(crate) canvas_w: usize,
    pub(crate) frame_w: i32,
    pub(crate) frame_h: i32,
    pub(crate) base_x: i32,
    pub(crate) base_y: i32,
}

#[derive(Clone, Copy)]
struct CopyCtx {
    now_ms: f64,
    left: i32,
    top: i32,
    hot_x: i32,
    hot_y: i32,
    step: f64,
    peak: f64,
    overlap: f64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Sprite {
    pub(crate) id: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) hot_x: u32,
    pub(crate) hot_y: u32,
    pub(crate) pixels: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ScaledSprite {
    pub(crate) id: u32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<u32>,
    pub(crate) spans: Vec<(usize, usize)>,
}

pub(crate) fn dist_samples(first: Sample, second: Sample) -> f64 {
    let dx = f64::from(second.pos_x.saturating_sub(first.pos_x));
    let dy = f64::from(second.pos_y.saturating_sub(first.pos_y));
    dx.hypot(dy)
}

pub(crate) fn extract_alpha_bgra(
    on_black: &[u8],
    on_white: &[u8],
    out_pixels: &mut Vec<u32>,
) -> bool {
    out_pixels.clear();
    out_pixels.reserve(on_black.len().min(on_white.len()) / 4);
    let mut any_visible = false;

    for (&[bb, bg, br, _], &[wb, wg, wr, _]) in on_black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(on_white.as_chunks::<4>().0)
    {
        let is_xor = bb.saturating_sub(wb) > 16
            || bg.saturating_sub(wg) > 16
            || br.saturating_sub(wr) > 16;
        let packed = if is_xor {
            any_visible = true;
            pack_bgra(102, 102, 102, 180)
        } else {
            let diff = wb
                .saturating_sub(bb)
                .max(wg.saturating_sub(bg))
                .max(wr.saturating_sub(br));
            let alpha = 255u8.saturating_sub(diff);
            any_visible |= alpha != 0;
            pack_bgra(bb.min(alpha), bg.min(alpha), br.min(alpha), alpha)
        };
        out_pixels.push(packed);
    }
    any_visible
}

pub(crate) fn prepare_scaled_sprite(
    sprite: &Sprite,
    target_w: u32,
    target_h: u32,
    out: &mut ScaledSprite,
) -> bool {
    let (Ok(dst_w), Ok(dst_h)) = (usize::try_from(target_w), usize::try_from(target_h)) else {
        return false;
    };
    if dst_w == 0 || dst_h == 0 || sprite.width == 0 || sprite.height == 0 {
        return false;
    }
    if out.id == sprite.id && out.width == dst_w && out.height == dst_h && !out.pixels.is_empty() {
        return true;
    }

    let Some(total) = dst_w.checked_mul(dst_h) else {
        return false;
    };
    out.pixels.clear();
    out.pixels.reserve(total);
    out.spans.clear();
    out.spans.reserve(dst_h);

    if target_w == sprite.width && target_h == sprite.height && sprite.pixels.len() >= total {
        if let Some(src) = sprite.pixels.get(..total) {
            out.pixels.extend_from_slice(src);
        }
    } else {
        for row in 0..dst_h {
            for col in 0..dst_w {
                out.pixels.push(resample_pixel(sprite, col, row, dst_w, dst_h));
            }
        }
    }

    for row in 0..dst_h {
        let start = row.saturating_mul(dst_w);
        let Some(row_px) = out.pixels.get(start..start.saturating_add(dst_w)) else {
            return false;
        };
        let first = row_px.iter().position(|&px| px != 0).unwrap_or(dst_w);
        let last = row_px
            .iter()
            .rposition(|&px| px != 0)
            .map_or(first, |idx| idx.saturating_add(1));
        out.spans.push((first, last));
    }

    out.id = sprite.id;
    out.width = dst_w;
    out.height = dst_h;
    true
}

fn resample_pixel(sprite: &Sprite, col: usize, row: usize, dst_w: usize, dst_h: usize) -> u32 {
    let (Ok(src_w), Ok(src_h)) = (usize::try_from(sprite.width), usize::try_from(sprite.height))
    else {
        return 0;
    };
    if src_w == 0 || src_h == 0 {
        return 0;
    }
    let mut acc = [0.0f64; 4];
    let count = if src_w > dst_w {
        let x0 = col.saturating_mul(src_w) / dst_w;
        let x1 = (col.saturating_add(1).saturating_mul(src_w) / dst_w)
            .max(x0.saturating_add(1))
            .min(src_w);
        let y0 = row.saturating_mul(src_h) / dst_h;
        let y1 = (row.saturating_add(1).saturating_mul(src_h) / dst_h)
            .max(y0.saturating_add(1))
            .min(src_h);
        let mut samples = 0.0f64;
        for sy in y0..y1 {
            for sx in x0..x1 {
                let px = sprite
                    .pixels
                    .get(sy.saturating_mul(src_w).saturating_add(sx))
                    .copied()
                    .unwrap_or(0);
                accumulate_channels(&mut acc, px, 1.0);
                samples += 1.0;
            }
        }
        samples.max(1.0)
    } else {
        let fx = ((f64_from_usize(col) + 0.5) * f64::from(sprite.width) / f64_from_usize(dst_w)
            - 0.5)
            .max(0.0);
        let fy = ((f64_from_usize(row) + 0.5) * f64::from(sprite.height) / f64_from_usize(dst_h)
            - 0.5)
            .max(0.0);
        let x0 = floor_usize(fx).min(src_w.saturating_sub(1));
        let y0 = floor_usize(fy).min(src_h.saturating_sub(1));
        let x1 = x0.saturating_add(1).min(src_w.saturating_sub(1));
        let y1 = y0.saturating_add(1).min(src_h.saturating_sub(1));
        let ax = (fx - f64_from_usize(x0)).clamp(0.0, 1.0);
        let ay = (fy - f64_from_usize(y0)).clamp(0.0, 1.0);
        let taps = [
            ((x0, y0), (1.0 - ax) * (1.0 - ay)),
            ((x1, y0), ax * (1.0 - ay)),
            ((x0, y1), (1.0 - ax) * ay),
            ((x1, y1), ax * ay),
        ];
        for ((sx, sy), wt) in taps {
            let px = sprite
                .pixels
                .get(sy.saturating_mul(src_w).saturating_add(sx))
                .copied()
                .unwrap_or(0);
            accumulate_channels(&mut acc, px, wt);
        }
        1.0
    };

    let [ch0, ch1, ch2, ch3] = acc;
    let denom = count * 255.0;
    pack_bgra(
        unit_f64_to_u8(ch0 / denom),
        unit_f64_to_u8(ch1 / denom),
        unit_f64_to_u8(ch2 / denom),
        unit_f64_to_u8(ch3 / denom),
    )
}

fn accumulate_channels(acc: &mut [f64; 4], px: u32, weight: f64) {
    for (shift, slot) in [0u32, 8, 16, 24].iter().zip(acc.iter_mut()) {
        *slot += f64::from((px >> shift) & 0xFF) * weight;
    }
}

fn sample_path_bounds(
    samples: &[Sample],
    hot_x: i32,
    hot_y: i32,
    sprite_width: i32,
    sprite_height: i32,
) -> (FrameBounds, f64) {
    let mut left = i32::MAX;
    let mut top = i32::MAX;
    let mut right = i32::MIN;
    let mut bottom = i32::MIN;
    let mut total_dist = 0.0f64;

    for (idx, pt) in samples.iter().enumerate() {
        let px = pt.pos_x.saturating_sub(hot_x);
        let py = pt.pos_y.saturating_sub(hot_y);
        left = left.min(px);
        top = top.min(py);
        right = right.max(px.saturating_add(sprite_width));
        bottom = bottom.max(py.saturating_add(sprite_height));
        if let Some(prev_idx) = idx.checked_sub(1)
            && let Some(prev) = samples.get(prev_idx).copied()
        {
            total_dist += dist_samples(prev, *pt);
        }
    }
    (
        FrameBounds {
            left,
            top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        },
        total_dist,
    )
}

fn push_segment_copies(prev: Sample, next: Sample, ctx: CopyCtx, out: &mut Vec<CopyCmd>) {
    let seg_len = dist_samples(prev, next);
    if seg_len < 0.5 {
        return;
    }
    let seg_steps = floor_u32(seg_len / ctx.step).max(1);
    let dx = f64::from(next.pos_x.saturating_sub(prev.pos_x));
    let dy = f64::from(next.pos_y.saturating_sub(prev.pos_y));
    let dt = next.time_ms - prev.time_ms;

    for copy_idx in 0..seg_steps {
        if out.len() >= COPY_BUF {
            break;
        }
        let frac = f64::from(copy_idx) / f64::from(seg_steps);
        let age = (ctx.now_ms - (prev.time_ms + dt * frac)) / TRAIL_MS;
        if age >= 1.0 {
            continue;
        }
        let clamped_age = age.max(0.0);
        let target = ctx.peak * (1.0 - clamped_age * clamped_age);
        let alpha = if ctx.overlap > 1.0 {
            1.0 - (1.0 - target).max(0.0).powf(1.0 / ctx.overlap)
        } else {
            target
        };
        let alpha_u8 = unit_f64_to_u8(alpha);
        if alpha_u8 == 0 {
            continue;
        }
        out.push(CopyCmd {
            off_x: prev
                .pos_x
                .saturating_add(round_i32(dx * frac))
                .saturating_sub(ctx.hot_x)
                .saturating_sub(ctx.left),
            off_y: prev
                .pos_y
                .saturating_add(round_i32(dy * frac))
                .saturating_sub(ctx.hot_y)
                .saturating_sub(ctx.top),
            alpha: alpha_u8,
        });
    }
}

pub(crate) fn build_copies(
    samples: &[Sample],
    now_ms: f64,
    cursor_px: u32,
    sprite: &Sprite,
    out: &mut Vec<CopyCmd>,
) -> Option<(FrameBounds, u32, u32)> {
    out.clear();
    if samples.len() < 2 || sprite.width == 0 || sprite.height == 0 {
        return None;
    }
    let last = samples.last().copied()?;
    if !samples
        .iter()
        .any(|pt| pt.pos_x != last.pos_x || pt.pos_y != last.pos_y)
    {
        return None;
    }

    let scale = f64::from(cursor_px) / f64::from(sprite.width);
    let scaled_w = round_u32_clamped(f64::from(sprite.width) * scale, MAX_CURSOR_DIM).max(1);
    let scaled_h = round_u32_clamped(f64::from(sprite.height) * scale, MAX_CURSOR_DIM).max(1);
    let hot_x = round_i32(f64::from(sprite.hot_x) * scale);
    let hot_y = round_i32(f64::from(sprite.hot_y) * scale);
    let sprite_width = i32::try_from(scaled_w).ok()?;
    let sprite_height = i32::try_from(scaled_h).ok()?;

    let (bounds, total_dist) =
        sample_path_bounds(samples, hot_x, hot_y, sprite_width, sprite_height);
    let step = (total_dist / 100.0).max(1.0);
    let ctx = CopyCtx {
        now_ms,
        left: bounds.left,
        top: bounds.top,
        hot_x,
        hot_y,
        step,
        peak: f64::from(TRAIL_OPACITY_PCT) / 100.0,
        overlap: (COVER_PX * f64::from(cursor_px) / 32.0) / step,
    };

    for pair in samples.windows(2) {
        if let (Some(&prev), Some(&next)) = (pair.first(), pair.get(1)) {
            push_segment_copies(prev, next, ctx, out);
        }
    }
    (!out.is_empty()).then_some((bounds, scaled_w, scaled_h))
}

pub(crate) fn blend_copies_into_bgra(
    dib_bytes: &mut [u8],
    target: BlendTarget,
    scaled: &ScaledSprite,
    copies: &[CopyCmd],
) {
    let (Ok(sprite_width), Ok(sprite_height)) = (
        i32::try_from(scaled.width),
        i32::try_from(scaled.height),
    ) else {
        return;
    };
    for cmd in copies {
        if cmd.alpha == 0
            || cmd.off_x < 0
            || cmd.off_y < 0
            || cmd.off_x.saturating_add(sprite_width) > target.frame_w
            || cmd.off_y.saturating_add(sprite_height) > target.frame_h
        {
            continue;
        }
        let (Ok(dst_x), Ok(dst_y)) = (
            usize::try_from(target.base_x.saturating_add(cmd.off_x)),
            usize::try_from(target.base_y.saturating_add(cmd.off_y)),
        ) else {
            continue;
        };
        blend_sprite_over(dib_bytes, target.canvas_w, scaled, cmd.alpha, dst_x, dst_y);
    }
}

fn blend_sprite_over(
    dib_bytes: &mut [u8],
    canvas_w: usize,
    scaled: &ScaledSprite,
    alpha: u8,
    dst_x: usize,
    dst_y: usize,
) {
    let k = u32::from(alpha).saturating_add(1);
    let stride_bytes = canvas_w.saturating_mul(4);

    for (row, &(span_start, span_end)) in scaled.spans.iter().enumerate() {
        if span_start >= span_end {
            continue;
        }
        let src_base = row.saturating_mul(scaled.width);
        let dst_base = dst_y
            .saturating_add(row)
            .saturating_mul(stride_bytes)
            .saturating_add(dst_x.saturating_add(span_start).saturating_mul(4));
        let count = span_end.saturating_sub(span_start);
        let (Some(src_row), Some(dst_row)) = (
            scaled
                .pixels
                .get(src_base.saturating_add(span_start)..src_base.saturating_add(span_end)),
            dib_bytes.get_mut(dst_base..dst_base.saturating_add(count.saturating_mul(4))),
        ) else {
            return;
        };

        for (&src_px, out_px) in src_row.iter().zip(dst_row.as_chunks_mut::<4>().0) {
            if src_px == 0 {
                continue;
            }
            let scaled_s = scale_premul_two_ch(src_px, k);
            let inv = 256u32.saturating_sub(scaled_s >> 24);
            let scaled_d = scale_premul_two_ch(u32::from_ne_bytes(*out_px), inv);
            *out_px = scaled_s.wrapping_add(scaled_d).to_ne_bytes();
        }
    }
}

fn scale_premul_two_ch(px: u32, factor: u32) -> u32 {
    let rb = (((px & 0x00FF_00FF) * factor) >> 8) & 0x00FF_00FF;
    let ag = (((px >> 8) & 0x00FF_00FF) * factor) & 0xFF00_FF00;
    rb | ag
}

fn pack_bgra(blue: u8, green: u8, red: u8, alpha: u8) -> u32 {
    (u32::from(alpha) << 24)
        | (u32::from(red) << 16)
        | (u32::from(green) << 8)
        | u32::from(blue)
}

fn f64_from_usize(val: usize) -> f64 {
    f64::from(u32::try_from(val).unwrap_or(u32::MAX))
}

fn floor_usize(val: f64) -> usize {
    usize::try_from(floor_u32(val)).unwrap_or(0)
}

fn floor_u32(val: f64) -> u32 {
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let floored = val.floor().min(65_535.0);
    let mut out = 0u32;
    for bit in (0u8..16).rev() {
        let cand = out.saturating_add(1u32 << bit);
        if floored >= f64::from(cand) {
            out = cand;
        }
    }
    out
}

fn round_u32_clamped(val: f64, max_val: u32) -> u32 {
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let rounded = val.round().min(f64::from(max_val));
    let mut out = 0u32;
    for bit in (0u8..16).rev() {
        let cand = out.saturating_add(1u32 << bit);
        if cand <= max_val && rounded >= f64::from(cand) {
            out = cand;
        }
    }
    out
}

fn unit_f64_to_u8(val: f64) -> u8 {
    if !val.is_finite() {
        return 0;
    }
    let scaled = (val.clamp(0.0, 1.0) * 255.0).round();
    let mut out = 0u8;
    for bit in (0u8..8).rev() {
        let cand = out.saturating_add(1u8 << bit);
        if scaled >= f64::from(cand) {
            out = cand;
        }
    }
    out
}

pub(crate) fn round_i32(val: f64) -> i32 {
    if !val.is_finite() {
        return 0;
    }
    let mag = val.abs().round().min(4096.0);
    let mut out = 0i32;
    for bit in (0u8..13).rev() {
        let cand = out.saturating_add(1i32 << bit);
        if mag >= f64::from(cand) {
            out = cand;
        }
    }
    if val.is_sign_negative() { -out } else { out }
}

pub(crate) fn quote_wide_path(path_utf16: &[u16]) -> Vec<u16> {
    let quote = u16::from(b'"');
    let len = path_utf16
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path_utf16.len());
    let trimmed = path_utf16.get(..len).unwrap_or(&[]);
    let mut out = Vec::with_capacity(trimmed.len().saturating_add(3));
    out.push(quote);
    out.extend_from_slice(trimmed);
    out.push(quote);
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::{
        BlendTarget, CopyCmd, Sample, ScaledSprite, Sprite, blend_copies_into_bgra, build_copies,
        extract_alpha_bgra, prepare_scaled_sprite, quote_wide_path, scale_premul_two_ch,
    };

    fn test_sprite() -> Sprite {
        Sprite {
            id: 1,
            width: 4,
            height: 4,
            hot_x: 0,
            hot_y: 0,
            pixels: vec![0xFF_FF_FF_FF; 16],
        }
    }

    #[test]
    fn overlap_formula_caps_opacity_instead_of_blowing_out() {
        let sprite = test_sprite();
        let samples = [
            Sample { pos_x: 0, pos_y: 0, time_ms: 0.0 },
            Sample { pos_x: 100, pos_y: 0, time_ms: 12.0 },
        ];
        let mut copies = Vec::new();
        let built = build_copies(&samples, 12.0, 32, &sprite, &mut copies);
        assert!(built.is_some());
        assert_ne!(copies, [] as [CopyCmd; 0]);

        let mut scaled = ScaledSprite::default();
        assert!(prepare_scaled_sprite(&sprite, 4, 4, &mut scaled));
        if let Some((bounds, _, _)) = built {
            let canvas_w = 128usize;
            let mut dib = vec![0u8; canvas_w * 16 * 4];
            let target = BlendTarget {
                canvas_w,
                frame_w: bounds.width,
                frame_h: bounds.height,
                base_x: 0,
                base_y: 0,
            };
            blend_copies_into_bgra(&mut dib, target, &scaled, &copies);
            let max_alpha = dib
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[_, _, _, alpha]| alpha)
                .max()
                .unwrap_or(0);
            assert!(max_alpha > 30 && max_alpha <= 165);
        }
    }

    #[test]
    fn stationary_and_expired_samples_emit_no_copies() {
        let sprite = test_sprite();
        let mut copies = Vec::new();
        let still = [
            Sample { pos_x: 10, pos_y: 10, time_ms: 0.0 },
            Sample { pos_x: 10, pos_y: 10, time_ms: 5.0 },
        ];
        assert!(build_copies(&still, 5.0, 32, &sprite, &mut copies).is_none());

        let old = [
            Sample { pos_x: 0, pos_y: 0, time_ms: 0.0 },
            Sample { pos_x: 40, pos_y: 0, time_ms: 5.0 },
        ];
        assert!(build_copies(&old, 40.0, 32, &sprite, &mut copies).is_none());
    }

    #[test]
    fn two_channel_premul_scaling_is_exact_at_full_and_zero() {
        assert_eq!(scale_premul_two_ch(0xFF_FF_FF_FF, 256), 0xFF_FF_FF_FF);
        assert_eq!(scale_premul_two_ch(0xFF_80_40_20, 1), 0);
    }

    #[test]
    fn extract_alpha_handles_transparent_color_and_xor() {
        let black = [0, 0, 0, 0, 0, 0, 128, 0, 255, 255, 255, 0];
        let white = [255, 255, 255, 0, 127, 127, 255, 0, 0, 0, 0, 0];
        let mut out = Vec::new();
        assert!(extract_alpha_bgra(&black, &white, &mut out));
        assert_eq!(out.first().copied(), Some(0x00_00_00_00));
        assert_eq!(out.get(1).copied(), Some(0x80_80_00_00));
        assert_eq!(out.get(2).copied(), Some(0xB4_66_66_66));
    }

    #[test]
    fn quote_wide_path_wraps_and_stops_at_nul() {
        let input: Vec<u16> = "C:\\Program Files\\limb.exe\0extra".encode_utf16().collect();
        let expected: Vec<u16> = "\"C:\\Program Files\\limb.exe\"\0".encode_utf16().collect();
        assert_eq!(quote_wide_path(&input), expected);
    }
}