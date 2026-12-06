// Renders the DMG window background: dark, pink arrow from the app to Applications.
// Usage: make_dmg_bg <out.png> <scale>   (scale 1 => 660x400, 2 => 1320x800)
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

const W: f32 = 660.0;
const H: f32 = 400.0;
// icon centres, in points (must match dmg_settings.py)
const APP_X: f32 = 170.0;
const APPS_X: f32 = 490.0;
const ICON_Y: f32 = 205.0;
// centre of Finder's label under each icon (icon_size 120, text_size 13)
const LABEL_Y: f32 = 284.0;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("output path");
    let s: f32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let (w, h) = ((W * s) as u32, (H * s) as u32);
    let bg = [0x10u8, 0x10, 0x13];
    let pink = [0xffu8, 0x2e, 0x8a];
    let text = [0xf4u8, 0xf4, 0xf6];
    let faint = [0x6cu8, 0x6c, 0x75];
    let mut img = image::RgbImage::from_pixel(w, h, image::Rgb(bg));

    let blend = |img: &mut image::RgbImage, x: i32, y: i32, c: [u8; 3], a: f32| {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || a <= 0.0 { return; }
        let p = img.get_pixel_mut(x as u32, y as u32);
        for i in 0..3 { p[i] = (p[i] as f32 * (1.0 - a) + c[i] as f32 * a).round() as u8; }
    };

    // Arrow: shaft (rounded) + triangular head, anti-aliased by 4x4 supersampling.
    let x0 = (APP_X + 92.0) * s;
    let x1 = (APPS_X - 92.0) * s;
    let y = ICON_Y * s;
    let th = 5.0 * s; // half thickness
    let head_len = 26.0 * s;
    let head_half = 18.0 * s;
    let inside = |px: f32, py: f32| -> bool {
        let shaft_end = x1 - head_len + 2.0 * s;
        // shaft with round start cap
        if px >= x0 && px <= shaft_end && (py - y).abs() <= th { return true; }
        if (px - x0).powi(2) + (py - y).powi(2) <= th * th { return true; }
        // head
        if px >= x1 - head_len && px <= x1 {
            let t = (x1 - px) / head_len; // 0 at tip, 1 at base
            return (py - y).abs() <= head_half * t;
        }
        false
    };
    for py in (y - head_half - 4.0) as i32..=(y + head_half + 4.0) as i32 {
        for px in (x0 - th - 2.0) as i32..=(x1 + 2.0) as i32 {
            let mut cov = 0.0;
            for sy in 0..4 { for sx in 0..4 {
                if inside(px as f32 + (sx as f32 + 0.5) / 4.0, py as f32 + (sy as f32 + 0.5) / 4.0) { cov += 1.0 / 16.0; }
            }}
            blend(&mut img, px, py, pink, cov);
        }
    }

    // Light pills behind Finder's icon labels (Finder draws them in black on custom backgrounds).
    let label_y = LABEL_Y * s;
    let pill_h = 22.0 * s;
    let r = pill_h / 2.0;
    let light = [0xe9u8, 0xe9, 0xee];
    for (cx, pw) in [(APP_X, 56.0), (APPS_X, 104.0)] {
        let (cx, pw) = (cx * s, pw * s);
        let (l, rr) = (cx - pw / 2.0, cx + pw / 2.0);
        for py in (label_y - r - 2.0) as i32..=(label_y + r + 2.0) as i32 {
            for px in (l - 2.0) as i32..=(rr + 2.0) as i32 {
                let mut cov = 0.0;
                for sy in 0..4 { for sx in 0..4 {
                    let (fx, fy) = (px as f32 + (sx as f32 + 0.5) / 4.0, py as f32 + (sy as f32 + 0.5) / 4.0);
                    let qx = fx.clamp(l + r, rr - r);
                    if (fx - qx).powi(2) + (fy - label_y).powi(2) <= r * r { cov += 1.0 / 16.0; }
                }}
                blend(&mut img, px, py, light, cov);
            }
        }
    }

    // Text
    let data = std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc").expect("font");
    let bold = FontRef::try_from_slice_and_index(&data, 1).expect("bold");
    let regular = FontRef::try_from_slice_and_index(&data, 0).expect("regular");
    let draw = |img: &mut image::RgbImage, font: &FontRef, size: f32, baseline_y: f32, runs: &[(&str, [u8; 3])]| {
        let scale = PxScale::from(size * s);
        let sf = font.as_scaled(scale);
        let total: f32 = runs.iter().flat_map(|(t, _)| t.chars()).map(|c| sf.h_advance(font.glyph_id(c))).sum();
        let mut x = (w as f32 - total) / 2.0;
        for (t, col) in runs {
            for c in t.chars() {
                let g = font.glyph_id(c).with_scale_and_position(scale, point(x, baseline_y * s));
                if let Some(o) = font.outline_glyph(g) {
                    let b = o.px_bounds();
                    o.draw(|gx, gy, a| blend(img, b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, *col, a));
                }
                x += sf.h_advance(font.glyph_id(c));
            }
        }
    };
    draw(&mut img, &bold, 26.0, 72.0, &[("Drag ", text), ("fi", text), ("π", pink), (" to Applications", text)]);
    draw(&mut img, &regular, 12.0, 362.0, &[("First launch: right-click fiπ in Applications, then choose Open", faint)]);
    draw(&mut img, &regular, 11.0, 381.0, &[("Unofficial player for FIP · not affiliated with Radio France", faint)]);

    img.save(out).unwrap();
}
