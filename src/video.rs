//! Frames decoded straight from a video file by an FFmpeg child process.
//!
//! FFmpeg is run as an external program (found on `PATH`, or next to the screenshotter
//! binary) and streams raw RGB frames over a pipe, so no intermediate PNG files are written.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use ffmpeg_sidecar::child::FfmpegChild;
use ffmpeg_sidecar::command::{ffmpeg_is_installed, FfmpegCommand};
use ffmpeg_sidecar::event::{FfmpegEvent, LogLevel, OutputVideoFrame};
use ffmpeg_sidecar::iter::FfmpegIterator;
use image::RgbImage;

use crate::error::{Result, ScreenshotterError};
use crate::frames::{Frame, FrameError};

/// Iterates over a video sampled at a fixed rate, yielding frames in order.
///
/// Iterate to the end, then call [`VideoFrames::finish`] to learn whether FFmpeg succeeded.
/// Dropping the iterator early stops FFmpeg.
pub struct VideoFrames {
    child: FfmpegChild,
    events: FfmpegIterator,
    stem: String,
    fps: f64,
    index: usize,
    errors: RecentErrors,
    duration: Option<f64>,
}

/// How far decoding got, returned by [`VideoFrames::finish`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Completion {
    /// Seconds of video covered by the frames decoded.
    pub decoded: f64,
    /// Duration the file's metadata claims, if FFmpeg reported one.
    pub reported: Option<f64>,
    /// The sampling rate, which sets how close `decoded` can get to `reported`.
    pub fps: f64,
}

impl Completion {
    /// Seconds between the last frame decoded and the reported end of the video, when that
    /// is more than sampling can explain, as for a file that is still downloading.
    pub fn missing_seconds(&self) -> Option<f64> {
        let reported = self.reported?;
        let tolerance = (2.0 / self.fps).max(2.0);
        let missing = reported - self.decoded;
        (missing > tolerance).then_some(missing)
    }
}

impl VideoFrames {
    /// Starts FFmpeg on `path`, sampling `fps` frames per second of video.
    pub fn open(path: &Path, fps: f64) -> Result<Self> {
        if !ffmpeg_is_installed() {
            return Err(ScreenshotterError::Ffmpeg(
                "ffmpeg was not found on PATH or next to the screenshotter binary; \
                 install FFmpeg (e.g. `brew install ffmpeg` or `apt install ffmpeg`)"
                    .to_string(),
            ));
        }

        let mut child = FfmpegCommand::new()
            .hide_banner()
            .input(file_url(path)?)
            .args(["-an", "-sn", "-dn"])
            .filter(format!("fps={fps}"))
            .rawvideo()
            .spawn()?;
        let events = child
            .iter()
            .map_err(|e| ScreenshotterError::Ffmpeg(e.to_string()))?;

        Ok(Self {
            child,
            events,
            stem: output_stem(path),
            fps,
            index: 0,
            errors: RecentErrors::default(),
            duration: None,
        })
    }

    /// Waits for FFmpeg to exit and reports its error output if it failed, or how far
    /// decoding got if it succeeded.
    pub fn finish(mut self) -> Result<Completion> {
        let status = self.child.wait()?;
        if status.success() {
            return Ok(Completion {
                decoded: self.index as f64 / self.fps,
                reported: self.duration,
                fps: self.fps,
            });
        }
        Err(ScreenshotterError::Ffmpeg(format!(
            "ffmpeg failed ({status}){}",
            self.errors.summary()
        )))
    }

    fn frame_from(&mut self, raw: OutputVideoFrame) -> std::result::Result<Frame, FrameError> {
        let time = self.index as f64 / self.fps;
        let name = frame_name(&self.stem, time);
        self.index += 1;
        match RgbImage::from_raw(raw.width, raw.height, raw.data) {
            Some(image) => Ok(Frame {
                name,
                origin: None,
                time: Some(time),
                image,
            }),
            None => Err(FrameError {
                name,
                error: ScreenshotterError::Ffmpeg(format!(
                    "frame buffer does not match {}x{} {}",
                    raw.width, raw.height, raw.pix_fmt
                )),
            }),
        }
    }
}

impl Iterator for VideoFrames {
    type Item = std::result::Result<Frame, FrameError>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(event) = self.events.next() {
            match event {
                FfmpegEvent::OutputFrame(raw) => return Some(self.frame_from(raw)),
                FfmpegEvent::ParsedDuration(parsed) if parsed.input_index == 0 => {
                    self.duration = Some(parsed.duration);
                }
                FfmpegEvent::Error(message)
                | FfmpegEvent::Log(LogLevel::Error | LogLevel::Fatal, message) => {
                    self.errors.push(message);
                }
                _ => {}
            }
        }
        None
    }
}

impl Drop for VideoFrames {
    fn drop(&mut self) {
        // Harmless if FFmpeg has already exited; otherwise stops it so no process is leaked.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The last few error lines FFmpeg logged. A damaged file can produce thousands; the last
/// ones usually explain why FFmpeg gave up.
#[derive(Default)]
struct RecentErrors {
    lines: VecDeque<String>,
    dropped: usize,
}

impl RecentErrors {
    const KEPT: usize = 5;

    fn push(&mut self, line: String) {
        if self.lines.len() == Self::KEPT {
            self.lines.pop_front();
            self.dropped += 1;
        }
        self.lines.push_back(line);
    }

    /// `": line; line"`, noting how many earlier lines were dropped, or `""` if none.
    fn summary(&self) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let lines = Vec::from_iter(self.lines.iter().map(String::as_str)).join("; ");
        match self.dropped {
            0 => format!(": {lines}"),
            n => format!(": ({n} earlier error lines omitted) {lines}"),
        }
    }
}

/// Spells `path` as an FFmpeg `file:` URL. Given a bare name, FFmpeg treats anything before
/// a colon as a protocol, so `talk:1.mkv` would fail with "Protocol not found".
fn file_url(path: &Path) -> Result<OsString> {
    let mut url = OsString::from("file:");
    url.push(std::path::absolute(path)?);
    Ok(url)
}

/// Extensions of files that are still being downloaded.
const PARTIAL_EXTENSIONS: [&str; 4] = ["part", "ytdl", "tmp", "temp"];

/// The video's name without its extensions, used to prefix frame names. Besides the
/// container extension this drops partial-download suffixes and a yt-dlp format code, so
/// `talk [id].f401.mp4.part` gives `talk [id]`.
fn output_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut stem = name.as_str();
    while let Some((base, ext)) = split_extension(stem) {
        if !PARTIAL_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
            break;
        }
        stem = base;
    }
    if let Some((base, _container)) = split_extension(stem) {
        stem = base;
    }
    if let Some((base, ext)) = split_extension(stem) {
        let is_format_code =
            ext.len() > 1 && ext.starts_with('f') && ext[1..].bytes().all(|b| b.is_ascii_digit());
        if is_format_code {
            stem = base;
        }
    }
    if stem.is_empty() {
        "frame".to_string()
    } else {
        stem.to_string()
    }
}

/// Splits `name.ext` into `("name", "ext")`. A leading dot (`.hidden`) is not an extension.
fn split_extension(name: &str) -> Option<(&str, &str)> {
    name.rsplit_once('.').filter(|(base, _)| !base.is_empty())
}

/// Output name for a frame taken `seconds` into the video, e.g. `talk_00h01m23s500.png`.
/// Names sort in time order.
fn frame_name(stem: &str, seconds: f64) -> PathBuf {
    let millis = (seconds * 1000.0).round() as u64;
    let (hours, rest) = (millis / 3_600_000, millis % 3_600_000);
    let (minutes, rest) = (rest / 60_000, rest % 60_000);
    let (secs, millis) = (rest / 1000, rest % 1000);
    PathBuf::from(format!(
        "{stem}_{hours:02}h{minutes:02}m{secs:02}s{millis:03}.png"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_that_stops_early_is_reported_as_incomplete() {
        let completion = |decoded, reported, fps| Completion {
            decoded,
            reported,
            fps,
        };
        // Sampling at 1 fps can end up to a couple of seconds short of the end.
        assert_eq!(completion(59.0, Some(60.4), 1.0).missing_seconds(), None);
        assert_eq!(completion(60.0, None, 1.0).missing_seconds(), None);
        assert_eq!(
            completion(1796.0, Some(3619.0), 1.0).missing_seconds(),
            Some(1823.0)
        );
        // At 0.1 fps one sample covers 10 s, so 15 s short is still complete.
        assert_eq!(completion(50.0, Some(65.0), 0.1).missing_seconds(), None);
    }

    #[test]
    fn only_the_last_error_lines_are_kept() {
        let mut errors = RecentErrors::default();
        assert_eq!(errors.summary(), "");
        errors.push("a".into());
        errors.push("b".into());
        assert_eq!(errors.summary(), ": a; b");
        for i in 0..10 {
            errors.push(i.to_string());
        }
        assert_eq!(
            errors.summary(),
            ": (7 earlier error lines omitted) 5; 6; 7; 8; 9"
        );
    }

    #[test]
    fn paths_are_passed_as_absolute_file_urls() {
        let url = file_url(Path::new("talk:1.mkv")).unwrap();
        let expected = std::env::current_dir().unwrap().join("talk:1.mkv");
        assert_eq!(url, OsString::from(format!("file:{}", expected.display())));
    }

    #[test]
    fn stems_drop_container_partial_and_format_suffixes() {
        let stem = |name: &str| output_stem(Path::new(name));
        assert_eq!(stem("talk.mp4"), "talk");
        assert_eq!(stem("dir/talk.mkv"), "talk");
        assert_eq!(
            stem("talk [XJ351LOvpf0].f401.mp4.part"),
            "talk [XJ351LOvpf0]"
        );
        assert_eq!(stem("talk.webm.PART"), "talk");
        assert_eq!(stem("talk.final.mkv"), "talk.final");
        assert_eq!(stem("talk"), "talk");
        assert_eq!(stem(".hidden"), ".hidden");
        assert_eq!(stem(".mp4"), ".mp4");
    }

    #[test]
    fn frame_names_encode_the_timestamp() {
        assert_eq!(
            frame_name("talk", 0.0),
            PathBuf::from("talk_00h00m00s000.png")
        );
        assert_eq!(
            frame_name("talk", 83.5),
            PathBuf::from("talk_00h01m23s500.png")
        );
        assert_eq!(
            frame_name("talk", 3723.25),
            PathBuf::from("talk_01h02m03s250.png")
        );
    }

    #[test]
    fn frame_names_sort_in_time_order() {
        let mut names: Vec<_> = [9.0, 61.0, 10.0, 3600.0]
            .iter()
            .map(|&s| frame_name("v", s))
            .collect();
        names.sort();
        let expected: Vec<_> = [9.0, 10.0, 61.0, 3600.0]
            .iter()
            .map(|&s| frame_name("v", s))
            .collect();
        assert_eq!(names, expected);
    }
}
