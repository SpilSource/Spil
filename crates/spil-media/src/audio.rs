use std::io::Cursor;
use std::time::Instant;

use symphonia::core::{
    common::Limit,
    formats::{FormatId, TrackType, well_known::*},
    io::MediaSourceStream,
    meta::MetadataOptions,
};
use symphonia::default::{get_codecs, get_probe};

use crate::{Error, MIB, TIMEOUT, worker};

pub(super) const MAX_BYTES: usize = 10 * MIB;
const MAX_SECONDS: usize = 60;
const MAX_RATE: u32 = 96_000;

#[derive(Debug)]
pub struct Audio {
    /// Interleaved left/right frames in [-1, 1]. Mono is duplicated.
    pub stereo: Vec<f32>,
    /// Source frames per second.
    pub rate: u32,
}

pub(super) fn container(bytes: &[u8]) -> Option<FormatId> {
    use infer::audio::*;
    if is_wav(bytes) {
        Some(FORMAT_ID_WAVE)
    } else if is_ogg(bytes) {
        Some(FORMAT_ID_OGG)
    } else if is_flac(bytes) {
        Some(FORMAT_ID_FLAC)
    } else if is_mp3(bytes) || matches!(bytes, [0xff, 0xfa | 0xe2 | 0xe3, _, ..]) {
        Some(FORMAT_ID_MP3)
    } else {
        None
    }
}

/// Decode up to 60 seconds of mono or stereo audio on a dedicated worker.
pub fn decode(bytes: &[u8]) -> Result<Audio, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    let expected = container(bytes).ok_or(Error::Invalid)?;
    worker(bytes, TIMEOUT, move |bytes, deadline| {
        decode_inner(bytes, expected, deadline)
    })
}

fn decode_inner(bytes: Vec<u8>, expected: FormatId, deadline: Instant) -> Result<Audio, Error> {
    if expected == FORMAT_ID_WAVE {
        check_wave(&bytes)?;
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let metadata = MetadataOptions::default()
        .limit_visual_bytes(Limit::Maximum(0))
        .limit_tag_bytes(Limit::Maximum(4096));
    let mut format = get_probe()
        .probe(&Default::default(), stream, Default::default(), metadata)
        .map_err(|_| Error::Invalid)?;
    // The probe can skip ID3 tags and scan for a different container.
    if format.format_info().format != expected {
        return Err(Error::Invalid);
    }
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::Invalid)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(Error::Invalid)?;
    let rate = params.sample_rate.ok_or(Error::Invalid)?;
    let channels = params.channels.as_ref().ok_or(Error::Invalid)?.count();
    if !(1..=MAX_RATE).contains(&rate)
        || !(1..=2).contains(&channels)
        || params.max_frames_per_packet.is_some_and(|n| n > 65_536)
    {
        return Err(Error::Limit);
    }
    let max_frames = rate as usize * MAX_SECONDS;
    if track.num_frames.is_some_and(|n| n > max_frames as u64) {
        return Err(Error::Limit);
    }
    let mut decoder = get_codecs()
        .make_audio_decoder(params, &Default::default())
        .map_err(|_| Error::Invalid)?;
    let mut stereo = Vec::new();
    let mut samples = Vec::<f32>::new();
    while let Some(packet) = format.next_packet().map_err(|_| Error::Invalid)? {
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        if packet.track_id != track_id {
            continue;
        }
        let buffer = decoder.decode(&packet).map_err(|_| Error::Invalid)?;
        if buffer.spec().rate() != rate || buffer.spec().channels().count() != channels {
            return Err(Error::Invalid);
        }
        if buffer.frames() > max_frames - stereo.len() / 2 {
            return Err(Error::Limit);
        }
        samples.resize(buffer.samples_interleaved(), 0.0);
        buffer.copy_to_slice_interleaved(&mut samples);
        for sample in &mut samples {
            if !sample.is_finite() {
                return Err(Error::Invalid);
            }
            *sample = sample.clamp(-1.0, 1.0);
        }
        if channels == 1 {
            stereo.extend(samples.iter().flat_map(|&s| [s, s]));
        } else {
            stereo.extend_from_slice(&samples);
        }
    }
    if stereo.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(Audio { stereo, rate })
}

// Symphonia can return the complete packets of a truncated RIFF stream. Live
// segments must be self-contained, including padding on odd-length chunks.
fn check_wave(bytes: &[u8]) -> Result<(), Error> {
    fn size(header: &[u8; 8]) -> usize {
        u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize
    }
    let (header, body) = bytes.split_first_chunk::<8>().ok_or(Error::Invalid)?;
    if size(header) != body.len() {
        return Err(Error::Invalid);
    }
    let mut chunks = body.strip_prefix(b"WAVE").ok_or(Error::Invalid)?;
    while !chunks.is_empty() {
        let (header, rest) = chunks.split_first_chunk::<8>().ok_or(Error::Invalid)?;
        let len = size(header);
        chunks = rest
            .get(len..)
            .and_then(|b| b.get(len % 2..))
            .ok_or(Error::Invalid)?;
    }
    Ok(())
}
