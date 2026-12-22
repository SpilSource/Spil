use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use resvg::{tiny_skia, usvg};
use spil_model::asset::{AssetKind, MediaType};
use symphonia::core::formats::well_known::*;

use crate::{Error, MIB, TIMEOUT, audio, decode, worker};

const MAX_IMAGE: usize = 8 * MIB;
const MAX_SVG: usize = 256 * 1024;
const MAX_OUTPUT: u32 = 1024;
const MAX_FRAMES: usize = 128;

/// Identify allowlisted content. This does not establish that it decodes.
pub fn sniff(bytes: &[u8]) -> Result<MediaType, Error> {
    use infer::image::*;
    if bytes.len() > audio::MAX_BYTES {
        return Err(Error::Limit);
    }
    if let Some(format) = audio::container(bytes) {
        return match format {
            FORMAT_ID_WAVE => Ok(MediaType::Wav),
            FORMAT_ID_OGG => Ok(MediaType::Ogg),
            FORMAT_ID_MP3 => Ok(MediaType::Mp3),
            FORMAT_ID_FLAC => Ok(MediaType::Flac),
            _ => Err(Error::Invalid),
        };
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(MediaType::Png)
    } else if is_jpeg(bytes) {
        Ok(MediaType::Jpeg)
    } else if bytes.starts_with(b"RIFF") && is_webp(bytes) {
        Ok(MediaType::Webp)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Ok(MediaType::Gif)
    } else {
        svg_document(bytes)?;
        Ok(MediaType::Svg)
    }
}

/// Verify size, content, and decodability for the requested consumer.
pub fn validate(kind: AssetKind, bytes: &[u8]) -> Result<MediaType, Error> {
    let limit = match kind {
        AssetKind::Sound => audio::MAX_BYTES,
        AssetKind::Icon => MIB,
        AssetKind::Image => MAX_IMAGE,
    };
    if bytes.len() > limit {
        return Err(Error::Limit);
    }
    let media = sniff(bytes)?;
    if !kind.accepts(media) {
        return Err(Error::Invalid);
    }
    if kind == AssetKind::Sound {
        decode(bytes)?;
    } else {
        worker(bytes, TIMEOUT, move |bytes, _| {
            if media == MediaType::Svg {
                render_svg(&bytes, kind, 64)?;
            } else {
                raster(&bytes, kind, media)?;
            }
            Ok(())
        })?;
    }
    Ok(media)
}

/// Render a still PNG inside a `size`-pixel square, preserving aspect ratio.
pub fn png(bytes: &[u8], size: u32) -> Result<Vec<u8>, Error> {
    if bytes.len() > MAX_IMAGE || !(1..=MAX_OUTPUT).contains(&size) {
        return Err(Error::Limit);
    }
    let media = sniff(bytes)?;
    worker(bytes, TIMEOUT, move |bytes, _| {
        if media == MediaType::Svg {
            return render_svg(&bytes, AssetKind::Image, size)?
                .encode_png()
                .map_err(|_| Error::Invalid);
        }
        let image = raster(&bytes, AssetKind::Image, media)?;
        let mut output = Cursor::new(Vec::new());
        image
            .thumbnail(size, size)
            .write_to(&mut output, ImageFormat::Png)
            .map_err(|_| Error::Invalid)?;
        Ok(output.into_inner())
    })
}

fn dimensions(kind: AssetKind, width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Invalid);
    }
    if width.max(height) > 8192
        || (kind == AssetKind::Icon && (width.max(height) > 2048 || width * height > 4_000_000))
    {
        return Err(Error::Limit);
    }
    Ok(())
}

fn raster(bytes: &[u8], kind: AssetKind, media: MediaType) -> Result<DynamicImage, Error> {
    let format = match media {
        MediaType::Png => ImageFormat::Png,
        MediaType::Jpeg => ImageFormat::Jpeg,
        MediaType::Webp => ImageFormat::WebP,
        MediaType::Gif => ImageFormat::Gif,
        _ => return Err(Error::Invalid),
    };
    let mut limits = Limits::default();
    let side = if kind == AssetKind::Icon { 2048 } else { 8192 };
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(64 * MIB as u64);
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits.clone());
        reader
    };
    let image_error = |error| match error {
        image::ImageError::Limits(_) => Error::Limit,
        _ => Error::Invalid,
    };
    let (width, height) = reader().into_dimensions().map_err(image_error)?;
    dimensions(kind, width, height)?;
    match media {
        MediaType::Gif => gif_frames(bytes, width, height)?,
        MediaType::Webp => webp_frames(bytes)?,
        _ => {}
    }
    reader().decode().map_err(image_error)
}

// Walk container boundaries without decompressing any subsequent frames.
fn webp_frames(bytes: &[u8]) -> Result<(), Error> {
    let mut chunks = bytes.get(12..).ok_or(Error::Invalid)?;
    let mut frames = 0;
    while !chunks.is_empty() {
        let header = chunks.first_chunk::<8>().ok_or(Error::Invalid)?;
        if &header[..4] == b"ANMF" {
            frames += 1;
            if frames > MAX_FRAMES {
                return Err(Error::Limit);
            }
        }
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        chunks = chunks
            .get(8..)
            .and_then(|b| b.get(len..))
            .and_then(|b| b.get(len % 2..))
            .ok_or(Error::Invalid)?;
    }
    Ok(())
}

fn gif_frames(bytes: &[u8], width: u32, height: u32) -> Result<(), Error> {
    fn palette(flags: u8) -> usize {
        if flags & 0x80 == 0 {
            0
        } else {
            6 << (flags & 7)
        }
    }
    let header = bytes.first_chunk::<13>().ok_or(Error::Invalid)?;
    let mut rest = bytes
        .get(13 + palette(header[10])..)
        .ok_or(Error::Invalid)?;
    let mut frames = 0;
    loop {
        match rest.first() {
            Some(0x3b) if frames != 0 => return Ok(()),
            Some(0x21) => rest = rest.get(2..).ok_or(Error::Invalid)?,
            Some(0x2c) => {
                frames += 1;
                let info = rest.first_chunk::<10>().ok_or(Error::Invalid)?;
                let field = |i: usize| u32::from(u16::from_le_bytes([info[i], info[i + 1]]));
                if frames > MAX_FRAMES
                    || field(1) + field(5) > width
                    || field(3) + field(7) > height
                {
                    return Err(Error::Limit);
                }
                rest = rest.get(11 + palette(info[9])..).ok_or(Error::Invalid)?;
            }
            _ => return Err(Error::Invalid),
        }
        loop {
            let (&len, data) = rest.split_first().ok_or(Error::Invalid)?;
            rest = data.get(usize::from(len)..).ok_or(Error::Invalid)?;
            if len == 0 {
                break;
            }
        }
    }
}

fn svg_document(bytes: &[u8]) -> Result<roxmltree::Document<'_>, Error> {
    if bytes.len() > MAX_SVG {
        return Err(Error::Limit);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 4096,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|_| Error::Invalid)?;
    let root = doc.root_element().tag_name();
    if root.name() != "svg"
        || !matches!(root.namespace(), None | Some("http://www.w3.org/2000/svg"))
    {
        return Err(Error::Invalid);
    }
    Ok(doc)
}

fn render_svg(bytes: &[u8], kind: AssetKind, size: u32) -> Result<tiny_skia::Pixmap, Error> {
    let doc = svg_document(bytes)?;
    for node in doc.descendants().filter(|n| n.is_element()) {
        // Patterns and filters can allocate offscreen buffers unrelated to
        // the size of the output. Bound recursion before entering usvg.
        if matches!(node.tag_name().name(), "pattern" | "filter")
            || node.ancestors().nth(32).is_some()
        {
            return Err(Error::Limit);
        }
    }
    let options = usvg::Options {
        max_depth: 32,
        ..Default::default()
    };
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_xmltree(&doc, &options, &resolvers).map_err(|_| Error::Invalid)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    dimensions(kind, w.ceil() as u32, h.ceil() as u32)?;
    let scale = size as f32 / w.max(h);
    let mut pixmap = tiny_skia::Pixmap::new(
        ((w * scale).round() as u32).max(1),
        ((h * scale).round() as u32).max(1),
    )
    .ok_or(Error::Limit)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}
