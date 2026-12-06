// Renders the app icon PNG (1024x1024): a pink π on a dark squircle.
use ab_glyph::{Font, FontRef, PxScale, point};

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    let n = 1024u32;
    let f = n as f32;
    let bg = [0x16u8, 0x16, 0x1a];
    let pink = [0xffu8, 0x2e, 0x8a];
        let mut img = image::RgbaImage::new(n, n);

    // macOS-style rounded square, 4x supersampled edge
    let (m, r) = (f * 0.1, f * 0.185);
    let inside = |px: f32, py: f32| {
        if px < m || px > f - m || py < m || py > f - m { return false; }
        let cx = px.clamp(m + r, f - m - r);
        let cy = py.clamp(m + r, f - m - r);
        (px - cx).powi(2) + (py - cy).powi(2) <= r * r
    };
    for y in 0..n {
        for x in 0..n {
            let mut cov = 0.0;
            for sy in 0..4 { for sx in 0..4 {
                if inside(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0) { cov += 1.0 / 16.0; }
            }}
            if cov > 0.0 {
                img.put_pixel(x, y, image::Rgba([bg[0], bg[1], bg[2], (cov * 255.0) as u8]));
            }
        }
    }

    let blend = |img: &mut image::RgbaImage, x: u32, y: u32, c: [u8; 3], a: f32| {
        if x >= n || y >= n { return; }
        let p = img.get_pixel_mut(x, y);
        if p[3] == 0 { return; }
        for i in 0..3 { p[i] = (p[i] as f32 * (1.0 - a) + c[i] as f32 * a).round() as u8; }
    };

    // A single big pink π, optically centred.
    let data = std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc").expect("font");
    let font = FontRef::try_from_slice_and_index(&data, 1).expect("bold face");
    let scale = PxScale::from(f * 0.78);
    let glyph = font.glyph_id('\u{3c0}').with_scale_and_position(scale, point(0.0, 0.0));
    let o = font.outline_glyph(glyph).expect("pi glyph");
    let b = o.px_bounds();
    let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
    let ox = ((f - w) / 2.0).round() as i32;
    let oy = ((f - h) / 2.0 + f * 0.01).round() as i32;
    o.draw(|gx, gy, c| {
        blend(&mut img, (ox + gx as i32) as u32, (oy + gy as i32) as u32, pink, c);
    });
    img.save(out).unwrap();
}
