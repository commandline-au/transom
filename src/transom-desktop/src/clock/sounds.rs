//! The Clock's sounds (R16), made in code rather than shipped as files: a
//! few sine tones with envelopes are a few lines each, carry no licence
//! question, and cost no space in the image.
//!
//! Each is 16-bit mono at 48 kHz, two to three seconds long, beginning and
//! ending in silence, so it can be played over and over without a click.

use std::f32::consts::TAU;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

const RATE: u32 = 48_000;

/// The most times `play` repeats a sound in one go (about three minutes):
/// the file lives in memory (the runtime folder), so it is kept small.
pub const MAX_REPEAT: u32 = 60;

/// The sounds by name (as `clock.ini` names them), with the words the app
/// shows for them.
pub const NAMES: [(&str, &str); 4] = [("chimes", "Chimes"), ("beeps", "Beeps"), ("bell", "Bell"), ("gentle", "Gentle rise")];

/// A sound's samples (-1.0 .. 1.0), before scaling to 16 bits.
fn samples(name: &str) -> Vec<f32> {
    match name {
        "beeps" => beeps(),
        "bell" => bell(),
        "gentle" => gentle(),
        // Chimes, and the fallback for a name not known, so an alarm with
        // a mistyped sound still rings.
        _ => chimes(),
    }
}

fn buffer(seconds: f32) -> Vec<f32> {
    vec![0.0; (seconds * RATE as f32) as usize]
}

/// Adds a struck tone at `start` seconds: partials (frequency ratio,
/// loudness, how fast it dies away) over `base` Hz, with a 4 ms attack so
/// it doesn't click.
fn strike(buf: &mut [f32], start: f32, base: f32, partials: &[(f32, f32, f32)], loud: f32) {
    let from = (start * RATE as f32) as usize;
    for (i, s) in buf.iter_mut().enumerate().skip(from) {
        let t = (i - from) as f32 / RATE as f32;
        let attack = (t / 0.004).min(1.0);
        let mut v = 0.0;
        for &(ratio, amp, decay) in partials {
            v += amp * (TAU * base * ratio * t).sin() * (-t * decay).exp();
        }
        *s += loud * attack * v;
    }
}

/// Fades the last `seconds` to nothing, so the end meets the start.
fn fade_out(buf: &mut [f32], seconds: f32) {
    let n = ((seconds * RATE as f32) as usize).min(buf.len());
    let len = buf.len();
    for (k, s) in buf[len - n..].iter_mut().enumerate() {
        *s *= 1.0 - k as f32 / n as f32;
    }
}

/// Four soft bell notes, descending (E6, C6, A5, F5).
fn chimes() -> Vec<f32> {
    let mut b = buffer(2.6);
    let partials = [(1.0, 1.0, 2.2), (2.0, 0.35, 3.5), (3.0, 0.12, 5.0), (4.2, 0.05, 7.0)];
    for (i, f) in [1318.5, 1046.5, 880.0, 698.5].into_iter().enumerate() {
        strike(&mut b, i as f32 * 0.32, f, &partials, 0.5);
    }
    fade_out(&mut b, 0.4);
    b
}

/// Three 1 kHz beeps, then a rest.
fn beeps() -> Vec<f32> {
    let mut b = buffer(2.0);
    for k in 0..3 {
        let from = ((0.1 + k as f32 * 0.25) * RATE as f32) as usize;
        let len = (0.13 * RATE as f32) as usize;
        for j in 0..len {
            let t = j as f32 / RATE as f32;
            // 5 ms ramps at each end, so the edges don't click.
            let edge = (t / 0.005).min(1.0).min((len - j) as f32 / (0.005 * RATE as f32));
            b[from + j] = 0.7 * edge * (TAU * 1000.0 * t).sin();
        }
    }
    b
}

/// One struck church-style bell (C5 with its hum, tierce and quint), dying away.
fn bell() -> Vec<f32> {
    let mut b = buffer(3.0);
    let partials = [(0.5, 0.45, 0.9), (1.0, 1.0, 1.3), (1.19, 0.5, 1.8), (1.5, 0.35, 2.2), (2.0, 0.3, 2.8), (2.51, 0.15, 3.6), (3.01, 0.08, 4.5)];
    strike(&mut b, 0.02, 523.25, &partials, 0.4);
    fade_out(&mut b, 0.6);
    b
}

/// Three soft tones rising (C5, E5, G5), each swelling in slowly.
fn gentle() -> Vec<f32> {
    let mut b = buffer(2.8);
    for (i, f) in [523.25f32, 659.25, 783.99].into_iter().enumerate() {
        let from = ((0.05 + i as f32 * 0.8) * RATE as f32) as usize;
        let len = (0.9 * RATE as f32) as usize;
        for j in 0..len.min(b.len() - from) {
            let t = j as f32 / RATE as f32;
            // A raised-cosine swell: in slowly, out slowly.
            let env = 0.5 - 0.5 * (TAU * t / 0.9).cos();
            let v = (TAU * f * t).sin() + 0.15 * (TAU * 2.0 * f * t).sin();
            b[from + j] += 0.25 * (1.0 + i as f32 * 0.4) * env * v;
        }
    }
    b
}

/// A sound as a WAV file (16-bit mono, 48 kHz), its loudest point a little
/// below full scale.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn wav(name: &str) -> Vec<u8> {
    wav_repeated(name, 1)
}

fn wav_repeated(name: &str, repeat: u32) -> Vec<u8> {
    let s = samples(name);
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let scale = 0.8 * i16::MAX as f32 / peak;
    let pcm: Vec<u8> = s.iter().flat_map(|v| ((v * scale).round() as i16).to_le_bytes()).collect();
    let repeat = repeat.clamp(1, MAX_REPEAT) as usize;
    let data_len = (pcm.len() * repeat) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..repeat {
        out.extend_from_slice(&pcm);
    }
    out
}

/// Plays a sound `repeat` times in a row (at most `MAX_REPEAT`) with
/// PipeWire's `pw-play`, through the default output. The WAV is written to
/// `$XDG_RUNTIME_DIR` first. Kill the child to stop it. None if it couldn't
/// be started (no runtime folder or no pw-play).
pub fn play(name: &str, repeat: u32) -> Option<Child> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    let repeat = repeat.clamp(1, MAX_REPEAT);
    let known = NAMES.iter().any(|n| n.0 == name);
    let file = dir.join(format!("transom-clock-{}-{repeat}.wav", if known { name } else { "chimes" }));
    // Written beside and renamed: a pw-play already playing the old file
    // keeps it, and never reads half a new one.
    let tmp = file.with_extension(format!("wav.{}", std::process::id()));
    std::fs::write(&tmp, wav_repeated(name, repeat)).ok()?;
    std::fs::rename(&tmp, &file).ok()?;
    Command::new("pw-play").arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16le(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn u32le(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn every_sound_is_a_valid_wav() {
        for (name, _) in NAMES {
            let w = wav(name);
            assert_eq!(&w[0..4], b"RIFF", "{name}");
            assert_eq!(u32le(&w, 4) as usize, w.len() - 8);
            assert_eq!(&w[8..16], b"WAVEfmt ");
            assert_eq!(u16le(&w, 20), 1, "PCM");
            assert_eq!(u16le(&w, 22), 1, "mono");
            assert_eq!(u32le(&w, 24), 48_000);
            assert_eq!(u16le(&w, 34), 16);
            assert_eq!(&w[36..40], b"data");
            let data = u32le(&w, 40) as usize;
            assert_eq!(data, w.len() - 44);
            let secs = data as f32 / 2.0 / 48_000.0;
            assert!((1.9..=3.1).contains(&secs), "{name} lasts {secs} s");
            let pcm: Vec<i16> = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak > 16_000 && peak < 32_000, "{name} peaks at {peak}");
            // It starts and ends quietly, so it loops without a click.
            assert!(pcm[0].unsigned_abs() < 500 && pcm[pcm.len() - 1].unsigned_abs() < 500, "{name} doesn't loop cleanly");
        }
    }

    #[test]
    fn repeats_and_unknown_names() {
        let one = wav("bell");
        let three = wav_repeated("bell", 3);
        assert_eq!(three.len() - 44, (one.len() - 44) * 3);
        assert_eq!(&three[44..one.len()], &one[44..]);
        assert_eq!(wav("trumpet"), wav("chimes"));
        assert_eq!(wav_repeated("beeps", 1000).len() - 44, (wav("beeps").len() - 44) * MAX_REPEAT as usize);
    }
}
