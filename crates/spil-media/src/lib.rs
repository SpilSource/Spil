//! Bounded decoding for untrusted, in-memory assets.

use std::sync::{Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

mod audio;
pub use audio::{Audio, decode};
#[cfg(feature = "visual")]
mod visual;
#[cfg(feature = "visual")]
pub use visual::{png, sniff, validate};

const MIB: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid or unsupported media")]
    Invalid,
    #[error("media exceeds size, complexity or duration limit")]
    Limit,
    #[error("media worker failed")]
    Worker,
    #[error("media operation timed out")]
    Timeout,
}

// A timed-out thread cannot be forcibly stopped. Keep its slot until it exits,
// so repeated timeouts cannot leave an unbounded number of decoders running.
static SLOTS: Mutex<usize> = Mutex::new(4);
static AVAILABLE: Condvar = Condvar::new();

struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut slots) = SLOTS.lock() {
            *slots += 1;
            AVAILABLE.notify_one();
        }
    }
}

fn worker<T: Send + 'static>(
    bytes: &[u8],
    timeout: Duration,
    task: impl FnOnce(Vec<u8>, Instant) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let deadline = Instant::now() + timeout;
    let slots = SLOTS.lock().map_err(|_| Error::Worker)?;
    let (mut slots, _) = AVAILABLE
        .wait_timeout_while(slots, timeout, |free| *free == 0)
        .map_err(|_| Error::Worker)?;
    if *slots == 0 {
        return Err(Error::Timeout);
    }
    *slots -= 1;
    drop(slots);
    let slot = Slot;
    let input = bytes.to_vec();
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("spil-media".into())
        .stack_size(4 * MIB)
        .spawn(move || {
            let _slot = slot;
            let _ = send.send(task(input, deadline));
        })
        .map_err(|_| Error::Worker)?;
    receive
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|error| match error {
            mpsc::RecvTimeoutError::Disconnected => Error::Worker,
            mpsc::RecvTimeoutError::Timeout => Error::Timeout,
        })?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn worker_failures_are_contained() {
        let failed = worker::<()>(&[], Duration::from_secs(2), |_, _| {
            std::panic::resume_unwind(Box::new("decoder panic"))
        });
        assert!(matches!(failed, Err(Error::Worker)));
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let stalled = worker(&[], Duration::from_millis(20), move |_, _| {
            let _ = wait.recv();
            Ok(())
        });
        drop(release);
        assert!(matches!(stalled, Err(Error::Timeout)));
        assert!(worker(&[], Duration::from_secs(2), |_, _| Ok(())).is_ok());
    }

    fn wav(channels: u16, samples: &[i16]) -> Vec<u8> {
        let len = samples.len() as u32 * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + len).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        bytes.extend(channels.to_le_bytes());
        bytes.extend(8000_u32.to_le_bytes());
        bytes.extend((16000 * u32::from(channels)).to_le_bytes());
        bytes.extend((2 * channels).to_le_bytes());
        bytes.extend(b"\x10\0data");
        bytes.extend(len.to_le_bytes());
        bytes.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
        bytes
    }

    #[test]
    fn normalizes_mono_and_preserves_stereo_order() {
        let mono = decode(&wav(1, &[-16384, 8192]));
        assert!(mono.is_ok(), "{mono:?}");
        let mono = mono.unwrap();
        assert_eq!(mono.rate, 8000);
        assert_eq!(mono.stereo, [-0.5, -0.5, 0.25, 0.25]);
        assert_eq!(
            decode(&wav(2, &[-16384, 8192])).unwrap().stereo,
            [-0.5, 0.25]
        );
    }

    #[test]
    fn rejects_empty_invalid_oversized_and_long_audio() {
        assert!(matches!(
            decode(&vec![0; 10 * 1024 * 1024 + 1]),
            Err(Error::Limit)
        ));
        assert!(matches!(
            decode(&wav(1, &vec![0; 8000 * 60 + 1])),
            Err(Error::Limit)
        ));
        assert!(decode(&wav(1, &[])).is_err());
        assert!(decode(b"ID3bogus").is_err());
        assert!(decode(b"HTML").is_err());
    }

    #[test]
    fn rejects_fake_containers_and_nonfinite_pcm() {
        let mut bytes = wav(1, &[0, 0]);
        let mut fake = b"ID3\x03\0\0\0\0\0\0".to_vec();
        fake.extend(&bytes);
        assert!(decode(&fake).is_err());
        bytes[20] = 3;
        bytes[28..32].copy_from_slice(&32000_u32.to_le_bytes());
        bytes[32] = 4;
        bytes[34] = 32;
        bytes[44..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&bytes).is_err());
        assert!(matches!(decode(&wav(3, &[0; 3])), Err(Error::Limit)));
    }

    #[cfg(feature = "visual")]
    mod visual {
        use super::*;
        use image::{DynamicImage, ImageFormat};
        use spil_model::asset::{AssetKind, MediaType};
        use std::io::Cursor;

        const SVG: &[u8] = br#"<?xml version="1.0"?><!-- icon -->
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8">
            <path d="M0 0H8V8H0Z" fill="red"/>
        </svg>"#;

        fn raster(w: u32, h: u32, fmt: ImageFormat) -> Vec<u8> {
            let mut out = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(w, h)
                .write_to(&mut out, fmt)
                .unwrap();
            out.into_inner()
        }

        #[test]
        fn validates_audio_only_for_sound() {
            let bytes = wav(1, &[10]);
            assert!(matches!(
                validate(AssetKind::Sound, &bytes),
                Ok(MediaType::Wav)
            ));
            assert!(validate(AssetKind::Icon, &bytes).is_err());
            assert!(validate(AssetKind::Sound, &bytes[..12]).is_err());
            assert!(validate(AssetKind::Sound, SVG).is_err());
        }

        #[test]
        fn validates_complete_live_wav_segments_only() {
            for (channels, rate) in [(1, 8000_u32), (2, 48000)] {
                let mut bytes = wav(
                    channels,
                    &vec![123; (rate / 10) as usize * channels as usize],
                );
                bytes[24..28].copy_from_slice(&rate.to_le_bytes());
                bytes[28..32].copy_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes());
                assert!(matches!(
                    validate(AssetKind::Sound, &bytes),
                    Ok(MediaType::Wav)
                ));
                let sound = decode(&bytes).unwrap();
                assert_eq!(sound.rate, rate);
                assert_eq!(sound.stereo.len(), (rate / 10) as usize * 2);
                assert!(validate(AssetKind::Sound, &bytes[..bytes.len() - 1]).is_err());
                bytes.extend([1, 2, 3, 4]);
                assert!(validate(AssetKind::Sound, &bytes).is_err());
            }
            assert!(validate(AssetKind::Sound, &wav(1, &vec![0; 8000 * 60 + 1])).is_err());
        }

        #[test]
        fn decodes_allowed_rasters_and_resizes_as_png() {
            for (fmt, ty) in [
                (ImageFormat::Png, MediaType::Png),
                (ImageFormat::Jpeg, MediaType::Jpeg),
                (ImageFormat::WebP, MediaType::Webp),
                (ImageFormat::Gif, MediaType::Gif),
            ] {
                let bytes = raster(3, 3, fmt);
                assert!(matches!(sniff(&bytes), Ok(t) if t == ty));
                assert_eq!(validate(AssetKind::Icon, &bytes).unwrap(), ty);
                assert!(validate(AssetKind::Image, &bytes[..12]).is_err());
                let out = png(&bytes, 16).unwrap();
                assert_eq!(sniff(&out).unwrap(), MediaType::Png);
                assert_eq!(image::load_from_memory(&out).unwrap().width(), 16);
            }
        }

        #[test]
        fn rasterizes_svg_and_rejects_html() {
            assert!(matches!(validate(AssetKind::Icon, SVG), Ok(MediaType::Svg)));
            let out = image::load_from_memory(&png(SVG, 64).unwrap())
                .unwrap()
                .into_rgba8();
            assert_eq!(out.dimensions(), (64, 64));
            assert_eq!(out.get_pixel(32, 32).0, [255, 0, 0, 255]);
            assert!(sniff(b"<html><svg/></html>").is_err());
            assert!(png(SVG, 0).is_err());
            assert!(png(SVG, 1025).is_err());
        }

        #[test]
        fn enforces_visual_limits() {
            let wide = raster(2049, 1, ImageFormat::Png);
            assert!(matches!(
                validate(AssetKind::Icon, &wide),
                Err(Error::Limit)
            ));
            assert!(validate(AssetKind::Image, &wide).is_ok());
            assert!(validate(AssetKind::Image, &raster(8193, 1, ImageFormat::Png)).is_err());
            let mut padded = SVG.to_vec();
            padded.resize(256 * 1024 + 1, b' ');
            assert!(validate(AssetKind::Icon, &padded).is_err());
            let deep = format!("<svg>{}{}</svg>", "<g>".repeat(5000), "</g>".repeat(5000));
            assert!(png(deep.as_bytes(), 32).is_err());
        }

        #[test]
        fn svg_is_inert_and_cannot_expand_entities_or_patterns() {
            let markup = br#"<svg width="4" height="4" onload="alert('x')">
              <script>bad()</script><foreignObject><p>bad</p></foreignObject>
              <image width="4" height="4" href="file:///private/secret.png"/>
              <use href="https://invalid.example/a.svg#image"/>
            </svg>"#;
            let rendered = png(markup, 8);
            assert!(rendered.is_ok(), "{rendered:?}");
            let pixels = image::load_from_memory(&rendered.unwrap())
                .unwrap()
                .into_rgba8();
            assert!(pixels.pixels().all(|p| p[3] == 0));
            for doc in [
                r#"<!DOCTYPE svg [<!ENTITY x "test">]><svg>&x;</svg>"#,
                r#"<svg><pattern width="9999999" height="9999999"/></svg>"#,
                &format!("<svg>{}</svg>", "<path/>".repeat(5000)),
            ] {
                assert!(png(doc.as_bytes(), 16).is_err());
            }
        }

        #[test]
        fn renders_first_frame_and_caps_gif_frames() {
            let mut gif = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
                for red in [255, 0] {
                    encoder
                        .encode(&[red, 0, 0], 1, 1, image::ExtendedColorType::Rgb8)
                        .unwrap();
                }
            }
            let first = png(&gif, 1);
            assert!(first.is_ok());
            let pixels = image::load_from_memory(&first.unwrap())
                .unwrap()
                .into_rgb8();
            assert_eq!(pixels.get_pixel(0, 0).0, [255, 0, 0]);
            let mut flood = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut flood);
                for _ in 0..300 {
                    encoder
                        .encode(&[0; 3], 1, 1, image::ExtendedColorType::Rgb8)
                        .unwrap();
                }
            }
            assert!(matches!(
                validate(AssetKind::Image, &flood),
                Err(Error::Limit)
            ));
        }
    }
}
