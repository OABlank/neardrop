/// Light rounded tile with a dark “send” mark. No external image crate.
pub fn app_icon_rgba(size: u32) -> Vec<u8> {
    let s = size.max(16);
    let mut px = vec![0u8; (s * s * 4) as usize];
    let sf = s as f32;
    let margin = sf * 0.06;
    let radius = sf * 0.24;
    let x0 = sf * 0.32;
    let y0 = sf * 0.66;
    let x1 = sf * 0.70;
    let y1 = sf * 0.32;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let fx = dx / len;
    let fy = dy / len;
    let pxn = -fy;
    let pyn = fx;
    let shaft = sf * 0.075;
    let head = sf * 0.20;
    let dot = sf * 0.09;
    for y in 0..s {
        for x in 0..s {
            let xf = x as f32 + 0.5;
            let yf = y as f32 + 0.5;
            let tile = rounded_rect_coverage(xf, yf, margin, sf - margin, radius);
            let shaft_d = dist_to_segment(xf, yf, x0, y0, x1, y1);
            let shaft_c = smooth(shaft * 0.5 + 0.6 - shaft_d);
            let tipx = x1 + fx * head * 0.15;
            let tipy = y1 + fy * head * 0.15;
            let lx = x1 - fx * head * 0.75 + pxn * head * 0.55;
            let ly = y1 - fy * head * 0.75 + pyn * head * 0.55;
            let rx = x1 - fx * head * 0.75 - pxn * head * 0.55;
            let ry = y1 - fy * head * 0.75 - pyn * head * 0.55;
            let head_c = tri_coverage(xf, yf, tipx, tipy, lx, ly, rx, ry);
            let dot_d = ((xf - x0).powi(2) + (yf - y0).powi(2)).sqrt();
            let dot_c = smooth(dot + 0.6 - dot_d);
            let ink = (shaft_c.max(head_c).max(dot_c)).clamp(0.0, 1.0);
            let cover = tile;
            let i = ((y * s + x) * 4) as usize;
            // Composite ink (12,12,14) over tile (244,244,245).
            let bg = 244.0;
            let fg = 12.0;
            let v = bg + (fg - bg) * ink;
            px[i] = v as u8;
            px[i + 1] = v as u8;
            px[i + 2] = (v + ink * 2.0).min(255.0) as u8;
            px[i + 3] = (cover * 255.0) as u8;
        }
    }
    px
}

fn smooth(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn rounded_rect_coverage(x: f32, y: f32, min: f32, max: f32, r: f32) -> f32 {
    let cx = x.clamp(min + r, max - r);
    let cy = y.clamp(min + r, max - r);
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    smooth(r + 0.6 - d)
}

fn dist_to_segment(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0)
    };
    let qx = x0 + t * dx;
    let qy = y0 + t * dy;
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

fn tri_coverage(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let area = edge(ax, ay, bx, by, cx, cy);
    if area.abs() < 0.001 {
        return 0.0;
    }
    let w0 = edge(bx, by, cx, cy, px, py) / area;
    let w1 = edge(cx, cy, ax, ay, px, py) / area;
    let w2 = edge(ax, ay, bx, by, px, py) / area;
    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
        1.0
    } else {
        0.0
    }
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}
