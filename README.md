# Screenshotter

A Rust command-line tool that pulls the visually distinct frames out of a video: one PNG per
slide, scene or screen state, instead of thousands of near-identical frames.

## Overview

Screenshotter reads a video file directly (decoded by FFmpeg), or a directory of PNG frames
you extracted yourself. It walks the frames in order and keeps each frame that differs enough
from the last frame it kept, measured by Mean Squared Error (MSE).

## Algorithm

1. **Frame source**: a video is sampled at `--fps` frames per second (default 1); a directory
   is scanned recursively for `.png` files, processed in path order.
2. **MSE**: each frame is compared with the last kept frame:
   ```
   MSE = Σ[(R₂-R₁)² + (G₂-G₁)² + (B₂-B₁)²] / (3 × width × height)
   ```
   It ranges from 0 (identical) to 65025 (black versus white).
3. **Selection**: the first frame is always kept. A later frame is kept when its MSE is
   strictly greater than `--threshold`, or when its dimensions differ from the last kept
   frame's. A kept frame becomes the new reference.

Comparing against the last *kept* frame, rather than the previous frame, means gradual change
(a slow pan, a long fade, a scrolling page) accumulates until it crosses the threshold instead
of slipping through in small steps.

## Requirements

- Rust (to build).
- [FFmpeg](https://ffmpeg.org) for video input: the `ffmpeg` binary must be on `PATH` or next
  to the `screenshotter` binary (`brew install ffmpeg`, `apt install ffmpeg`). Directory
  input does not need it.

## Installation

```bash
git clone <repository-url>
cd screenshotter
cargo build --release
```

## Usage

```bash
screenshotter --input <video-or-directory> --output <directory> [options]
```

### Options
- `--input, -i`: a video file, or a directory of PNG frames
- `--output, -o`: directory for the unique frames (created if missing; must differ from the
  input directory)
- `--threshold, -t`: MSE threshold (default: 499.0)
- `--fps, -f`: frames per second to sample from a video, up to 1000 (default: 1; ignored for
  directories)
- `--workers, -w`: threads decoding PNG frames, at least 1 (default: CPU cores; ignored for
  videos, where FFmpeg manages its own threads)
- `--only-diagrams`: keep only frames that look drawn rather than filmed (see below)
- `--gif`: fold the kept frames of a slide that animates step by step into one GIF (see below)
- `--progress, -p`: print each saved frame and a progress line every 10 frames

### Examples
```bash
# Straight from a video
screenshotter -i talk.mp4 -o slides

# Sample twice per second, with progress
screenshotter -i talk.mp4 -o slides -f 2 -p

# From frames you extracted yourself
ffmpeg -i talk.mp4 -vf "fps=1" frames/frame_%04d.png
screenshotter -i frames -o slides -t 600
```

### Output
- **Video input**: frames are written as `<video-name>_HHhMMmSSsmmm.png`, the position in the
  video, e.g. `talk_00h12m30s000.png`. Names sort in time order. Partial-download suffixes
  (`.part`, `.ytdl`) and yt-dlp format codes (`.f401`) are dropped from the video name.
- **Directory input**: kept files are copied unchanged, at the same relative path as in the
  input directory (so `a/x.png` and `b/x.png` stay separate). If the output directory is
  inside the input directory, it is skipped when scanning.

With `--progress`:
```
Decoding 'talk.mp4' with FFmpeg at 1 fps
Using MSE threshold: 499
Saved: talk_00h00m00s000.png (first frame or dimensions changed)
Saved: talk_00h00m30s000.png (MSE: 18147.61)
Processing complete! Saved 2 unique frames to 'slides'
```

## Diagrams Only

`--only-diagrams` drops frames that look like camera footage before they are compared, so
only diagrams and slides are kept, and each is compared with the last kept diagram.

A frame counts as drawn when, on a 320-pixel-wide thumbnail, at least 40% of it is within 3
levels of its exact background colour and at least 85% of neighbouring pixels are identical.
Digitally drawn backgrounds meet both; camera shots, even of an object on a plain desk, have
lighting gradients and noise and meet neither. On an hour-long video mixing camera footage,
diagrams and screen captures, this rejected every camera shot and kept every box-and-arrow
diagram. Screen captures with a plain background (terminals, web pages, text slides) count
as drawn too; very dense diagrams, mostly filled with tables or text, may be missed.

```bash
screenshotter -i talk.mp4 -o diagrams --only-diagrams
```

## Animated Slides as GIFs

A slide that builds up step by step (boxes appearing, packets moving along a line) produces a
run of kept frames. With `--gif`, such a run is written as one looping GIF named after its
first frame (e.g. `talk_00h27m50s000.gif`) instead of one PNG per step. A kept frame that
starts nothing is saved as a single image as usual.

A kept frame joins the current GIF when at least 30% of the previous kept frame's drawn
content (pixels away from the background colour) is unchanged in it, and, for video, it comes
at most 10 s later. Animation steps keep their title, boxes and lines in place; a cut to
another slide does not. GIFs are scaled to at most 1280 px wide, show each step for 1 s and
hold the last for 3 s. On an hour-long talk with `--only-diagrams`, this folded 346 kept frames
into 52 GIFs (177 frames) and 169 single images.

```bash
screenshotter -i talk.mp4 -o slides --only-diagrams --gif
```

## Threshold Calibration

MSE values correlate with the magnitude of visual change:

- **100-300**: high sensitivity, captures subtle lighting changes
- **400-600**: balanced sensitivity for general content
- **700+**: low sensitivity, major scene changes only

## Error Handling

- A PNG that cannot be decoded is reported and skipped; the next frame is compared with the
  last kept frame. The run ends with a count of skipped frames.
- If FFmpeg is missing or cannot read the video, its error output is shown and the tool exits
  with status 1.

## Limitations

- **Perceptual accuracy**: MSE does not always match human perception; widespread small
  changes (noise, compression artefacts, colour grading) can score higher than a small but
  meaningful one.
- **Transitions**: fades and dissolves may produce extra frames partway through.
- **Directory input**: PNG only, processed in path order, so frame numbers must be
  zero-padded (`frame_0009.png` before `frame_0010.png`). Alpha is ignored.

## Development

```bash
cargo test     # unit and end-to-end tests; the video tests skip when FFmpeg is missing
cargo clippy --all-targets
```

## Author

Fernando Meyer <fm@pobox.com>
