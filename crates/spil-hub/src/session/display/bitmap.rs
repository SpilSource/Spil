use image::codecs::png::PngEncoder;
use image::{ImageEncoder, ImageFormat, Rgba, RgbaImage, imageops};
use spil_assets::Store;
use spil_model::asset::AssetKind;
use spil_protocol::render::Activity;
use spil_protocol::{AssetHash, ErrorObject, RichButton};

use super::{colour, glyphs, light};

type Ink = Rgba<u8>;

fn opaque([r, g, b]: [u8; 3]) -> Ink {
    Rgba([r, g, b, 255])
}

pub(super) fn render(
    button: &RichButton,
    w: u32,
    h: u32,
    store: &Store,
) -> Result<AssetHash, ErrorObject> {
    let status = light(button);
    let mut tile = RgbaImage::from_pixel(w, h, opaque(status));
    if w >= 5 && h >= 7 {
        let body = h - (h / 6).min(h - 7);
        let background = opaque(status.map(|channel| 17 + channel / 7));
        for row in tile.rows_mut().take(body as usize) {
            for pixel in row {
                *pixel = background;
            }
        }
        let muted = opaque([146, 150, 162]);
        let text = if button.available {
            opaque([243, 243, 247])
        } else {
            muted
        };
        let accent = if button.available {
            opaque(colour(button.tone))
        } else {
            muted
        };
        let label = button.label.trim();
        // Leave room between two lines of text and the feedback strip.
        let top = if label.is_empty() { body } else { body * 2 / 5 };
        let has_icon = button
            .icon
            .as_deref()
            .is_some_and(|name| draw_icon(&mut tile, name, top, accent, store));
        if !label.is_empty() {
            draw_label(&mut tile, label, if has_icon { top } else { 0 }, body, text);
        }
        // A shape as well as a colour identifies feedback on larger buttons.
        let mark = match (button.available, button.activity) {
            (false, _) => Some(([0, 0, 0, 62, 0, 0, 0], muted)),
            (_, Activity::Pending) => Some(([0, 0, 0, 73, 0, 0, 0], background)),
            (_, Activity::Done) => Some(([0, 1, 2, 68, 40, 16, 0], background)),
            (_, Activity::Failed) => Some(([0, 34, 20, 8, 20, 34, 0], background)),
            (_, Activity::Idle) => None,
        };
        if let Some((rows, ink)) = mark {
            let scale = w.min(h - body) / 7;
            if scale > 0 {
                let x = (w - scale * 7) / 2;
                let y = body + (h - body - scale * 7) / 2;
                stamp(&mut tile, (x, y), rows, 7, scale, ink);
            }
        }
    }

    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(&tile, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|_| ErrorObject::internal("could not encode button PNG"))?;
    store
        .put(&bytes)
        .map_err(|_| ErrorObject::internal("could not store button PNG"))
}

fn draw_icon(tile: &mut RgbaImage, name: &str, height: u32, ink: Ink, store: &Store) -> bool {
    let w = tile.width();
    let side = w.min(height);
    if side < 7 {
        return false;
    }
    if let Some(rows) = glyphs::icon(name) {
        let scale = side / 7;
        let origin = ((w - scale * 7) / 2, (height - scale * 7) / 2);
        stamp(tile, origin, rows, 7, scale, ink);
    } else if let Some(icon) = stored_icon(name, side, store) {
        let x = (w - icon.width()) / 2;
        let y = (height - icon.height()) / 2;
        imageops::overlay(tile, &icon, x.into(), y.into());
    } else {
        return false;
    }
    true
}

fn stored_icon(name: &str, side: u32, store: &Store) -> Option<RgbaImage> {
    let source = store.read(name.parse().ok()?).ok()?;
    // Apply the stricter icon limits before thumbnailing. Only the bounded
    // server-generated PNG goes through the in-process image reader here.
    spil_media::validate(AssetKind::Icon, &source).ok()?;
    let png = spil_media::png(&source, side).ok()?;
    Some(
        image::load_from_memory_with_format(&png, ImageFormat::Png)
            .ok()?
            .into_rgba8(),
    )
}

fn draw_label(tile: &mut RgbaImage, label: &str, top: u32, bottom: u32, ink: Ink) {
    // Even at 256px, three lines of 5×7 cells plus gaps fit just 126 characters.
    let chars: Vec<_> = label
        .chars()
        .take(127)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let width = tile.width();
    let height = bottom - top;
    let longest = chars
        .split(|c| *c == ' ')
        .map(<[char]>::len)
        .max()
        .unwrap_or(1) as u32;
    let max_scale = (width / (6 * longest - 1)).max(1).min(height / 7);
    for scale in (1..=max_scale).rev() {
        let cols = ((width / scale + 1) / 6) as usize;
        let rows = ((height / scale + 1) / 8).min(3);
        let mut rest = chars.as_slice();
        let mut lines = Vec::new();
        for _ in 0..rows {
            if rest.len() <= cols {
                lines.push(rest);
                rest = &[];
                break;
            }
            let end = rest[..=cols]
                .iter()
                .rposition(|c| *c == ' ')
                .unwrap_or(cols);
            lines.push(&rest[..end]);
            rest = &rest[end..];
            while let Some((' ', tail)) = rest.split_first() {
                rest = tail;
            }
            if rest.is_empty() {
                break;
            }
        }
        if !rest.is_empty() && scale > 1 {
            continue;
        }
        let mut y = top + (height - (8 * lines.len() as u32 - 1) * scale) / 2;
        for (i, line) in lines.iter().enumerate() {
            let mut x = (width - (6 * line.len() as u32 - 1) * scale) / 2;
            for (j, &c) in line.iter().enumerate() {
                let clipped =
                    !rest.is_empty() && i + 1 == lines.len() && j > 0 && j + 1 == line.len();
                let rows = glyphs::letter(if clipped { '…' } else { c });
                stamp(tile, (x, y), rows, 5, scale, ink);
                x += 6 * scale;
            }
            y += 8 * scale;
        }
        break;
    }
}

fn stamp(
    tile: &mut RgbaImage,
    (x, y): (u32, u32),
    rows: [u8; 7],
    width: u32,
    scale: u32,
    ink: Ink,
) {
    for (row, bits) in rows.into_iter().enumerate() {
        for col in 0..width {
            if bits & (1 << (width - col - 1)) != 0 {
                let left = x + col * scale;
                let top = y + row as u32 * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        tile.put_pixel(left + dx, top + dy, ink);
                    }
                }
            }
        }
    }
}
