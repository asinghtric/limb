#![cfg_attr(not(test), windows_subsystem = "windows")]

mod blur {
    pub(crate) const MAX_SAMPLES: usize = 512;
    pub(crate) const MAX_COPIES: usize = 100;
    pub(crate) const COPY_BUF: usize = MAX_SAMPLES + MAX_COPIES;
    pub(crate) const MAX_CURSOR_DIM: u32 = 256;
    pub(crate) const COVER_PX: f64 = 10.0;

    // Requested defaults (matches the reference settings, with pause-in-fullscreen off).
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
        /// Premultiplied BGRA pixels packed as native-endian `0xAA_RR_GG_BB`.
        pub(crate) pixels: Vec<u32>,
    }

    #[derive(Clone, Debug, Default)]
    pub(crate) struct ScaledSprite {
        pub(crate) id: u32,
        pub(crate) width: usize,
        pub(crate) height: usize,
        pub(crate) pixels: Vec<u32>,
        /// Visible `[first, one_past_last)` column range per row.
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
            // XOR-inverted cursor pixels (classic I-beam) render brighter on black than white.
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
                if alpha != 0 {
                    any_visible = true;
                }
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
        if out.id == sprite.id && out.width == dst_w && out.height == dst_h && !out.pixels.is_empty()
        {
            return true;
        }

        let Some(total) = dst_w.checked_mul(dst_h) else {
            return false;
        };
        out.pixels.clear();
        out.pixels.reserve(total);
        out.spans.clear();
        out.spans.reserve(dst_h);

        let exact_match = target_w == sprite.width && target_h == sprite.height;
        if exact_match && sprite.pixels.len() >= total {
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
            let x1 = col.saturating_add(1).saturating_mul(src_w) / dst_w;
            let y0 = row.saturating_mul(src_h) / dst_h;
            let y1 = row.saturating_add(1).saturating_mul(src_h) / dst_h;
            let x_end = x1.max(x0.saturating_add(1)).min(src_w);
            let y_end = y1.max(y0.saturating_add(1)).min(src_h);
            let mut samples = 0.0f64;
            for sy in y0..y_end {
                for sx in x0..x_end {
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
            let fx = ((u32_from_usize(col) + 0.5) * f64::from(sprite.width)
                / u32_from_usize(dst_w)
                - 0.5)
                .max(0.0);
            let fy = ((u32_from_usize(row) + 0.5) * f64::from(sprite.height)
                / u32_from_usize(dst_h)
                - 0.5)
                .max(0.0);
            let x0 = floor_usize(fx).min(src_w.saturating_sub(1));
            let y0 = floor_usize(fy).min(src_h.saturating_sub(1));
            let x1 = x0.saturating_add(1).min(src_w.saturating_sub(1));
            let y1 = y0.saturating_add(1).min(src_h.saturating_sub(1));
            let ax = (fx - u32_from_usize(x0)).clamp(0.0, 1.0);
            let ay = (fy - u32_from_usize(y0)).clamp(0.0, 1.0);
            let weights = [
                (1.0 - ax) * (1.0 - ay),
                ax * (1.0 - ay),
                (1.0 - ax) * ay,
                ax * ay,
            ];
            let coords = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
            for (&(sx, sy), &wt) in coords.iter().zip(&weights) {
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
            // Quadratic falloff keeps full strength behind the pointer and fades smoothly at the tail.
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
            let off_x = prev
                .pos_x
                .saturating_add(round_i32(dx * frac))
                .saturating_sub(ctx.hot_x)
                .saturating_sub(ctx.left);
            let off_y = prev
                .pos_y
                .saturating_add(round_i32(dy * frac))
                .saturating_sub(ctx.hot_y)
                .saturating_sub(ctx.top);
            out.push(CopyCmd {
                off_x,
                off_y,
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
        let moved = samples
            .iter()
            .any(|pt| pt.pos_x != last.pos_x || pt.pos_y != last.pos_y);
        if !moved {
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
        let max_copies_f = 100.0f64;
        let step = (total_dist / max_copies_f).max(1.0);
        let cover = COVER_PX * f64::from(cursor_px) / 32.0;
        let ctx = CopyCtx {
            now_ms,
            left: bounds.left,
            top: bounds.top,
            hot_x,
            hot_y,
            step,
            peak: f64::from(TRAIL_OPACITY_PCT) / 100.0,
            overlap: cover / step,
        };

        for pair in samples.windows(2) {
            let (Some(&prev), Some(&next)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            push_segment_copies(prev, next, ctx, out);
        }

        if out.is_empty() {
            return None;
        }
        Some((bounds, scaled_w, scaled_h))
    }

    pub(crate) fn blend_copies_into_bgra(
        dib_bytes: &mut [u8],
        target: BlendTarget,
        scaled: &ScaledSprite,
        copies: &[CopyCmd],
    ) {
        let Ok(sprite_width) = i32::try_from(scaled.width) else {
            return;
        };
        let Ok(sprite_height) = i32::try_from(scaled.height) else {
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
        // `k` spans 2..=256 so full opacity (`alpha = 255`) is exact with `>> 8`.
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
                let dst_u32 = u32::from_ne_bytes(*out_px);
                let scaled_d = scale_premul_two_ch(dst_u32, inv);
                // Scaled premultiplied source-over never overflows individual 8-bit lanes.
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

    fn u32_from_usize(val: usize) -> f64 {
        let clamped = u32::try_from(val).unwrap_or(u32::MAX);
        f64::from(clamped)
    }

    fn floor_usize(val: f64) -> usize {
        if !val.is_finite() || val <= 0.0 {
            return 0;
        }
        usize::try_from(floor_u32(val)).unwrap_or(0)
    }

    fn floor_u32(val: f64) -> u32 {
        if !val.is_finite() || val <= 0.0 {
            return 0;
        }
        let floored = val.floor().min(65_535.0);
        let mut out = 0u32;
        for bit in (0u8..16).rev() {
            let step = 1u32 << bit;
            let cand = out.saturating_add(step);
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
            let step = 1u32 << bit;
            let cand = out.saturating_add(step);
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
            let step = 1u8 << bit;
            let cand = out.saturating_add(step);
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
            let step = 1i32 << bit;
            let cand = out.saturating_add(step);
            if mag >= f64::from(cand) {
                out = cand;
            }
        }
        if val.is_sign_negative() { -out } else { out }
    }

    pub(crate) fn quote_wide_path(path_utf16: &[u16]) -> Vec<u16> {
        let quote = u16::from(b'"');
        let trimmed_len = path_utf16
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(path_utf16.len());
        let trimmed = path_utf16.get(..trimmed_len).unwrap_or(&[]);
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
            BlendTarget, CopyCmd, Sample, ScaledSprite, Sprite, blend_copies_into_bgra,
            build_copies, extract_alpha_bgra, prepare_scaled_sprite, quote_wide_path,
            scale_premul_two_ch,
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
                Sample {
                    pos_x: 0,
                    pos_y: 0,
                    time_ms: 0.0,
                },
                Sample {
                    pos_x: 100,
                    pos_y: 0,
                    time_ms: 12.0,
                },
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
                // 50% default peak opacity should never blow out to solid white (255).
                assert!(max_alpha > 30 && max_alpha <= 165);
            }
        }

        #[test]
        fn stationary_and_expired_samples_emit_no_copies() {
            let sprite = test_sprite();
            let mut copies = Vec::new();
            let still = [
                Sample {
                    pos_x: 10,
                    pos_y: 10,
                    time_ms: 0.0,
                },
                Sample {
                    pos_x: 10,
                    pos_y: 10,
                    time_ms: 5.0,
                },
            ];
            assert!(build_copies(&still, 5.0, 32, &sprite, &mut copies).is_none());

            let old = [
                Sample {
                    pos_x: 0,
                    pos_y: 0,
                    time_ms: 0.0,
                },
                Sample {
                    pos_x: 40,
                    pos_y: 0,
                    time_ms: 5.0,
                },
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
            let black = [
                0, 0, 0, 0, // transparent
                0, 0, 128, 0, // 50% red
                255, 255, 255, 0, // XOR inverted
            ];
            let white = [
                255, 255, 255, 0, // transparent
                127, 127, 255, 0, // 50% red
                0, 0, 0, 0, // XOR inverted
            ];
            let mut out = Vec::new();
            assert!(extract_alpha_bgra(&black, &white, &mut out));
            assert_eq!(out.first().copied(), Some(0x00_00_00_00));
            assert_eq!(out.get(1).copied(), Some(0x80_80_00_00));
            assert_eq!(out.get(2).copied(), Some(0xB4_66_66_66));
        }

        #[test]
        fn quote_wide_path_wraps_and_stops_at_nul() {
            let input: Vec<u16> = "C:\\Program Files\\limb.exe\0extra".encode_utf16().collect();
            let quoted = quote_wide_path(&input);
            let expected: Vec<u16> = "\"C:\\Program Files\\limb.exe\"\0".encode_utf16().collect();
            assert_eq!(quoted, expected);
        }
    }
}

#[expect(
    unsafe_code,
    reason = "Win32 overlay, raw input, cursor hiding, DWM, band check, DPI, and registry FFI lives here"
)]
mod win32 {
    use core::ffi::{c_char, c_void};
    use core::ptr;
    use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
    use std::mem::DropGuard;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::Instant;

    use crate::blur::{
        BlendTarget, COPY_BUF, CopyCmd, DRAW_SPEED_CM, HIDE_SPEED_CM, HIDE_WHEN_FAST, HOLD_MS,
        MAX_CURSOR_DIM, MAX_SAMPLES, SHOW_WINDOW_MS, Sample, ScaledSprite, Sprite, TRAIL_MS,
        blend_copies_into_bgra, build_copies, dist_samples, extract_alpha_bgra,
        prepare_scaled_sprite, quote_wide_path, round_i32,
    };

    type Handle = *mut c_void;
    type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
    type ExceptionFilter = unsafe extern "system" fn(*const c_void) -> i32;
    type GetWindowBandFn = unsafe extern "system" fn(Handle, *mut u32) -> i32;

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const ERROR_SUCCESS: i32 = 0;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const QS_ALLINPUT: u32 = 0x04FF;
    const WAIT_OBJECT_0: u32 = 0;
    const INFINITE: u32 = u32::MAX;
    const PM_REMOVE: u32 = 0x0001;
    const WM_NULL: u32 = 0x0000;
    const WM_DESTROY: u32 = 0x0002;
    const WM_QUIT: u32 = 0x0012;
    const WM_ENDSESSION: u32 = 0x0016;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_INPUT: u32 = 0x00FF;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONUP: u32 = 0x0205;
    // WM_APP + 1: callback message posted by the tray icon.
    const WM_TRAY: u32 = 0x8001;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    const GWL_EXSTYLE: i32 = -20;
    const GW_HWNDPREV: u32 = 3;
    const GA_ROOT: u32 = 2;
    const DWMWA_CLOAKED: u32 = 14;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SWP_HIDEWINDOW: u32 = 0x0080;
    const ULW_ALPHA: u32 = 0x0000_0002;
    const AC_SRC_OVER: u8 = 0;
    const AC_SRC_ALPHA: u8 = 1;
    const CURSOR_SHOWING: u32 = 0x0000_0001;
    const DI_NORMAL: u32 = 0x0003;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SM_CXCURSOR: i32 = 13;
    const SM_CXSMICON: i32 = 49;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const MDT_EFFECTIVE_DPI: i32 = 0;
    const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
    const HORZSIZE: i32 = 4;
    const HORZRES: i32 = 8;
    const SPI_SETCURSORS: u32 = 0x0057;
    const IMAGE_CURSOR: u32 = 2;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const RID_INPUT: u32 = 0x1000_0003;
    const RIDEV_REMOVE: u32 = 0x0000_0001;
    const RIDEV_INPUTSINK: u32 = 0x0000_0100;
    const RIM_TYPEMOUSE: u32 = 0;
    const MOUSE_MOVE_ABSOLUTE: u16 = 1;
    const HSHELL_WINDOWACTIVATED: usize = 4;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_POWER_THROTTLING: i32 = 4;
    const POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const POWER_THROTTLING_IGNORE_TIMER_RESOLUTION: u32 = 0x4;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_INTEGRITY_LEVEL: i32 = 25;
    const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    const MAX_SPRITES: usize = 16;
    const NIF_MESSAGE: u32 = 0x1;
    const NIF_ICON: u32 = 0x2;
    const NIF_TIP: u32 = 0x4;
    const NIM_ADD: u32 = 0x0;
    const NIM_DELETE: u32 = 0x2;
    const MF_STRING: u32 = 0x0;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_NONOTIFY: u32 = 0x0080;
    const TPM_RETURNCMD: u32 = 0x0100;
    const TRAY_ID: u32 = 1;

    const IDI_APPLICATION: *const u16 = ptr::without_provenance(32512);
    const HWND_TOPMOST: Handle = ptr::without_provenance_mut(usize::MAX);
    const HKEY_CURRENT_USER: Handle = ptr::without_provenance_mut(usize::MAX - 0x7FFF_FFFE);
    const DPI_AWARE_PER_MONITOR_V2: Handle = ptr::without_provenance_mut(usize::MAX - 3);

    const STATIC_CURSOR_IDS: [u32; 14] = [
        32512, 32513, 32515, 32516, 32642, 32643, 32644, 32645, 32646, 32648, 32649, 32651, 32671,
        32672,
    ];

    const STANDARD_CURSORS: [(u16, &str); 17] = [
        (32512, "Arrow"),
        (32513, "IBeam"),
        (32514, "Wait"),
        (32515, "Crosshair"),
        (32516, "UpArrow"),
        (32631, "NWPen"),
        (32642, "SizeNWSE"),
        (32643, "SizeNESW"),
        (32644, "SizeWE"),
        (32645, "SizeNS"),
        (32646, "SizeAll"),
        (32648, "No"),
        (32649, "Hand"),
        (32650, "AppStarting"),
        (32651, "Help"),
        (32671, "Pin"),
        (32672, "Person"),
    ];

    // Top-level Windows 11 shell UI classes that can live in higher Z-order bands than ZBID_DESKTOP.
    const SHELL_OCCLUDER_CLASSES: [&str; 8] = [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "Windows.UI.Core.CoreWindow",
        "XamlExplorerHostIslandWindow",
        "TopLevelWindowForOverflowXamlIsland",
        "Shell_InputSwitchTopLevelWindow",
        "MultitaskingViewFrame",
        "TaskManagerWindow",
    ];

    static BLANK_ACTIVE: AtomicBool = AtomicBool::new(false);
    static SHELL_HOOK_MSG: AtomicUsize = AtomicUsize::new(0);
    static MON_STALE: AtomicBool = AtomicBool::new(false);
    static SPRITES_STALE: AtomicBool = AtomicBool::new(false);
    static RECHECK_FRONT: AtomicBool = AtomicBool::new(false);
    static MOUSE_WAKE_HANDLE: AtomicUsize = AtomicUsize::new(0);
    static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
    static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);
    const LOGO_ICO: &[u8] = include_bytes!("app/logo.ico");

    #[repr(transparent)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct SendHandle(Handle);

    // SAFETY: Win32 window, cursor, and sync handles are process-wide OS tokens safe to pass
    // between threads when ownership/synchronization invariants are enforced by the caller.
    unsafe impl Send for SendHandle {}
    // SAFETY: See `Send` invariant above.
    unsafe impl Sync for SendHandle {}

    impl SendHandle {
        const fn null() -> Self {
            Self(ptr::null_mut())
        }

        fn is_null(self) -> bool {
            self.0.is_null()
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl Rect {
        fn is_empty(self) -> bool {
            self.right <= self.left || self.bottom <= self.top
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct BlendFunction {
        blend_op: u8,
        blend_flags: u8,
        source_constant_alpha: u8,
        alpha_format: u8,
    }

    #[repr(C)]
    struct UpdateLayeredWindowInfo {
        cb_size: u32,
        hdc_dst: Handle,
        ppt_dst: *const Point,
        psize: *const Size,
        hdc_src: Handle,
        ppt_src: *const Point,
        cr_key: u32,
        pblend: *const BlendFunction,
        dw_flags: u32,
        prc_dirty: *const Rect,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Handle,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<WndProc>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Handle,
        h_icon: Handle,
        h_cursor: Handle,
        hbr_background: Handle,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct CursorInfo {
        cb_size: u32,
        flags: u32,
        h_cursor: Handle,
        pt_screen_pos: Point,
    }

    #[repr(C)]
    struct IconInfo {
        f_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        hbm_mask: Handle,
        hbm_color: Handle,
    }

    #[repr(C)]
    struct Bitmap {
        kind: i32,
        width: i32,
        height: i32,
        width_bytes: i32,
        planes: u16,
        bits_pixel: u16,
        bits: Handle,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct MonitorInfoExW {
        cb_size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
        device: [u16; 32],
    }

    #[repr(C)]
    struct DevModeW {
        device_name: [u16; 32],
        spec_version: u16,
        driver_version: u16,
        size: u16,
        driver_extra: u16,
        fields: u32,
        position: Point,
        display_orientation: u32,
        display_fixed_output: u32,
        color: i16,
        duplex: i16,
        y_resolution: i16,
        tt_option: i16,
        collate: i16,
        form_name: [u16; 32],
        log_pixels: u16,
        bits_per_pel: u32,
        pels_width: u32,
        pels_height: u32,
        display_flags: u32,
        display_frequency: u32,
        icm_method: u32,
        icm_intent: u32,
        media_type: u32,
        dither_type: u32,
        reserved1: u32,
        reserved2: u32,
        panning_width: u32,
        panning_height: u32,
    }

    #[repr(C)]
    struct RawInputDevice {
        usage_page: u16,
        usage: u16,
        flags: u32,
        target: Handle,
    }

    #[repr(C)]
    struct RawInputHeader {
        kind: u32,
        size: u32,
        device: Handle,
        w_param: usize,
    }

    #[repr(C)]
    struct RawMouse {
        flags: u16,
        pad: u16,
        buttons: u32,
        raw_buttons: u32,
        last_x: i32,
        last_y: i32,
        extra_information: u32,
    }

    #[repr(C)]
    struct RawInput {
        header: RawInputHeader,
        mouse: RawMouse,
    }

    #[repr(C)]
    struct PowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[repr(C)]
    struct TokenMandatoryLabel {
        sid: Handle,
        attributes: u32,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Handle,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Handle,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: Handle,
    }

    // x64 NOTIFYICONDATAW size; Shell_NotifyIconW rejects a mismatched cbSize.
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<NotifyIconDataW>() == 976);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Handle;
        fn GetProcAddress(h_module: Handle, lp_proc_name: *const c_char) -> *mut c_void;
        fn GetModuleFileNameW(h_module: Handle, lp_filename: *mut u16, n_size: u32) -> u32;
        fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> Handle;
        fn CreateEventW(
            attrs: *const c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> Handle;
        fn SetEvent(h_event: Handle) -> i32;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn GetLastError() -> u32;
        fn GetCurrentProcess() -> Handle;
        fn GetCurrentThread() -> Handle;
        fn OpenProcess(desired_access: u32, inherit: i32, process_id: u32) -> Handle;
        fn SetThreadPriority(h_thread: Handle, priority: i32) -> i32;
        fn SetProcessInformation(
            h_process: Handle,
            process_info_class: i32,
            process_info: *const c_void,
            process_info_size: u32,
        ) -> i32;
        fn SetUnhandledExceptionFilter(filter: Option<ExceptionFilter>) -> Option<ExceptionFilter>;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegSetKeyValueW(
            h_key: Handle,
            lp_sub_key: *const u16,
            lp_value_name: *const u16,
            dw_type: u32,
            lp_data: *const c_void,
            cb_data: u32,
        ) -> i32;
        fn RegGetValueW(
            h_key: Handle,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: Handle,
            pcb_data: *mut u32,
        ) -> i32;
        fn OpenProcessToken(
            process_handle: Handle,
            desired_access: u32,
            token_handle: *mut Handle,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: Handle,
            token_info_class: i32,
            token_info: Handle,
            token_info_len: u32,
            return_len: *mut u32,
        ) -> i32;
        fn GetSidSubAuthorityCount(p_sid: Handle) -> *mut u8;
        fn GetSidSubAuthority(p_sid: Handle, n_sub_authority: u32) -> *mut u32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: Handle,
            dw_attribute: u32,
            pv_attribute: *mut c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetDpiForMonitor(
            hmonitor: Handle,
            dpi_type: i32,
            dpi_x: *mut u32,
            dpi_y: *mut u32,
        ) -> i32;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(period_ms: u32) -> u32;
        fn timeEndPeriod(period_ms: u32) -> u32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: Handle) -> Handle;
        fn CreateDCW(
            driver: *const u16,
            device: *const u16,
            port: *const u16,
            dm: *const c_void,
        ) -> Handle;
        fn DeleteDC(hdc: Handle) -> i32;
        fn CreateDIBSection(
            hdc: Handle,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut Handle,
            h_section: Handle,
            offset: u32,
        ) -> Handle;
        fn SelectObject(hdc: Handle, h: Handle) -> Handle;
        fn DeleteObject(ho: Handle) -> i32;
        fn GetObjectW(h: Handle, c: i32, pv: Handle) -> i32;
        fn GetDeviceCaps(hdc: Handle, index: i32) -> i32;
        fn GdiFlush() -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDpiAwarenessContext(value: Handle) -> i32;
        fn RegisterClassW(wc: *const WndClassW) -> u16;
        fn UnregisterClassW(class_name: *const u16, h_instance: Handle) -> i32;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Handle,
            menu: Handle,
            instance: Handle,
            param: Handle,
        ) -> Handle;
        fn DestroyWindow(hwnd: Handle) -> i32;
        fn SetWindowPos(
            hwnd: Handle,
            insert_after: Handle,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetWindow(hwnd: Handle, cmd: u32) -> Handle;
        fn GetWindowLongW(hwnd: Handle, index: i32) -> i32;
        fn GetWindowRect(hwnd: Handle, rect: *mut Rect) -> i32;
        fn IsWindowVisible(hwnd: Handle) -> i32;
        fn FindWindowExW(
            parent: Handle,
            child_after: Handle,
            class_name: *const u16,
            window_name: *const u16,
        ) -> Handle;
        fn WindowFromPoint(pt: Point) -> Handle;
        fn GetAncestor(hwnd: Handle, flags: u32) -> Handle;
        fn DefWindowProcW(hwnd: Handle, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn PostQuitMessage(exit_code: i32);
        fn PeekMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32, remove_msg: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn MsgWaitForMultipleObjects(
            count: u32,
            handles: *const Handle,
            wait_all: i32,
            ms: u32,
            wake_mask: u32,
        ) -> u32;
        fn UpdateLayeredWindowIndirect(hwnd: Handle, info: *const UpdateLayeredWindowInfo) -> i32;
        fn GetCursorInfo(pci: *mut CursorInfo) -> i32;
        fn GetIconInfo(h_icon: Handle, piconinfo: *mut IconInfo) -> i32;
        fn DrawIconEx(
            hdc: Handle,
            x_left: i32,
            y_top: i32,
            h_icon: Handle,
            cx_width: i32,
            cy_width: i32,
            istep_if_ani_cur: u32,
            hbr_flicker_free_draw: Handle,
            di_flags: u32,
        ) -> i32;
        fn LoadCursorW(h_instance: Handle, cursor_name: *const u16) -> Handle;
        fn LoadImageW(
            h_inst: Handle,
            name: *const u16,
            kind: u32,
            cx: i32,
            cy: i32,
            load_flags: u32,
        ) -> Handle;
        fn CopyImage(h: Handle, kind: u32, cx: i32, cy: i32, flags: u32) -> Handle;
        fn DestroyCursor(h_cursor: Handle) -> i32;
        fn CreateCursor(
            h_inst: Handle,
            x_hot: i32,
            y_hot: i32,
            width: i32,
            height: i32,
            and_plane: *const u8,
            xor_plane: *const u8,
        ) -> Handle;
        fn SetSystemCursor(h_cur: Handle, id: u32) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, pv_param: Handle, win_ini: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
        fn MonitorFromPoint(pt: Point, flags: u32) -> Handle;
        fn GetMonitorInfoW(hmonitor: Handle, lpmi: *mut MonitorInfoExW) -> i32;
        fn EnumDisplaySettingsW(
            device_name: *const u16,
            mode_num: u32,
            dev_mode: *mut DevModeW,
        ) -> i32;
        fn GetForegroundWindow() -> Handle;
        fn GetWindowThreadProcessId(hwnd: Handle, process_id: *mut u32) -> u32;
        fn RegisterRawInputDevices(
            devices: *const RawInputDevice,
            num_devices: u32,
            cb_size: u32,
        ) -> i32;
        fn GetRawInputData(
            h_raw_input: Handle,
            ui_command: u32,
            p_data: Handle,
            pcb_size: *mut u32,
            cb_size_header: u32,
        ) -> u32;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
        fn RegisterShellHookWindow(hwnd: Handle) -> i32;
        fn DeregisterShellHookWindow(hwnd: Handle) -> i32;
        fn PtInRect(rect: *const Rect, pt: Point) -> i32;
        fn InflateRect(rect: *mut Rect, dx: i32, dy: i32) -> i32;
        fn IntersectRect(dst: *mut Rect, src1: *const Rect, src2: *const Rect) -> i32;
        fn UnionRect(dst: *mut Rect, src1: *const Rect, src2: *const Rect) -> i32;
        fn LoadIconW(h_instance: Handle, icon_name: *const u16) -> Handle;
        fn CreateIconFromResourceEx(
            resource_bits: *mut u8,
            resource_size: u32,
            icon: i32,
            version: u32,
            cx_desired: i32,
            cy_desired: i32,
            flags: u32,
        ) -> Handle;
        fn DestroyIcon(icon: Handle) -> i32;
        fn CreatePopupMenu() -> Handle;
        fn AppendMenuW(menu: Handle, flags: u32, item_id: usize, item: *const u16) -> i32;
        fn TrackPopupMenu(
            menu: Handle,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Handle,
            rect: *const Rect,
        ) -> i32;
        fn DestroyMenu(menu: Handle) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn SetForegroundWindow(hwnd: Handle) -> i32;
        fn PostMessageW(hwnd: Handle, msg: u32, w_param: usize, l_param: isize) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
    }

    struct Event(SendHandle);

    impl Event {
        fn create() -> Option<Self> {
            // SAFETY: Creates an unnamed auto-reset unsignaled event handle.
            let handle = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
            if handle.is_null() {
                None
            } else {
                Some(Self(SendHandle(handle)))
            }
        }

        fn signal(&self) {
            // SAFETY: `self.0` is an owned live event handle.
            if unsafe { SetEvent(self.0.0) } == 0 {
                // Best-effort wake signal.
            }
        }

        fn wait(&self, timeout_ms: u32) -> u32 {
            // SAFETY: `self.0` is an owned live event handle.
            unsafe { WaitForSingleObject(self.0.0, timeout_ms) }
        }

        fn raw(&self) -> Handle {
            self.0.0
        }
    }

    impl Drop for Event {
        fn drop(&mut self) {
            // SAFETY: `self.0` is uniquely owned by this `Event`.
            if unsafe { CloseHandle(self.0.0) } == 0 {
                // Best-effort cleanup on drop.
            }
        }
    }

    struct SharedState {
        hist: Vec<Sample>,
        cur_handle: SendHandle,
        cur_visible: bool,
        hide_wanted: bool,
        picture_of: SendHandle,
        mon_cursor: u32,
    }

    impl SharedState {
        fn new() -> Self {
            Self {
                hist: Vec::with_capacity(MAX_SAMPLES),
                cur_handle: SendHandle::null(),
                cur_visible: false,
                hide_wanted: false,
                picture_of: SendHandle::null(),
                mon_cursor: 32,
            }
        }
    }

    struct Shared {
        start: Instant,
        gate: Mutex<SharedState>,
        moved: Event,
        mouse_wake: Event,
        hide_changed: Event,
        stop: AtomicBool,
        drawing: AtomicBool,
        draw_failed: AtomicBool,
        overlay_blocked: AtomicBool,
        mon_gap_ms: AtomicI32,
        own_integrity: i32,
        own_band: AtomicU32,
    }

    impl Shared {
        fn now_ms(&self) -> f64 {
            self.start.elapsed().as_secs_f64() * 1000.0
        }

        fn lock_gate(&self) -> MutexGuard<'_, SharedState> {
            match self.gate.lock() {
                Ok(guard) => guard,
                Err(poison) => poison.into_inner(),
            }
        }
    }

    fn load_get_window_band() -> Option<GetWindowBandFn> {
        let user32_name = to_wide_nul("user32.dll");
        // SAFETY: `user32.dll` is already linked and stays mapped for the lifetime of the process.
        let module = unsafe { GetModuleHandleW(user32_name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: Queries the private `user32!GetWindowBand` export with a NUL-terminated name.
        let proc_ptr = unsafe { GetProcAddress(module, c"GetWindowBand".as_ptr()) };
        if proc_ptr.is_null() {
            return None;
        }
        // SAFETY: `GetWindowBand` in `user32.dll` has signature `BOOL WINAPI (HWND, PDWORD)`.
        let func = unsafe { core::mem::transmute::<*mut c_void, GetWindowBandFn>(proc_ptr) };
        Some(func)
    }

    fn window_band(hwnd: Handle, get_band: Option<GetWindowBandFn>) -> Option<u32> {
        let func = get_band?;
        let mut band = 0u32;
        // SAFETY: `func` matches `BOOL WINAPI GetWindowBand(HWND, PDWORD)`.
        if unsafe { func(hwnd, &raw mut band) } == 0 {
            None
        } else {
            Some(band)
        }
    }

    fn is_visible_uncloaked(hwnd: Handle) -> bool {
        // SAFETY: Queries visibility of a window handle returned by Win32 enumeration/lookup.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let cb_attr = u32::try_from(size_of::<u32>()).unwrap_or(4);
        // SAFETY: Writes the 4-byte `DWMWA_CLOAKED` bitmask into `cloaked`.
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast::<c_void>(),
                cb_attr,
            )
        };
        !(hr == 0 && cloaked != 0)
    }

    fn window_contains_point(hwnd: Handle, pt: Point) -> bool {
        let mut bounds = Rect::default();
        // SAFETY: `bounds` is a valid stack `RECT`.
        if unsafe { GetWindowRect(hwnd, &raw mut bounds) } == 0 || bounds.is_empty() {
            return false;
        }
        // SAFETY: `bounds` is initialized above.
        unsafe { PtInRect(&raw const bounds, pt) != 0 }
    }

    fn window_intersects(hwnd: Handle, region: Rect) -> bool {
        let mut bounds = Rect::default();
        // SAFETY: `bounds` is a valid stack `RECT`.
        if unsafe { GetWindowRect(hwnd, &raw mut bounds) } == 0 || bounds.is_empty() {
            return false;
        }
        let mut overlap = Rect::default();
        // SAFETY: All three pointers reference valid stack `RECT` values.
        unsafe { IntersectRect(&raw mut overlap, &raw const bounds, &raw const region) != 0 }
    }

    /// Returns `true` when a higher-band Windows shell surface (Start, Search, Notification Center,
    /// Quick Settings, Task View, Task Manager, etc.) covers `pt` above our `ZBID_DESKTOP` overlay.
    fn is_occluded_by_higher_band(
        pt: Point,
        own_hwnd: Handle,
        own_band: Option<u32>,
        get_band: Option<GetWindowBandFn>,
        shell_classes: &[Vec<u16>],
    ) -> bool {
        // SAFETY: Skips our WS_EX_TRANSPARENT overlay and returns the topmost hit window handle.
        let hit = unsafe { WindowFromPoint(pt) };
        if !hit.is_null() {
            // SAFETY: Resolves the top-level ancestor window for `hit`.
            let root = unsafe { GetAncestor(hit, GA_ROOT) };
            if !root.is_null()
                && root != own_hwnd
                && is_visible_uncloaked(root)
                && let (Some(mine), Some(theirs)) = (own_band, window_band(root, get_band))
                && theirs > mine
            {
                return true;
            }
        }

        // `FindWindowExW` crosses Z-order bands (unlike `EnumWindows`), catching Start/Search CoreWindows.
        shell_classes.iter().any(|cls| {
            let mut current: Handle = ptr::null_mut();
            loop {
                // SAFETY: `cls` is NUL-terminated UTF-16; NULL window title matches any title.
                let found =
                    unsafe { FindWindowExW(ptr::null_mut(), current, cls.as_ptr(), ptr::null()) };
                if found.is_null() {
                    return false;
                }
                current = found;
                if found == own_hwnd || !is_visible_uncloaked(found) {
                    continue;
                }
                // Skip click-through input hosts (e.g. TextInputHost CoreWindow).
                // SAFETY: Queries extended style flags on the live window handle.
                let ex_style = unsafe { GetWindowLongW(found, GWL_EXSTYLE) }.cast_unsigned();
                if (ex_style & WS_EX_TRANSPARENT) != 0 || !window_contains_point(found, pt) {
                    continue;
                }
                match (own_band, window_band(found, get_band)) {
                    (Some(mine), Some(theirs)) if theirs > mine => return true,
                    (None, _) | (_, None) => return true,
                    _ => {}
                }
            }
        })
    }

    /// Window procedure for the click-through overlay and raw mouse sink.
    ///
    /// # Safety
    /// Must only be invoked by Windows as the registered `WNDCLASSW` callback.
    unsafe extern "system" fn wnd_proc(
        hwnd: Handle,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        let shell_msg = SHELL_HOOK_MSG.load(Ordering::Acquire);
        if shell_msg != 0
            && usize::try_from(msg).ok() == Some(shell_msg)
            && (w_param & 0x7FFF) == HSHELL_WINDOWACTIVATED
        {
            RECHECK_FRONT.store(true, Ordering::Release);
            signal_mouse_wake();
            return 0;
        }
        match msg {
            WM_INPUT => {
                if raw_mouse_moved(l_param) {
                    signal_mouse_wake();
                }
            }
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
                MON_STALE.store(true, Ordering::Release);
                SPRITES_STALE.store(true, Ordering::Release);
            }
            WM_ENDSESSION if w_param != 0 && BLANK_ACTIVE.load(Ordering::Acquire) => {
                reload_cursors();
                set_blank(false);
            }
            WM_DESTROY => {
                // SAFETY: Posts WM_QUIT to exit the owning render thread's loop.
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            _ => {}
        }
        // SAFETY: Forwarding unhandled messages (including WM_INPUT cleanup) preserves OS behavior.
        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    fn signal_mouse_wake() {
        let raw_addr = MOUSE_WAKE_HANDLE.load(Ordering::Acquire);
        if raw_addr != 0 {
            let handle = ptr::without_provenance_mut::<c_void>(raw_addr);
            // SAFETY: Valid only while `Shared` lives; cleared before `Shared` drops.
            if unsafe { SetEvent(handle) } == 0 {
                // Best-effort event signal.
            }
        }
    }

    fn raw_mouse_moved(l_param: isize) -> bool {
        let h_raw = ptr::without_provenance_mut::<c_void>(l_param.cast_unsigned());
        let (Ok(header_sz), Ok(mut buf_sz)) = (
            u32::try_from(size_of::<RawInputHeader>()),
            u32::try_from(size_of::<RawInput>()),
        ) else {
            return false;
        };
        let mut raw = RawInput {
            header: RawInputHeader {
                kind: 0,
                size: 0,
                device: ptr::null_mut(),
                w_param: 0,
            },
            mouse: RawMouse {
                flags: 0,
                pad: 0,
                buttons: 0,
                raw_buttons: 0,
                last_x: 0,
                last_y: 0,
                extra_information: 0,
            },
        };
        // SAFETY: `raw` is properly sized and aligned for mouse `RAWINPUT` payloads.
        let read = unsafe {
            GetRawInputData(
                h_raw,
                RID_INPUT,
                (&raw mut raw).cast::<c_void>(),
                &raw mut buf_sz,
                header_sz,
            )
        };
        read != u32::MAX
            && raw.header.kind == RIM_TYPEMOUSE
            && (raw.mouse.last_x != 0
                || raw.mouse.last_y != 0
                || (raw.mouse.flags & MOUSE_MOVE_ABSOLUTE) != 0)
    }

    /// Unhandled-exception guard so a crash never leaves the user with invisible system cursors.
    ///
    /// # Safety
    /// Registered via `SetUnhandledExceptionFilter` and invoked only by Windows SEH.
    unsafe extern "system" fn crash_filter(_info: *const c_void) -> i32 {
        if BLANK_ACTIVE.load(Ordering::Acquire) {
            reload_cursors();
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    fn reload_cursors() {
        // SAFETY: `SPI_SETCURSORS` takes 0 and NULL to reload the active Windows cursor scheme.
        if unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, ptr::null_mut(), 0) } == 0 {
            // Best-effort restore.
        }
    }

    fn set_blank(on: bool) {
        BLANK_ACTIVE.store(on, Ordering::SeqCst);
        let value = u32::from(on);
        let subkey = to_wide_nul("Software\\LIMB");
        let name = to_wide_nul("CursorsHidden");
        let cb_data = u32::try_from(size_of::<u32>()).unwrap_or(4);
        // SAFETY: NUL-terminated UTF-16 strings and 4-byte REG_DWORD payload.
        let _status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                REG_DWORD,
                (&raw const value).cast::<c_void>(),
                cb_data,
            )
        };
    }

    fn read_blank_recovery_flag() -> bool {
        let mut value = 0u32;
        let mut cb_data = u32::try_from(size_of::<u32>()).unwrap_or(4);
        let subkey = to_wide_nul("Software\\LIMB");
        let name = to_wide_nul("CursorsHidden");
        // SAFETY: Reading a single REG_DWORD into stack variable `value`.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&raw mut value).cast::<c_void>(),
                &raw mut cb_data,
            )
        };
        status == ERROR_SUCCESS && value != 0
    }

    fn pointer_base_size() -> u32 {
        let mut value = 0u32;
        let mut cb_data = u32::try_from(size_of::<u32>()).unwrap_or(4);
        let subkey = to_wide_nul("Control Panel\\Cursors");
        let name = to_wide_nul("CursorBaseSize");
        // SAFETY: Reading a single REG_DWORD from HKCU into stack variable `value`.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&raw mut value).cast::<c_void>(),
                &raw mut cb_data,
            )
        };
        if status == ERROR_SUCCESS && (32..=256).contains(&value) {
            value
        } else {
            32
        }
    }

    fn monitor_refresh_hz(mon: Handle) -> i32 {
        let mut mi = MonitorInfoExW {
            cb_size: u32::try_from(size_of::<MonitorInfoExW>()).unwrap_or(0),
            monitor: Rect::default(),
            work: Rect::default(),
            flags: 0,
            device: [0; 32],
        };
        // SAFETY: `mi.cb_size` matches `sizeof(MONITORINFOEXW)` and `mon` is valid.
        if unsafe { GetMonitorInfoW(mon, &raw mut mi) } == 0 {
            return 60;
        }
        let mut dm = DevModeW {
            device_name: [0; 32],
            spec_version: 0,
            driver_version: 0,
            size: u16::try_from(size_of::<DevModeW>()).unwrap_or(0),
            driver_extra: 0,
            fields: 0,
            position: Point::default(),
            display_orientation: 0,
            display_fixed_output: 0,
            color: 0,
            duplex: 0,
            y_resolution: 0,
            tt_option: 0,
            collate: 0,
            form_name: [0; 32],
            log_pixels: 0,
            bits_per_pel: 0,
            pels_width: 0,
            pels_height: 0,
            display_flags: 0,
            display_frequency: 0,
            icm_method: 0,
            icm_intent: 0,
            media_type: 0,
            dither_type: 0,
            reserved1: 0,
            reserved2: 0,
            panning_width: 0,
            panning_height: 0,
        };
        // SAFETY: `mi.device` is NUL-terminated UTF-16 and `dm.size` equals `sizeof(DEVMODEW)`.
        let ok = unsafe {
            EnumDisplaySettingsW(mi.device.as_ptr(), ENUM_CURRENT_SETTINGS, &raw mut dm)
        };
        if ok != 0 && dm.display_frequency > 1 {
            i32::try_from(dm.display_frequency).unwrap_or(60)
        } else {
            60
        }
    }

    fn pixels_per_cm(mon: Handle, dpi: u32) -> f64 {
        let fallback = (f64::from(dpi) / 2.54).max(20.0);
        let mut mi = MonitorInfoExW {
            cb_size: u32::try_from(size_of::<MonitorInfoExW>()).unwrap_or(0),
            monitor: Rect::default(),
            work: Rect::default(),
            flags: 0,
            device: [0; 32],
        };
        // SAFETY: `mi.cb_size` matches `sizeof(MONITORINFOEXW)`.
        if unsafe { GetMonitorInfoW(mon, &raw mut mi) } == 0 {
            return fallback;
        }
        let driver = to_wide_nul("DISPLAY");
        // SAFETY: Queries physical monitor dimensions from GDI for `mi.device`.
        let dc = unsafe { CreateDCW(driver.as_ptr(), mi.device.as_ptr(), ptr::null(), ptr::null()) };
        if dc.is_null() {
            return fallback;
        }
        let _dc_guard = DropGuard::new(dc, |h| {
            // SAFETY: `h` was created by `CreateDCW`.
            if unsafe { DeleteDC(h) } == 0 {
                // Best-effort cleanup.
            }
        });
        // SAFETY: `dc` is a valid display DC.
        let mm = unsafe { GetDeviceCaps(dc, HORZSIZE) };
        // SAFETY: `dc` is a valid display DC.
        let px = unsafe { GetDeviceCaps(dc, HORZRES) };
        if (150..=2500).contains(&mm) && px >= 320 {
            f64::from(px) / (f64::from(mm) / 10.0)
        } else {
            fallback
        }
    }

    fn process_integrity(process: Handle) -> i32 {
        let mut token: Handle = ptr::null_mut();
        // SAFETY: Opens the target process token with `TOKEN_QUERY`.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) } == 0 {
            return -1;
        }
        let _token_guard = DropGuard::new(token, |tok| {
            // SAFETY: `tok` is owned by this scope.
            if unsafe { CloseHandle(tok) } == 0 {
                // Best-effort cleanup.
            }
        });

        let mut buf = [0u64; 12];
        let mut ret_len = 0u32;
        let buf_len = u32::try_from(size_of_val(&buf)).unwrap_or(0);
        // SAFETY: `buf` is 8-byte aligned and 96 bytes (>= TOKEN_MANDATORY_LABEL + SECURITY_MAX_SID_SIZE).
        let ok = unsafe {
            GetTokenInformation(
                token,
                TOKEN_INTEGRITY_LEVEL,
                buf.as_mut_ptr().cast::<c_void>(),
                buf_len,
                &raw mut ret_len,
            )
        };
        if ok == 0 {
            return -1;
        }
        // SAFETY: `GetTokenInformation` wrote a valid `TOKEN_MANDATORY_LABEL` at the start of `buf`.
        let label = unsafe { buf.as_ptr().cast::<TokenMandatoryLabel>().read() };
        if label.sid.is_null() {
            return -1;
        }
        // SAFETY: `label.sid` points inside `buf`, valid for the rest of this function.
        let count_ptr = unsafe { GetSidSubAuthorityCount(label.sid) };
        if count_ptr.is_null() {
            return -1;
        }
        // SAFETY: `count_ptr` points to the SID sub-authority count byte.
        let count = unsafe { *count_ptr };
        let Some(last_idx) = count.checked_sub(1) else {
            return -1;
        };
        // SAFETY: `last_idx < count`, so `GetSidSubAuthority` returns a valid pointer.
        let rid_ptr = unsafe { GetSidSubAuthority(label.sid, u32::from(last_idx)) };
        if rid_ptr.is_null() {
            return -1;
        }
        // SAFETY: Verified non-null above.
        i32::try_from(unsafe { *rid_ptr }).unwrap_or(-1)
    }

    fn higher_rights_foreground(hwnd: Handle, own_integrity: i32) -> bool {
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        // SAFETY: Reads owning process ID of the foreground window handle.
        if unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) } == 0 || pid == 0 {
            return false;
        }
        // SAFETY: Requests least-privilege query handle for integrity inspection.
        let proc_h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if proc_h.is_null() {
            return true;
        }
        let _proc_guard = DropGuard::new(proc_h, |h| {
            // SAFETY: `h` was opened by `OpenProcess`.
            if unsafe { CloseHandle(h) } == 0 {
                // Best-effort cleanup.
            }
        });
        let level = process_integrity(proc_h);
        level < 0 || level > own_integrity
    }

    struct TimerGuard {
        high: bool,
    }

    impl TimerGuard {
        const fn new() -> Self {
            Self { high: false }
        }

        fn set(&mut self, enable: bool) {
            if enable == self.high {
                return;
            }
            if enable {
                // SAFETY: Paired with `timeEndPeriod(1)` on disable or `Drop`.
                let _res = unsafe { timeBeginPeriod(1) };
            } else {
                // SAFETY: Matches previous `timeBeginPeriod(1)` call.
                let _res = unsafe { timeEndPeriod(1) };
            }
            self.high = enable;
        }
    }

    impl Drop for TimerGuard {
        fn drop(&mut self) {
            self.set(false);
        }
    }

    struct SamplerState {
        mon_rect: Rect,
        last_front: Handle,
        last_pt: Point,
        pointer_size: u32,
        main_dpi: u32,
        main_px_per_cm: f64,
        hide_px_per_cm: f64,
        last_move_ms: f64,
        last_fast_ms: f64,
        last_drawn_ms: f64,
        last_look_ms: f64,
        crossed_ms: Option<f64>,
        admin_front: bool,
        fast_enough: bool,
        occluded: bool,
    }

    impl SamplerState {
        fn new() -> Self {
            Self {
                mon_rect: Rect::default(),
                last_front: ptr::null_mut(),
                last_pt: Point {
                    x: i32::MIN,
                    y: i32::MIN,
                },
                pointer_size: 0,
                main_dpi: 96,
                main_px_per_cm: 0.0,
                hide_px_per_cm: 38.0,
                last_move_ms: 0.0,
                last_fast_ms: 0.0,
                last_drawn_ms: 0.0,
                last_look_ms: -1000.0,
                crossed_ms: None,
                admin_front: false,
                fast_enough: false,
                occluded: false,
            }
        }

        fn check_foreground(&mut self, now_ms: f64, own_integrity: i32) {
            let forced = RECHECK_FRONT.swap(false, Ordering::AcqRel);
            if forced || now_ms - self.last_look_ms >= 500.0 {
                self.last_look_ms = now_ms;
                // SAFETY: Returns the current foreground window handle or NULL.
                let front = unsafe { GetForegroundWindow() };
                if front != self.last_front {
                    self.last_front = front;
                    self.admin_front = higher_rights_foreground(front, own_integrity);
                }
            }
        }

        fn refresh_monitor(&mut self, pt: Point, stale: bool) -> u32 {
            // SAFETY: Valid flag `MONITOR_DEFAULTTONEAREST` returns a monitor handle.
            let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MonitorInfoExW {
                cb_size: u32::try_from(size_of::<MonitorInfoExW>()).unwrap_or(0),
                monitor: Rect::default(),
                work: Rect::default(),
                flags: 0,
                device: [0; 32],
            };
            // SAFETY: `mi.cb_size` matches `sizeof(MONITORINFOEXW)`.
            if unsafe { GetMonitorInfoW(mon, &raw mut mi) } != 0 {
                self.mon_rect = mi.monitor;
            }
            let mut dpi = 96u32;
            let mut dpi_vert = 96u32;
            // SAFETY: Writes monitor effective DPI into stack locals.
            let _hr =
                unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut dpi_vert) };
            if stale || self.pointer_size == 0 {
                self.pointer_size = pointer_base_size();
            }
            // SAFETY: Queries Windows' step-scaled base cursor width at this monitor's DPI.
            let base_cursor = unsafe { GetSystemMetricsForDpi(SM_CXCURSOR, dpi) };
            let base_u32 = u32::try_from(base_cursor).unwrap_or(32).max(16);
            let mon_cursor = self.pointer_size.saturating_mul(base_u32) / 32;

            let hz = monitor_refresh_hz(mon).max(1);
            if stale || self.main_px_per_cm <= 0.0 {
                // SAFETY: Returns the primary monitor handle.
                let main_mon = unsafe { MonitorFromPoint(Point::default(), MONITOR_DEFAULTTOPRIMARY) };
                let mut main_dpi = 96u32;
                let mut main_dpi_vert = 96u32;
                // SAFETY: Writes primary monitor effective DPI into stack locals.
                let _main_hr = unsafe {
                    GetDpiForMonitor(
                        main_mon,
                        MDT_EFFECTIVE_DPI,
                        &raw mut main_dpi,
                        &raw mut main_dpi_vert,
                    )
                };
                self.main_dpi = main_dpi.max(1);
                self.main_px_per_cm = pixels_per_cm(main_mon, self.main_dpi);
            }
            self.hide_px_per_cm = self.main_px_per_cm * f64::from(dpi) / f64::from(self.main_dpi);
            let half_frame_ms = (500 / hz).max(3);
            mon_cursor.clamp(16, MAX_CURSOR_DIM)
                | u32::from(u16::try_from(half_frame_ms).unwrap_or(7)) << 16
        }
    }

    fn sampler_loop(shared: &Shared, own_hwnd: SendHandle, get_band: Option<GetWindowBandFn>) {
        // SAFETY: Boosts sampling responsiveness so raw reports are processed promptly.
        let _prio = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        let shell_classes: Vec<Vec<u16>> = SHELL_OCCLUDER_CLASSES
            .iter()
            .map(|cls| to_wide_nul(cls))
            .collect();
        let mut st = SamplerState::new();
        let mut timer = TimerGuard::new();

        while !shared.stop.load(Ordering::Acquire) {
            let now_ms = shared.now_ms();
            st.check_foreground(now_ms, shared.own_integrity);

            let ci = query_cursor_info();
            let showing = ci.is_some();
            let stale = showing && MON_STALE.swap(false, Ordering::AcqRel);
            let mut resized = false;
            if let Some((_, pt)) = ci
                && (pt.x != st.last_pt.x || pt.y != st.last_pt.y)
            {
                if st.pointer_size != 0 && now_ms - st.last_move_ms >= 1000.0 {
                    let size = pointer_base_size();
                    resized = size != st.pointer_size;
                    st.pointer_size = size;
                }
                st.last_pt = pt;
            }

            let new_mon = if let Some((_, pt)) = ci {
                // SAFETY: `mon_rect` is a valid initialized `RECT`.
                stale || resized || unsafe { PtInRect(&raw const st.mon_rect, pt) } == 0
            } else {
                false
            };

            let mut mon_cursor = 32u32;
            if new_mon && let Some((_, pt)) = ci {
                let packed = st.refresh_monitor(pt, stale);
                mon_cursor = packed & 0xFFFF;
                let half_frame = i32::try_from(packed >> 16).unwrap_or(7);
                shared.mon_gap_ms.store(half_frame, Ordering::Release);
            }

            // Never hide the hardware cursor while a higher-band shell surface sits above our overlay.
            st.occluded = if HIDE_WHEN_FAST
                && let Some((_, pt)) = ci
            {
                let raw_band = shared.own_band.load(Ordering::Acquire);
                let own_band = (raw_band != 0).then_some(raw_band);
                is_occluded_by_higher_band(pt, own_hwnd.0, own_band, get_band, &shell_classes)
            } else {
                false
            };

            let hidden = update_shared_sample(shared, &mut st, ci, new_mon, mon_cursor);
            let after_ms = shared.now_ms();
            if after_ms - st.last_drawn_ms < TRAIL_MS + 40.0 || hidden {
                timer.set(true);
                let _wait = shared.mouse_wake.wait(if hidden { 2 } else { 10 });
            } else {
                timer.set(false);
                if st.fast_enough {
                    st.fast_enough = false;
                    shared.drawing.store(false, Ordering::Release);
                    st.crossed_ms = None;
                }
                let poll_ms = if st.admin_front {
                    if after_ms - st.last_move_ms < 1000.0 {
                        10
                    } else {
                        100
                    }
                } else {
                    INFINITE
                };
                let _wait = shared.mouse_wake.wait(poll_ms);
            }
        }
    }

    fn update_shared_sample(
        shared: &Shared,
        st: &mut SamplerState,
        ci: Option<(Handle, Point)>,
        new_mon: bool,
        mon_cursor: u32,
    ) -> bool {
        let mut guard = shared.lock_gate();
        let Some((h_cursor, pt)) = ci else {
            guard.cur_visible = false;
            guard.hist.clear();
            if guard.hide_wanted {
                guard.hide_wanted = false;
                shared.hide_changed.signal();
            }
            return false;
        };

        guard.cur_visible = true;
        if !BLANK_ACTIVE.load(Ordering::Acquire) {
            guard.cur_handle = SendHandle(h_cursor);
        }
        let changed = guard
            .hist
            .last()
            .is_none_or(|prev| prev.pos_x != pt.x || prev.pos_y != pt.y);

        let jumped = changed
            && guard.hist.last().is_some_and(|prev| {
                // SAFETY: Queries virtual desktop bounds for teleport rejection.
                let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
                // SAFETY: Queries virtual desktop bounds for teleport rejection.
                let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
                let dx = pt.x.saturating_sub(prev.pos_x).saturating_abs();
                let dy = pt.y.saturating_sub(prev.pos_y).saturating_abs();
                dx.saturating_mul(5) > vw.saturating_mul(2)
                    || dy.saturating_mul(5) > vh.saturating_mul(2)
            });

        if new_mon {
            guard.hist.clear();
            guard.mon_cursor = mon_cursor;
        } else if jumped {
            guard.hist.clear();
        }

        let now_ms = shared.now_ms();
        let sample = Sample {
            pos_x: pt.x,
            pos_y: pt.y,
            time_ms: now_ms,
        };
        if let Some(last) = guard.hist.last_mut()
            && changed
            && (now_ms - last.time_ms) < 1.0
        {
            *last = sample;
        } else if changed || guard.hist.last().is_none_or(|last| now_ms - last.time_ms >= 4.0) {
            if guard.hist.len() == MAX_SAMPLES {
                guard.hist.remove(0);
            }
            guard.hist.push(sample);
        }
        if changed {
            if now_ms - st.last_move_ms >= 1000.0 {
                st.last_look_ms = -1000.0;
            }
            st.last_move_ms = now_ms;
        }

        let mut drop_count = 0usize;
        while guard.hist.len().saturating_sub(drop_count) > 1 {
            let Some(oldest) = guard.hist.get(drop_count) else {
                break;
            };
            if now_ms - oldest.time_ms <= TRAIL_MS {
                break;
            }
            drop_count += 1;
        }
        if drop_count > 0 {
            let _drained = guard.hist.drain(0..drop_count);
        }

        evaluate_speed_and_hide(shared, st, &mut guard, now_ms, changed)
    }

    fn evaluate_speed_and_hide(
        shared: &Shared,
        st: &mut SamplerState,
        guard: &mut SharedState,
        now_ms: f64,
        changed: bool,
    ) -> bool {
        let (Some(first), Some(last)) = (guard.hist.first().copied(), guard.hist.last().copied())
        else {
            return false;
        };
        let dt = last.time_ms - first.time_ms;
        let mut recent_idx = guard.hist.len().saturating_sub(1);
        while recent_idx > 0 {
            let Some(candidate) = guard.hist.get(recent_idx.saturating_sub(1)) else {
                break;
            };
            if now_ms - candidate.time_ms > SHOW_WINDOW_MS {
                break;
            }
            recent_idx -= 1;
        }

        let mut path = 0.0f64;
        let mut recent_path = 0.0f64;
        for (idx, pair) in guard.hist.windows(2).enumerate() {
            let (Some(&prev), Some(&next)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let seg = dist_samples(prev, next);
            path += seg;
            if idx.saturating_add(1) > recent_idx {
                recent_path += seg;
            }
        }
        let speed = if dt >= 4.0 { path * 1000.0 / dt } else { 0.0 };
        let draw_at =
            f64::from(DRAW_SPEED_CM) * st.hide_px_per_cm * if st.fast_enough { 0.5 } else { 1.0 };
        let want_draw =
            guard.hist.len() > 1 && (DRAW_SPEED_CM == 0 || (dt >= 4.0 && speed >= draw_at));
        if want_draw == st.fast_enough || guard.hist.len() < 2 || DRAW_SPEED_CM == 0 {
            st.crossed_ms = None;
            st.fast_enough = want_draw;
        } else if let Some(since) = st.crossed_ms {
            if now_ms - since >= 16.0 {
                st.crossed_ms = None;
                st.fast_enough = want_draw;
            }
        } else {
            st.crossed_ms = Some(now_ms);
        }

        let occluded = st.occluded || shared.overlay_blocked.load(Ordering::Acquire);
        let was_hidden = guard.hide_wanted;
        if !HIDE_WHEN_FAST || shared.draw_failed.load(Ordering::Acquire) || occluded {
            guard.hide_wanted = false;
        } else if dt >= 8.0 {
            let hide_at = f64::from(HIDE_SPEED_CM) * st.hide_px_per_cm;
            let recent_t = guard
                .hist
                .get(recent_idx)
                .map_or(first.time_ms, |pt| pt.time_ms);
            let window_ms = now_ms - recent_t;
            let recent_speed = if window_ms >= 4.0 {
                recent_path * 1000.0 / window_ms
            } else {
                speed
            };
            if speed > hide_at {
                guard.hide_wanted = true;
                st.last_fast_ms = now_ms;
            } else if guard.hide_wanted
                && recent_speed < hide_at * 0.5
                && now_ms - st.last_fast_ms > HOLD_MS
            {
                guard.hide_wanted = false;
            }
        }
        if guard.hide_wanted && now_ms - st.last_move_ms > HOLD_MS + SHOW_WINDOW_MS {
            guard.hide_wanted = false;
        }
        if guard.hide_wanted != was_hidden {
            shared.hide_changed.signal();
        }
        let draw_now = st.fast_enough || guard.hide_wanted;
        shared.drawing.store(draw_now, Ordering::Release);
        if (changed || guard.hide_wanted != was_hidden) && draw_now {
            st.last_drawn_ms = now_ms;
            shared.moved.signal();
        }
        guard.hide_wanted
    }

    fn hider_loop(shared: &Shared) {
        let and_mask = [0xFFu8; 128];
        let xor_mask = [0u8; 128];

        while !shared.stop.load(Ordering::Acquire) {
            let (want, cur, picture_of) = {
                let guard = shared.lock_gate();
                (guard.hide_wanted, guard.cur_handle, guard.picture_of)
            };
            let is_blank = BLANK_ACTIVE.load(Ordering::Acquire);
            if want && !is_blank && !cur.is_null() && picture_of == cur {
                set_blank(true);
                for id in STATIC_CURSOR_IDS {
                    // SAFETY: Masks are 128 bytes each for a 32x32 1-bpp transparent cursor.
                    let blank = unsafe {
                        CreateCursor(
                            ptr::null_mut(),
                            0,
                            0,
                            32,
                            32,
                            and_mask.as_ptr(),
                            xor_mask.as_ptr(),
                        )
                    };
                    if !blank.is_null() {
                        // SAFETY: On success Windows takes ownership of `blank`; on failure destroy it.
                        if unsafe { SetSystemCursor(blank, id) } == 0 {
                            // SAFETY: `SetSystemCursor` failed, so we still own `blank`.
                            let _d = unsafe { DestroyCursor(blank) };
                        }
                    }
                }
            } else if !want && is_blank {
                reload_cursors();
                set_blank(false);
            }
            let _wait = shared.hide_changed.wait(INFINITE);
        }

        if BLANK_ACTIVE.load(Ordering::Acquire) {
            reload_cursors();
            set_blank(false);
        }
    }

    struct DibSurface {
        bitmap: Handle,
        bits: *mut u8,
        byte_len: usize,
    }

    impl DibSurface {
        fn create(hdc: Handle, width: i32, height: i32) -> Option<Self> {
            let w_usize = usize::try_from(width).ok()?;
            let h_usize = usize::try_from(height).ok()?;
            let byte_len = w_usize.checked_mul(h_usize)?.checked_mul(4)?;
            let header_size = u32::try_from(size_of::<BitmapInfoHeader>()).ok()?;
            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    size: header_size,
                    width,
                    height: -height,
                    planes: 1,
                    bit_count: 32,
                    compression: BI_RGB,
                    size_image: 0,
                    x_pels_per_meter: 0,
                    y_pels_per_meter: 0,
                    clr_used: 0,
                    clr_important: 0,
                },
                bmi_colors: [0],
            };
            let mut raw_bits: Handle = ptr::null_mut();
            // SAFETY: `bmi` is initialized; `raw_bits` receives the DIB pixel buffer.
            let bitmap = unsafe {
                CreateDIBSection(
                    hdc,
                    &raw const bmi,
                    DIB_RGB_COLORS,
                    &raw mut raw_bits,
                    ptr::null_mut(),
                    0,
                )
            };
            if bitmap.is_null() || raw_bits.is_null() {
                if !bitmap.is_null() {
                    // SAFETY: `bitmap` is not selected into any DC.
                    if unsafe { DeleteObject(bitmap) } == 0 {
                        // Best-effort cleanup.
                    }
                }
                return None;
            }
            Some(Self {
                bitmap,
                bits: raw_bits.cast::<u8>(),
                byte_len,
            })
        }

        fn as_bytes_mut(&mut self) -> &mut [u8] {
            // SAFETY: `CreateDIBSection` allocated `byte_len` contiguous bytes valid until `Drop`.
            unsafe { core::slice::from_raw_parts_mut(self.bits, self.byte_len) }
        }
    }

    impl Drop for DibSurface {
        fn drop(&mut self) {
            // SAFETY: Owner deselects this bitmap before dropping `DibSurface`.
            if unsafe { DeleteObject(self.bitmap) } == 0 {
                // Best-effort cleanup.
            }
        }
    }

    struct SpriteEntry {
        handle: Handle,
        size: u32,
        sprite: Sprite,
    }

    struct EmptyEntry {
        handle: Handle,
        time_ms: f64,
    }

    struct SpriteCache {
        entries: Vec<SpriteEntry>,
        empties: Vec<EmptyEntry>,
        last_sprite: Option<Sprite>,
        next_id: u32,
        black_buf: Vec<u8>,
        white_buf: Vec<u8>,
    }

    impl SpriteCache {
        fn new() -> Self {
            Self {
                entries: Vec::with_capacity(MAX_SPRITES),
                empties: Vec::with_capacity(MAX_SPRITES),
                last_sprite: None,
                next_id: 0,
                black_buf: Vec::new(),
                white_buf: Vec::new(),
            }
        }

        fn clear(&mut self) {
            self.entries.clear();
            self.empties.clear();
            self.last_sprite = None;
        }

        fn is_empty_cursor(&mut self, handle: Handle, now_ms: f64) -> bool {
            if let Some(pos) = self.empties.iter().position(|entry| entry.handle == handle) {
                let expired = self
                    .empties
                    .get(pos)
                    .is_some_and(|entry| now_ms - entry.time_ms >= 2000.0);
                if expired {
                    let _old = self.empties.swap_remove(pos);
                    return false;
                }
                return true;
            }
            false
        }

        fn get_or_grab(&mut self, handle: Handle, size: u32, now_ms: f64) -> Option<Sprite> {
            if let Some(entry) = self
                .entries
                .iter()
                .find(|entry| entry.handle == handle && entry.size == size)
            {
                return Some(entry.sprite.clone());
            }
            if self.is_empty_cursor(handle, now_ms) {
                return None;
            }
            let hidden_before = BLANK_ACTIVE.load(Ordering::Acquire);
            let (maybe_sprite, empty) = grab_cursor_sprite(
                handle,
                size,
                &mut self.next_id,
                &mut self.black_buf,
                &mut self.white_buf,
            );
            if let Some(sprite) = maybe_sprite
                && !BLANK_ACTIVE.load(Ordering::Acquire)
            {
                if self.entries.len() == MAX_SPRITES {
                    self.clear();
                }
                self.entries.push(SpriteEntry {
                    handle,
                    size,
                    sprite: sprite.clone(),
                });
                return Some(sprite);
            }
            if empty && !hidden_before && !BLANK_ACTIVE.load(Ordering::Acquire) {
                if self.empties.len() == MAX_SPRITES {
                    self.empties.clear();
                }
                self.empties.push(EmptyEntry {
                    handle,
                    time_ms: now_ms,
                });
            }
            None
        }
    }

    fn load_cursor_at_size(handle: Handle, size: i32) -> Handle {
        for (id, name) in STANDARD_CURSORS {
            let res_id = ptr::without_provenance::<u16>(usize::from(id));
            // SAFETY: Compares against the shared system cursor handle (not owned/destroyed).
            let std_h = unsafe { LoadCursorW(ptr::null_mut(), res_id) };
            if std_h != handle {
                continue;
            }
            let subkey = to_wide_nul("Control Panel\\Cursors");
            let value_name = to_wide_nul(name);
            let mut path = [0u16; 260];
            let mut cb_data = u32::try_from(size_of_val(&path)).unwrap_or(0);
            // SAFETY: Reads cursor scheme path into stack buffer `path`.
            let ok = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    value_name.as_ptr(),
                    RRF_RT_REG_SZ,
                    ptr::null_mut(),
                    path.as_mut_ptr().cast::<c_void>(),
                    &raw mut cb_data,
                )
            };
            let mut loaded = ptr::null_mut();
            if ok == ERROR_SUCCESS && path.first().copied().unwrap_or(0) != 0 {
                // SAFETY: Loads an owned cursor copy from the scheme file at the exact target size.
                loaded = unsafe {
                    LoadImageW(
                        ptr::null_mut(),
                        path.as_ptr(),
                        IMAGE_CURSOR,
                        size,
                        size,
                        LR_LOADFROMFILE,
                    )
                };
            }
            if loaded.is_null() {
                // SAFETY: Loads an owned cursor copy from Windows' built-in cursor resource.
                loaded = unsafe { LoadImageW(ptr::null_mut(), res_id, IMAGE_CURSOR, size, size, 0) };
            }
            if !loaded.is_null() {
                return loaded;
            }
            break;
        }
        // SAFETY: Creates an owned resized copy of a non-standard cursor handle.
        unsafe { CopyImage(handle, IMAGE_CURSOR, size, size, 0) }
    }

    fn inspect_cursor(handle: Handle) -> Option<(i32, i32, u32, u32)> {
        let mut info = IconInfo {
            f_icon: 0,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask: ptr::null_mut(),
            hbm_color: ptr::null_mut(),
        };
        // SAFETY: `handle` comes from `GetCursorInfo` or our owned resized copy.
        if unsafe { GetIconInfo(handle, &raw mut info) } == 0 {
            return None;
        }
        let _mask_guard = DropGuard::new(info.hbm_mask, |bm| {
            if !bm.is_null() {
                // SAFETY: `GetIconInfo` returns owned bitmaps callers must delete.
                if unsafe { DeleteObject(bm) } == 0 {
                    // Best-effort cleanup.
                }
            }
        });
        let _color_guard = DropGuard::new(info.hbm_color, |bm| {
            if !bm.is_null() {
                // SAFETY: `GetIconInfo` returns owned bitmaps callers must delete.
                if unsafe { DeleteObject(bm) } == 0 {
                    // Best-effort cleanup.
                }
            }
        });

        let target_bm = if info.hbm_color.is_null() {
            info.hbm_mask
        } else {
            info.hbm_color
        };
        if target_bm.is_null() {
            return None;
        }
        let mut bm = Bitmap {
            kind: 0,
            width: 0,
            height: 0,
            width_bytes: 0,
            planes: 0,
            bits_pixel: 0,
            bits: ptr::null_mut(),
        };
        let bm_bytes = i32::try_from(size_of::<Bitmap>()).ok()?;
        // SAFETY: `target_bm` is a valid non-null HBITMAP returned by `GetIconInfo`.
        if unsafe { GetObjectW(target_bm, bm_bytes, (&raw mut bm).cast::<c_void>()) } <= 0 {
            return None;
        }
        let logical_h = if info.hbm_color.is_null() {
            bm.height / 2
        } else {
            bm.height
        };
        Some((bm.width, logical_h, info.x_hotspot, info.y_hotspot))
    }

    fn grab_cursor_sprite(
        handle: Handle,
        target_size: u32,
        next_id: &mut u32,
        black_buf: &mut Vec<u8>,
        white_buf: &mut Vec<u8>,
    ) -> (Option<Sprite>, bool) {
        let clamped_size = target_size.clamp(16, MAX_CURSOR_DIM);
        let Ok(target_i32) = i32::try_from(clamped_size) else {
            return (None, false);
        };
        let Some((mut w, mut h, mut hx, mut hy)) = inspect_cursor(handle) else {
            return (None, false);
        };
        let sized = if w == target_i32 {
            ptr::null_mut()
        } else {
            load_cursor_at_size(handle, target_i32)
        };
        let _sized_guard = DropGuard::new(sized, |cur| {
            if !cur.is_null() {
                // SAFETY: `sized` is an owned cursor returned by `LoadImageW` or `CopyImage`.
                if unsafe { DestroyCursor(cur) } == 0 {
                    // Best-effort cleanup.
                }
            }
        });
        let draw_handle = if !sized.is_null()
            && let Some((sw, sh, shx, shy)) = inspect_cursor(sized)
        {
            w = sw;
            h = sh;
            hx = shx;
            hy = shy;
            sized
        } else {
            handle
        };
        let max_dim = i32::try_from(MAX_CURSOR_DIM).unwrap_or(256);
        if w <= 0 || h <= 0 || w > max_dim || h > max_dim {
            return (None, false);
        }

        // SAFETY: Creates a memory DC compatible with the primary screen format.
        let mem_dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        if mem_dc.is_null() {
            return (None, false);
        }
        let _dc_guard = DropGuard::new(mem_dc, |dc| {
            // SAFETY: `dc` is owned by this scope.
            if unsafe { DeleteDC(dc) } == 0 {
                // Best-effort cleanup.
            }
        });
        let Some(mut dib) = DibSurface::create(mem_dc, w, h) else {
            return (None, false);
        };
        // SAFETY: Both `mem_dc` and `dib.bitmap` are valid in this scope.
        let prev = unsafe { SelectObject(mem_dc, dib.bitmap) };
        if prev.is_null() {
            return (None, false);
        }
        let _restore = DropGuard::new(prev, |old| {
            // SAFETY: Restores original bitmap before `dib` and `mem_dc` drop.
            let _r = unsafe { SelectObject(mem_dc, old) };
        });

        dib.as_bytes_mut().fill(0x00);
        // SAFETY: `mem_dc` holds a valid `w x h` DIB selected above.
        if unsafe { DrawIconEx(mem_dc, 0, 0, draw_handle, w, h, 0, ptr::null_mut(), DI_NORMAL) }
            == 0
        {
            return (None, false);
        }
        // SAFETY: Flushes GDI drawing before reading DIB bytes directly.
        let _f1 = unsafe { GdiFlush() };
        black_buf.clear();
        black_buf.extend_from_slice(dib.as_bytes_mut());

        dib.as_bytes_mut().fill(0xFF);
        // SAFETY: `mem_dc` holds a valid `w x h` DIB selected above.
        if unsafe { DrawIconEx(mem_dc, 0, 0, draw_handle, w, h, 0, ptr::null_mut(), DI_NORMAL) }
            == 0
        {
            return (None, false);
        }
        // SAFETY: Flushes GDI drawing before reading DIB bytes directly.
        let _f2 = unsafe { GdiFlush() };
        white_buf.clear();
        white_buf.extend_from_slice(dib.as_bytes_mut());

        let mut pixels = Vec::new();
        let any_visible = extract_alpha_bgra(black_buf, white_buf, &mut pixels);
        if !any_visible {
            return (None, true);
        }
        let (Ok(wu), Ok(hu)) = (u32::try_from(w), u32::try_from(h)) else {
            return (None, false);
        };
        *next_id = next_id.wrapping_add(1).max(1);
        (
            Some(Sprite {
                id: *next_id,
                width: wu,
                height: hu,
                hot_x: hx.min(wu),
                hot_y: hy.min(hu),
                pixels,
            }),
            false,
        )
    }

    struct Overlay {
        hwnd: Handle,
        mem_dc: Handle,
        old_bitmap: Handle,
        surface: Option<DibSurface>,
        canvas_w: i32,
        canvas_h: i32,
        placed: bool,
        shown: bool,
        blocked_frames: u32,
        win: Rect,
        inked: Rect,
    }

    impl Overlay {
        fn create(class_name: &[u16], h_instance: Handle) -> Option<Self> {
            let title = to_wide_nul("");
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE;
            // SAFETY: Class was registered on this thread with `h_instance`.
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    h_instance,
                    ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                return None;
            }
            let hwnd_guard = DropGuard::new(hwnd, |w| {
                // SAFETY: Owned window handle created on this thread.
                if unsafe { DestroyWindow(w) } == 0 {
                    // Best-effort cleanup.
                }
            });
            // SAFETY: Creates a memory DC compatible with the primary screen format.
            let mem_dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
            if mem_dc.is_null() {
                return None;
            }
            let mem_guard = DropGuard::new(mem_dc, |dc| {
                // SAFETY: Owned memory DC created above.
                if unsafe { DeleteDC(dc) } == 0 {
                    // Best-effort cleanup.
                }
            });
            if !listen_to_mouse(hwnd, true) {
                return None;
            }
            let shell_name = to_wide_nul("SHELLHOOK");
            // SAFETY: Registers the standard shell hook window message.
            let shell_msg = unsafe { RegisterWindowMessageW(shell_name.as_ptr()) };
            if shell_msg != 0 {
                SHELL_HOOK_MSG.store(usize::try_from(shell_msg).unwrap_or(0), Ordering::Release);
            }
            // SAFETY: Registers `hwnd` to observe window activation events (including elevated apps).
            let _hook = unsafe { RegisterShellHookWindow(hwnd) };

            Some(Self {
                hwnd: DropGuard::dismiss(hwnd_guard),
                mem_dc: DropGuard::dismiss(mem_guard),
                old_bitmap: ptr::null_mut(),
                surface: None,
                canvas_w: 0,
                canvas_h: 0,
                placed: false,
                shown: false,
                blocked_frames: 0,
                win: Rect::default(),
                inked: Rect::default(),
            })
        }

        fn release_canvas(&mut self) {
            if self.surface.is_some() {
                // SAFETY: Deselect DIB before `self.surface` drops and deletes it.
                let _r = unsafe { SelectObject(self.mem_dc, self.old_bitmap) };
                self.surface = None;
                self.old_bitmap = ptr::null_mut();
            }
            self.canvas_w = 0;
            self.canvas_h = 0;
            self.inked = Rect::default();
        }

        fn ensure_canvas(&mut self, w: i32, h: i32) -> bool {
            if self.surface.is_some() && w <= self.canvas_w && h <= self.canvas_h {
                return true;
            }
            let nw = ((w.saturating_add(127)) / 128)
                .saturating_mul(128)
                .max(self.canvas_w);
            let nh = ((h.saturating_add(127)) / 128)
                .saturating_mul(128)
                .max(self.canvas_h);
            self.release_canvas();
            let Some(dib) = DibSurface::create(self.mem_dc, nw, nh) else {
                return false;
            };
            // SAFETY: Both `mem_dc` and `dib.bitmap` are valid and compatible.
            let old = unsafe { SelectObject(self.mem_dc, dib.bitmap) };
            if old.is_null() {
                return false;
            }
            self.old_bitmap = old;
            self.surface = Some(dib);
            self.canvas_w = nw;
            self.canvas_h = nh;
            true
        }

        fn wipe_inked(&mut self) {
            let inked = self.inked;
            let Ok(canvas_w) = usize::try_from(self.canvas_w) else {
                return;
            };
            let Some(dib) = self.surface.as_mut() else {
                return;
            };
            if inked.is_empty() {
                return;
            }
            let (Ok(top), Ok(bottom), Ok(left), Ok(right)) = (
                usize::try_from(inked.top.max(0)),
                usize::try_from(inked.bottom.max(0)),
                usize::try_from(inked.left.max(0)),
                usize::try_from(inked.right.max(0)),
            ) else {
                self.inked = Rect::default();
                return;
            };
            let stride = canvas_w.saturating_mul(4);
            let bytes = dib.as_bytes_mut();
            let row_len = right.saturating_sub(left).saturating_mul(4);
            for row in top..bottom {
                let start = row
                    .saturating_mul(stride)
                    .saturating_add(left.saturating_mul(4));
                if let Some(slice) = bytes.get_mut(start..start.saturating_add(row_len)) {
                    slice.fill(0);
                }
            }
            self.inked = Rect::default();
        }

        fn update_layered(&mut self, dirty: Option<Rect>) -> bool {
            let dst = Point {
                x: self.win.left,
                y: self.win.top,
            };
            let size = Size {
                cx: self.win.right.saturating_sub(self.win.left),
                cy: self.win.bottom.saturating_sub(self.win.top),
            };
            let src = Point { x: 0, y: 0 };
            let blend = BlendFunction {
                blend_op: AC_SRC_OVER,
                blend_flags: 0,
                source_constant_alpha: 255,
                alpha_format: AC_SRC_ALPHA,
            };
            let dirty_rect = dirty.unwrap_or_default();
            let dirty_ptr = if dirty.is_some() {
                &raw const dirty_rect
            } else {
                ptr::null()
            };
            let Ok(cb_size) = u32::try_from(size_of::<UpdateLayeredWindowInfo>()) else {
                return false;
            };
            let info = UpdateLayeredWindowInfo {
                cb_size,
                hdc_dst: ptr::null_mut(),
                ppt_dst: &raw const dst,
                psize: &raw const size,
                hdc_src: self.mem_dc,
                ppt_src: &raw const src,
                cr_key: 0,
                pblend: &raw const blend,
                dw_flags: ULW_ALPHA,
                prc_dirty: dirty_ptr,
            };
            // SAFETY: All pointers in `info` remain valid for the duration of the call.
            let ok = unsafe { UpdateLayeredWindowIndirect(self.hwnd, &raw const info) } != 0;
            if !ok {
                self.placed = false;
            }
            ok
        }

        fn show(&mut self, visible: bool) {
            if self.shown == visible {
                return;
            }
            let flags = SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOACTIVATE
                | if visible {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW | SWP_NOZORDER
                };
            // SAFETY: `self.hwnd` is owned by this thread; synchronous Z-order raise prevents lag.
            let _pos = unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
            self.shown = visible;
            if !visible {
                self.blocked_frames = 0;
            }
        }

        /// Re-raises above same-band popups/Taskbar; returns `true` if persistently blocked.
        fn raise_if_covered_in_band(&mut self) -> bool {
            let mut prev = self.hwnd;
            let mut covered = false;
            for _ in 0..16 {
                // SAFETY: Walks preceding Z-order siblings in our own window band.
                let next = unsafe { GetWindow(prev, GW_HWNDPREV) };
                if next.is_null() {
                    break;
                }
                prev = next;
                if is_visible_uncloaked(next) && window_intersects(next, self.win) {
                    covered = true;
                    break;
                }
            }
            if !covered {
                self.blocked_frames = 0;
                return false;
            }
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // SAFETY: Synchronously promotes our click-through overlay within its own band.
            let _raised = unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
            // SAFETY: Checks whether a protected sibling still sits ahead of our overlay.
            let top_after = unsafe { GetWindow(self.hwnd, GW_HWNDPREV) };
            let still_covered = !top_after.is_null()
                && is_visible_uncloaked(top_after)
                && window_intersects(top_after, self.win);
            if still_covered {
                self.blocked_frames = self.blocked_frames.saturating_add(1);
            } else {
                self.blocked_frames = 0;
            }
            self.blocked_frames >= 2
        }

        fn shrink(&mut self) {
            if !self.placed || self.surface.is_none() || self.shown {
                return;
            }
            self.wipe_inked();
            self.win.right = self.win.left.saturating_add(1);
            self.win.bottom = self.win.top.saturating_add(1);
            let _ok = self.update_layered(None);
        }

        fn paint(
            &mut self,
            scaled: &ScaledSprite,
            copies: &[CopyCmd],
            frame: Rect,
            anchor_pt: Point,
        ) -> (bool, bool) {
            let need_place = self.surface.is_none()
                || !self.placed
                || frame.left < self.win.left
                || frame.top < self.win.top
                || frame.right > self.win.right
                || frame.bottom > self.win.bottom;
            let prev_inked = self.inked;

            if need_place {
                // SAFETY: Queries monitor bounds enclosing `anchor_pt`.
                let mon = unsafe { MonitorFromPoint(anchor_pt, MONITOR_DEFAULTTONEAREST) };
                let mut mi = MonitorInfoExW {
                    cb_size: u32::try_from(size_of::<MonitorInfoExW>()).unwrap_or(0),
                    monitor: Rect::default(),
                    work: Rect::default(),
                    flags: 0,
                    device: [0; 32],
                };
                // SAFETY: `mi.cb_size` matches `sizeof(MONITORINFOEXW)`.
                if unsafe { GetMonitorInfoW(mon, &raw mut mi) } == 0 {
                    return (false, false);
                }
                let mut mon_rect = mi.monitor;
                let hw = mon_rect.right.saturating_sub(mon_rect.left) / 4;
                let hh = mon_rect.bottom.saturating_sub(mon_rect.top) / 4;
                let margin = i32::try_from(scaled.width.max(scaled.height)).unwrap_or(64);
                let mut target_win = Rect {
                    left: anchor_pt.x.saturating_sub(hw),
                    top: anchor_pt.y.saturating_sub(hh),
                    right: anchor_pt.x.saturating_add(hw),
                    bottom: anchor_pt.y.saturating_add(hh),
                };
                // SAFETY: Valid stack `RECT` pointers.
                unsafe {
                    let _inf = InflateRect(&raw mut mon_rect, margin, margin);
                    let _int =
                        IntersectRect(&raw mut target_win, &raw const target_win, &raw const mon_rect);
                    let _uni = UnionRect(&raw mut target_win, &raw const target_win, &raw const frame);
                }
                // Changing size on relocate forces Windows to commit position and pixels atomically.
                let same_size = self.placed
                    && target_win.right.saturating_sub(target_win.left)
                        == self.win.right.saturating_sub(self.win.left)
                    && target_win.bottom.saturating_sub(target_win.top)
                        == self.win.bottom.saturating_sub(self.win.top);
                if same_size {
                    target_win.right = target_win.right.saturating_add(1);
                }
                let win_w = target_win.right.saturating_sub(target_win.left);
                let win_h = target_win.bottom.saturating_sub(target_win.top);
                if !self.ensure_canvas(win_w, win_h) {
                    return (false, false);
                }
                self.win = target_win;
            }

            self.wipe_inked();
            let base_x = frame.left.saturating_sub(self.win.left);
            let base_y = frame.top.saturating_sub(self.win.top);
            let frame_w = frame.right.saturating_sub(frame.left);
            let frame_h = frame.bottom.saturating_sub(frame.top);
            let Ok(canvas_w) = usize::try_from(self.canvas_w) else {
                return (false, false);
            };
            if let Some(dib) = self.surface.as_mut() {
                blend_copies_into_bgra(
                    dib.as_bytes_mut(),
                    BlendTarget {
                        canvas_w,
                        frame_w,
                        frame_h,
                        base_x,
                        base_y,
                    },
                    scaled,
                    copies,
                );
            }
            let curr_ink = Rect {
                left: base_x,
                top: base_y,
                right: base_x.saturating_add(frame_w),
                bottom: base_y.saturating_add(frame_h),
            };
            let mut dirty = Rect::default();
            // SAFETY: Valid stack `RECT` pointers.
            let _u = unsafe { UnionRect(&raw mut dirty, &raw const prev_inked, &raw const curr_ink) };
            self.inked = curr_ink;
            if !self.update_layered(if need_place { None } else { Some(dirty) }) {
                return (false, false);
            }
            self.placed = true;
            self.show(true);
            let blocked = self.raise_if_covered_in_band();
            (true, blocked)
        }
    }

    impl Drop for Overlay {
        fn drop(&mut self) {
            self.show(false);
            self.shrink();
            // SAFETY: Deregister shell hook and raw input before destroying `hwnd`.
            unsafe {
                let _unhook = DeregisterShellHookWindow(self.hwnd);
            }
            let _off = listen_to_mouse(self.hwnd, false);
            self.release_canvas();
            // SAFETY: Owned handles created in `Overlay::create`.
            unsafe {
                if DeleteDC(self.mem_dc) == 0 {
                    // Best-effort cleanup.
                }
                if DestroyWindow(self.hwnd) == 0 {
                    // Best-effort cleanup.
                }
            }
        }
    }

    fn listen_to_mouse(hwnd: Handle, enable: bool) -> bool {
        let device = RawInputDevice {
            usage_page: 1,
            usage: 2,
            flags: if enable {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            target: if enable { hwnd } else { ptr::null_mut() },
        };
        let Ok(cb_size) = u32::try_from(size_of::<RawInputDevice>()) else {
            return false;
        };
        // SAFETY: Registers or removes the single mouse raw input sink device.
        unsafe { RegisterRawInputDevices(&raw const device, 1, cb_size) != 0 }
    }

    fn query_cursor_info() -> Option<(Handle, Point)> {
        let cb_size = u32::try_from(size_of::<CursorInfo>()).ok()?;
        let mut ci = CursorInfo {
            cb_size,
            flags: 0,
            h_cursor: ptr::null_mut(),
            pt_screen_pos: Point::default(),
        };
        // SAFETY: `cb_size` matches `sizeof(CURSORINFO)`.
        if unsafe { GetCursorInfo(&raw mut ci) } == 0 {
            return None;
        }
        if (ci.flags & CURSOR_SHOWING) == 0 || ci.h_cursor.is_null() {
            return None;
        }
        Some((ci.h_cursor, ci.pt_screen_pos))
    }

    fn render_frame(
        shared: &Shared,
        overlay: &mut Overlay,
        sprites: &mut SpriteCache,
        scaled: &mut ScaledSprite,
        samples_buf: &mut Vec<Sample>,
        copies_buf: &mut Vec<CopyCmd>,
    ) -> bool {
        let (visible, handle, size) = {
            let guard = shared.lock_gate();
            samples_buf.clear();
            samples_buf.extend_from_slice(&guard.hist);
            (guard.cur_visible, guard.cur_handle, guard.mon_cursor)
        };
        if !visible || samples_buf.len() < 2 || !shared.drawing.load(Ordering::Acquire) {
            overlay.show(false);
            shared.overlay_blocked.store(false, Ordering::Release);
            return false;
        }
        if SPRITES_STALE.swap(false, Ordering::AcqRel) && !BLANK_ACTIVE.load(Ordering::Acquire) {
            sprites.clear();
            *scaled = ScaledSprite::default();
        }
        let now_ms = shared.now_ms();
        let chosen = if BLANK_ACTIVE.load(Ordering::Acquire) {
            sprites.last_sprite.clone()
        } else {
            if sprites.is_empty_cursor(handle.0, now_ms) {
                overlay.show(false);
                shared.overlay_blocked.store(false, Ordering::Release);
                return false;
            }
            if let Some(grabbed) = sprites.get_or_grab(handle.0, size, now_ms) {
                sprites.last_sprite = Some(grabbed.clone());
                let mut guard = shared.lock_gate();
                if guard.picture_of != handle {
                    guard.picture_of = handle;
                    shared.hide_changed.signal();
                }
                Some(grabbed)
            } else {
                sprites.last_sprite.clone()
            }
        };
        let Some(sprite) = chosen else {
            overlay.show(false);
            shared.overlay_blocked.store(false, Ordering::Release);
            return false;
        };
        let Some((bounds, sw, sh)) = build_copies(samples_buf, now_ms, size, &sprite, copies_buf)
        else {
            overlay.show(false);
            shared.overlay_blocked.store(false, Ordering::Release);
            return false;
        };
        if !prepare_scaled_sprite(&sprite, sw, sh, scaled) {
            overlay.show(false);
            shared.overlay_blocked.store(false, Ordering::Release);
            return false;
        }
        let Some(last_pt) = samples_buf.last() else {
            overlay.show(false);
            shared.overlay_blocked.store(false, Ordering::Release);
            return false;
        };
        let frame = Rect {
            left: bounds.left,
            top: bounds.top,
            right: bounds.left.saturating_add(bounds.width),
            bottom: bounds.top.saturating_add(bounds.height),
        };
        let (ok, blocked) = overlay.paint(
            scaled,
            copies_buf,
            frame,
            Point {
                x: last_pt.pos_x,
                y: last_pt.pos_y,
            },
        );
        shared.draw_failed.store(!ok, Ordering::Release);
        shared.overlay_blocked.store(blocked, Ordering::Release);
        if blocked {
            let mut guard = shared.lock_gate();
            if guard.hide_wanted {
                guard.hide_wanted = false;
                shared.hide_changed.signal();
            }
        }
        if !ok {
            overlay.show(false);
        }
        ok
    }

    fn render_loop(shared: &Shared, overlay: &mut Overlay) {
        let mut sprites = SpriteCache::new();
        let mut scaled = ScaledSprite::default();
        let mut samples_buf = Vec::with_capacity(MAX_SAMPLES);
        let mut copies_buf = Vec::with_capacity(COPY_BUF);
        let mut last_draw_ms = -1000.0f64;
        let mut trimmed = true;
        let mut pending = false;

        let moved_handles = [shared.moved.raw()];
        while !shared.stop.load(Ordering::Acquire) {
            let gap_ms = f64::from(shared.mon_gap_ms.load(Ordering::Acquire).max(3));
            let wait_ms = gap_ms - (shared.now_ms() - last_draw_ms);
            let timeout = if pending || overlay.shown {
                if wait_ms > 0.0 {
                    u32::try_from(round_i32(wait_ms.ceil()).max(0)).unwrap_or(0)
                } else {
                    0
                }
            } else if trimmed {
                INFINITE
            } else {
                1500
            };
            // SAFETY: Waits for `moved` event or queued messages on the render thread.
            let res = unsafe {
                MsgWaitForMultipleObjects(1, moved_handles.as_ptr(), 0, timeout, QS_ALLINPUT)
            };
            if res == WAIT_OBJECT_0 + 1 {
                if !pump_messages() {
                    break;
                }
                continue;
            }
            if res == WAIT_OBJECT_0 {
                pending = true;
            }
            if !pending && !overlay.shown {
                overlay.shrink();
                overlay.release_canvas();
                scaled = ScaledSprite::default();
                trimmed = true;
                continue;
            }
            if shared.now_ms() - last_draw_ms < gap_ms {
                continue;
            }
            pending = false;
            if render_frame(
                shared,
                overlay,
                &mut sprites,
                &mut scaled,
                &mut samples_buf,
                &mut copies_buf,
            ) {
                last_draw_ms = shared.now_ms();
                trimmed = false;
            }
        }
    }

    fn pump_messages() -> bool {
        let mut msg = Msg {
            hwnd: ptr::null_mut(),
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: Point::default(),
        };
        // SAFETY: Drains all queued messages on the render thread.
        while unsafe { PeekMessageW(&raw mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                return false;
            }
            // SAFETY: `msg` was populated by `PeekMessageW`.
            unsafe {
                let _t = TranslateMessage(&raw const msg);
                let _d = DispatchMessageW(&raw const msg);
            }
        }
        true
    }

    struct Tray {
        hwnd: Handle,
        icon: Handle,
        owns_icon: bool,
    }

    impl Tray {
        fn create(h_instance: Handle) -> Option<Self> {
            let logo_icon = load_logo_icon();
            // SAFETY: Falls back to the shared stock icon if the embedded logo fails to load.
            let icon = logo_icon
                .unwrap_or_else(|| unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) });
            let class_name = to_wide_nul("LIMB_TrayIcon");
            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(tray_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: ptr::null_mut(),
                h_cursor: ptr::null_mut(),
                hbr_background: ptr::null_mut(),
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            // SAFETY: `wc` and `class_name` remain alive during registration.
            if unsafe { RegisterClassW(&raw const wc) } == 0 {
                return None;
            }
            let title = to_wide_nul("LIMB");
            // SAFETY: Class was registered above on this thread.
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    0,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    h_instance,
                    ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                return None;
            }
            let taskbar_name = to_wide_nul("TaskbarCreated");
            // SAFETY: Registers the shell's broadcast message for explorer restarts.
            let taskbar_msg = unsafe { RegisterWindowMessageW(taskbar_name.as_ptr()) };
            TASKBAR_CREATED_MSG.store(taskbar_msg, Ordering::Release);
            TRAY_ICON.store(icon.addr(), Ordering::Release);
            let tray = Self {
                hwnd,
                icon,
                owns_icon: logo_icon.is_some(),
            };
            if !add_tray_icon(hwnd, icon) {
                return None;
            }
            Some(tray)
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            remove_tray_icon(self.hwnd, self.icon);
            TASKBAR_CREATED_MSG.store(0, Ordering::Release);
            TRAY_ICON.store(0, Ordering::Release);
            if self.owns_icon {
                // SAFETY: Owned icon created in `load_logo_icon`.
                let _ = unsafe { DestroyIcon(self.icon) };
            }
            // SAFETY: Owned hidden window created in `Tray::create`.
            if unsafe { DestroyWindow(self.hwnd) } == 0 {
                // Best-effort cleanup.
            }
        }
    }

    /// Picks the ICO directory entry whose size best fits `target` pixels.
    fn pick_icon_image(ico: &[u8], target: u32) -> Option<&[u8]> {
        let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?);
        let mut best: Option<(u32, &[u8])> = None;
        for i in 0..usize::from(count) {
            let entry_start = i.saturating_mul(16).saturating_add(6);
            let Some(entry) = ico.get(entry_start..entry_start.saturating_add(16)) else {
                continue;
            };
            let raw_width = *entry.first()?;
            // ICO stores 256 as 0 in the single-byte width field.
            let width = if raw_width == 0 {
                256
            } else {
                u32::from(raw_width)
            };
            let size = u32::from_le_bytes(entry.get(8..12)?.try_into().ok()?);
            let offset = u32::from_le_bytes(entry.get(12..16)?.try_into().ok()?);
            let start = usize::try_from(offset).ok()?;
            let len = usize::try_from(size).ok()?;
            let data = ico.get(start..start.checked_add(len)?)?;
            let take = match best {
                None => true,
                Some((best_w, _)) => is_better_icon_size(best_w, width, target),
            };
            if take {
                best = Some((width, data));
            }
        }
        best.map(|(_, data)| data)
    }

    /// Smallest size at or above `target` wins; otherwise the largest available.
    fn is_better_icon_size(current: u32, candidate: u32, target: u32) -> bool {
        match (current >= target, candidate >= target) {
            (true, true) => candidate < current,
            (false, true) => true,
            (false, false) => candidate > current,
            (true, false) => false,
        }
    }

    fn load_logo_icon() -> Option<Handle> {
        // SAFETY: Queries the system small-icon size used by the notification area.
        let target = u32::try_from(unsafe { GetSystemMetrics(SM_CXSMICON) })
            .unwrap_or(32)
            .max(16);
        let data = pick_icon_image(LOGO_ICO, target)?;
        let size = u32::try_from(data.len()).ok()?;
        // SAFETY: `data` is one complete icon image within the embedded ICO file.
        let icon = unsafe {
            CreateIconFromResourceEx(data.as_ptr().cast_mut(), size, 1, 0x0003_0000, 0, 0, 0)
        };
        (!icon.is_null()).then_some(icon)
    }

    fn notify_data(hwnd: Handle, h_icon: Handle) -> NotifyIconDataW {
        let mut sz_tip = [0u16; 128];
        let title: Vec<u16> = "LIMB".encode_utf16().collect();
        if let Some(dst) = sz_tip.get_mut(..title.len()) {
            dst.copy_from_slice(&title);
        }
        NotifyIconDataW {
            cb_size: u32::try_from(size_of::<NotifyIconDataW>()).unwrap_or(0),
            hwnd,
            u_id: TRAY_ID,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_TRAY,
            h_icon,
            sz_tip,
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0u16; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0u16; 64],
            dw_info_flags: 0,
            guid_item: [0u8; 16],
            h_balloon_icon: ptr::null_mut(),
        }
    }

    fn add_tray_icon(hwnd: Handle, h_icon: Handle) -> bool {
        let data = notify_data(hwnd, h_icon);
        // SAFETY: `data` is an initialized NOTIFYICONDATAW with matching `cb_size`.
        unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) != 0 }
    }

    fn remove_tray_icon(hwnd: Handle, h_icon: Handle) {
        let data = notify_data(hwnd, h_icon);
        // SAFETY: Removes the icon associated with `hwnd`; absent icon is ignored.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
    }

    /// Window procedure for the hidden window that owns the tray icon and its menu.
    ///
    /// # Safety
    /// Must only be invoked by Windows as the registered `WNDCLASSW` callback.
    unsafe extern "system" fn tray_wnd_proc(
        hwnd: Handle,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        let taskbar_msg = TASKBAR_CREATED_MSG.load(Ordering::Acquire);
        let icon_addr = TRAY_ICON.load(Ordering::Acquire);
        if taskbar_msg != 0 && msg == taskbar_msg && icon_addr != 0 {
            let icon = ptr::without_provenance_mut(icon_addr);
            let _ = add_tray_icon(hwnd, icon);
            return 0;
        }
        if msg == WM_TRAY && usize::try_from(TRAY_ID).ok() == Some(w_param) {
            let event = l_param.cast_unsigned();
            if event == WM_CONTEXTMENU as usize
                || event == WM_RBUTTONUP as usize
                || event == WM_LBUTTONUP as usize
            {
                show_tray_menu(hwnd);
            }
            return 0;
        }
        // SAFETY: Forwarding unhandled messages preserves OS behavior.
        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    fn show_tray_menu(hwnd: Handle) {
        // SAFETY: Creates an unowned popup menu handle.
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let exit_text = to_wide_nul("Exit");
        // SAFETY: `menu` is valid and `exit_text` outlives the call.
        let appended = unsafe { AppendMenuW(menu, MF_STRING, 1, exit_text.as_ptr()) };
        let mut pt = Point::default();
        // SAFETY: `pt` is a valid out pointer.
        let got_pt = unsafe { GetCursorPos(&raw mut pt) };
        if appended != 0 && got_pt != 0 {
            // SAFETY: Foreground ownership lets the popup menu dismiss on outside click.
            let _ = unsafe { SetForegroundWindow(hwnd) };
            // SAFETY: `menu` is valid; TPM_RETURNCMD returns the selection directly.
            let cmd = unsafe {
                TrackPopupMenu(
                    menu,
                    TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    ptr::null(),
                )
            };
            // SAFETY: Posts WM_NULL to satisfy the documented menu-dismissal sequence.
            let _ = unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
            if cmd != 0 {
                // Exit is the only menu item, so any selection quits the message loop.
                // SAFETY: Posts WM_QUIT to exit the render thread's loop.
                unsafe { PostQuitMessage(0) };
            }
        }
        // SAFETY: `menu` was created above and is no longer used.
        let _ = unsafe { DestroyMenu(menu) };
    }

    fn acquire_single_instance() -> Option<Handle> {
        let name = to_wide_nul("Local\\LIMB_CursorMotionBlur_SingleInstance");
        // SAFETY: NUL-terminated UTF-16 mutex name.
        let mutex = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        // SAFETY: Checked immediately after `CreateMutexW`.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: Owned handle returned above.
            if unsafe { CloseHandle(mutex) } == 0 {
                // Best-effort cleanup.
            }
            return None;
        }
        Some(mutex)
    }

    fn register_autostart() {
        let Some(exe_wide) = current_exe_wide() else {
            return;
        };
        let quoted = quote_wide_path(&exe_wide);
        let subkey = to_wide_nul("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let value_name = to_wide_nul("LIMB");
        let Some(cb_data) = quoted
            .len()
            .checked_mul(2)
            .and_then(|bytes| u32::try_from(bytes).ok())
        else {
            return;
        };
        // SAFETY: Strings are NUL-terminated UTF-16 and `cb_data` matches byte length.
        let _status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value_name.as_ptr(),
                REG_SZ,
                quoted.as_ptr().cast::<c_void>(),
                cb_data,
            )
        };
    }

    fn current_exe_wide() -> Option<Vec<u16>> {
        let mut cap = 260usize;
        while cap <= 32_768 {
            let mut buf = vec![0u16; cap];
            let cap_u32 = u32::try_from(buf.len()).ok()?;
            // SAFETY: Null module queries the current executable path into `buf`.
            let written = unsafe { GetModuleFileNameW(ptr::null_mut(), buf.as_mut_ptr(), cap_u32) };
            if written == 0 {
                return None;
            }
            let written_usize = usize::try_from(written).ok()?;
            if written_usize < buf.len().saturating_sub(1) {
                buf.truncate(written_usize);
                return Some(buf);
            }
            cap = cap.checked_mul(2)?;
        }
        None
    }

    fn to_wide_nul(text: &str) -> Vec<u16> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        wide
    }
    fn disable_timer_throttling() {
        let throttling = PowerThrottlingState {
            version: POWER_THROTTLING_CURRENT_VERSION,
            control_mask: POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            state_mask: 0,
        };
        let throttle_bytes = u32::try_from(size_of::<PowerThrottlingState>()).unwrap_or(12);
        // SAFETY: Lets Windows 11 honor 1 ms timer resolution for this windowless background process.
        let _pt = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                (&raw const throttling).cast::<c_void>(),
                throttle_bytes,
            )
        };
    }

    pub(crate) fn run() {
        let Some(mutex) = acquire_single_instance() else {
            return;
        };
        let _mutex_guard = DropGuard::new(mutex, |handle| {
            // SAFETY: Owned for process lifetime.
            if unsafe { CloseHandle(handle) } == 0 {
                // Best-effort cleanup.
            }
        });

        // SAFETY: Must run before window creation or cursor queries for physical pixels.
        let _dpi = unsafe { SetProcessDpiAwarenessContext(DPI_AWARE_PER_MONITOR_V2) };
        if read_blank_recovery_flag() {
            reload_cursors();
            set_blank(false);
        }
        // SAFETY: Installs crash handler to restore system cursors on fatal exceptions.
        let prev_filter = unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
        let _filter_guard = DropGuard::new(prev_filter, |prev| {
            // SAFETY: Restores previous unhandled exception filter on clean shutdown.
            let _old = unsafe { SetUnhandledExceptionFilter(prev) };
        });

        disable_timer_throttling();
        register_autostart();

        let (Some(moved), Some(mouse_wake), Some(hide_changed)) =
            (Event::create(), Event::create(), Event::create())
        else {
            return;
        };
        let shared = Arc::new(Shared {
            start: Instant::now(),
            gate: Mutex::new(SharedState::new()),
            moved,
            mouse_wake,
            hide_changed,
            stop: AtomicBool::new(false),
            drawing: AtomicBool::new(false),
            draw_failed: AtomicBool::new(false),
            overlay_blocked: AtomicBool::new(false),
            mon_gap_ms: AtomicI32::new(7),
            // SAFETY: Queries own process integrity level to detect elevated foreground windows.
            own_integrity: process_integrity(unsafe { GetCurrentProcess() }),
            own_band: AtomicU32::new(0),
        });

        let class_name = to_wide_nul("LIMB_CursorBlurOverlay");
        // SAFETY: Null returns current executable `HINSTANCE`.
        let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: ptr::null_mut(),
            h_cursor: ptr::null_mut(),
            hbr_background: ptr::null_mut(),
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        // SAFETY: `wc` and `class_name` remain alive during registration.
        if unsafe { RegisterClassW(&raw const wc) } == 0 {
            return;
        }
        let _class_guard = DropGuard::new((), |()| {
            // SAFETY: `overlay` drops before this guard runs.
            let _u = unsafe { UnregisterClassW(class_name.as_ptr(), h_instance) };
        });

        let Some(mut overlay) = Overlay::create(&class_name, h_instance) else {
            return;
        };
        // Tray is optional: blur still runs if the shell rejects the icon.
        let _tray = Tray::create(h_instance);
        let get_band = load_get_window_band();
        let own_band = window_band(overlay.hwnd, get_band).unwrap_or(0);
        shared.own_band.store(own_band, Ordering::Release);
        let own_hwnd = SendHandle(overlay.hwnd);

        // SAFETY: Boosts render thread priority to match sampler responsiveness.
        let _prio = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        MOUSE_WAKE_HANDLE.store(shared.mouse_wake.raw().addr(), Ordering::Release);
        let _wake_clear = DropGuard::new((), |()| {
            MOUSE_WAKE_HANDLE.store(0, Ordering::Release);
        });

        let sampler_shared = Arc::clone(&shared);
        let sampler_thread =
            thread::Builder::new().spawn(move || sampler_loop(&sampler_shared, own_hwnd, get_band));
        let hider_shared = Arc::clone(&shared);
        let hider_thread = thread::Builder::new().spawn(move || hider_loop(&hider_shared));

        render_loop(&shared, &mut overlay);

        shared.stop.store(true, Ordering::Release);
        shared.mouse_wake.signal();
        shared.moved.signal();
        shared.hide_changed.signal();
        if let Ok(handle) = sampler_thread {
            let _j = handle.join();
        }
        if let Ok(handle) = hider_thread {
            let _j = handle.join();
        }
        if BLANK_ACTIVE.load(Ordering::Acquire) {
            reload_cursors();
            set_blank(false);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{LOGO_ICO, pick_icon_image};

        fn png_width(data: &[u8]) -> Option<u32> {
            let bytes: [u8; 4] = data.get(16..20)?.try_into().ok()?;
            Some(u32::from_be_bytes(bytes))
        }

        #[test]
        fn logo_ico_picks_matching_png_size() {
            for target in [16u32, 20, 24, 32, 48, 64, 256] {
                let data = pick_icon_image(LOGO_ICO, target);
                assert!(data.is_some());
                if let Some(data) = data {
                    assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
                    assert_eq!(png_width(data), Some(target));
                }
            }
            // Between sizes, round up to the next available image.
            assert_eq!(pick_icon_image(LOGO_ICO, 28).and_then(png_width), Some(32));
        }
    }
}

fn main() {
    win32::run();
}