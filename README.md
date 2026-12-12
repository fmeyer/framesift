# Framesift

A Rust command-line tool that pulls the visually distinct frames out of a video: one PNG per
slide, scene or screen state, instead of thousands of near-identical frames.

## Overview

Framesift reads a video file directly (decoded by FFmpeg), or a directory of PNG frames
you extracted yourself. It walks the frames in order and keeps each frame that differs enough
from the last frame it kept, measured by a combination of changed area and structural
similarity (SSIM) that is robust to contrast and noise. The original Mean Squared Error (MSE)
metric remains available.

## Algorithm

1. **Frame source**: a video is sampled at `--fps` frames per second (default 1); a directory
   is scanned recursively for `.png` files, processed in path order.
2. **Comparison**: each frame is compared with the last kept frame, on 480-pixel-wide
   thumbnails, by two measures:
   - *changed area*: the share of pixels where any channel changed by more than 24 levels;
   - *SSIM*: structural similarity of the grey-scale thumbnails (7×7 windows, as
     scikit-image's `structural_similarity`).

   The score is whichever is further past its calibrated limit:
   ```
   score = max(changed area / 0.067, (1 − SSIM) / 0.1128)
   ```
   With `--metric mse` the score is instead the Mean Squared Error over the full frame,
   from 0 (identical) to 65025 (black versus white):
   ```
   MSE = Σ[(R₂-R₁)² + (G₂-G₁)² + (B₂-B₁)²] / (3 × width × height)
   ```
3. **Selection**: the first frame is always kept. A later frame is kept when its score is
   strictly greater than `--threshold` (default 1.0; 499 with `--metric mse`), or when its
   dimensions differ from the last kept frame's. A kept frame becomes the new reference.

Comparing against the last *kept* frame, rather than the previous frame, means gradual change
(a slow pan, a long fade, a scrolling page) accumulates until it crosses the threshold instead
of slipping through in small steps.

## Requirements

- Rust (to build).
- [FFmpeg](https://ffmpeg.org) for video input: the `ffmpeg` binary must be on `PATH` or next
  to the `framesift` binary (`brew install ffmpeg`, `apt install ffmpeg`). Directory
  input does not need it.

## Installation

```bash
git clone <repository-url>
cd framesift
cargo build --release
```

## Usage

```bash
framesift --input <video-or-directory> --output <directory> [options]
```

### Options
- `--input, -i`: a video file, a directory of PNG frames, or `-` to read a video from standard
  input (see [Straight from a Download](#straight-from-a-download))
- `--output, -o`: directory for the unique frames (created if missing; must differ from the
  input directory)
- `--metric, -m`: `combined` (default) or `mse` (see [Choosing the Metric](#choosing-the-metric))
- `--threshold, -t`: how different a frame must be to be kept (default: 1.0 for `combined`,
  where higher keeps fewer frames; 499 for `mse`)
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
framesift -i talk.mp4 -o slides

# Sample twice per second, with progress
framesift -i talk.mp4 -o slides -f 2 -p

# While it downloads, keeping a copy
yt-dlp -f "bv*[height<=1080]" -o - "<url>" | tee talk.webm | framesift -i - -o slides

# From frames you extracted yourself
ffmpeg -i talk.mp4 -vf "fps=1" frames/frame_%04d.png
framesift -i frames -o slides -t 1.5
```

### Output
- **Video input**: frames are written as `<video-name>_HHhMMmSSsmmm.png`, the position in the
  video, e.g. `talk_00h12m30s000.png`. Names sort in time order. Partial-download suffixes
  (`.part`, `.ytdl`) and yt-dlp format codes (`.f401`) are dropped from the video name.
  A video read from standard input has no name, so its frames are named
  `stdin_HHhMMmSSsmmm.png`.
- **Directory input**: kept files are copied unchanged, at the same relative path as in the
  input directory (so `a/x.png` and `b/x.png` stay separate). If the output directory is
  inside the input directory, it is skipped when scanning.

With `--progress`:
```
Decoding 'talk.mkv' with FFmpeg at 1 fps
Using combined (changed area or SSIM) metric, threshold 1
Kept: talk_00h00m00s000.png (first frame or dimensions changed)
Kept: talk_00h00m03s000.png (score: 14.93)
Processing complete! Saved 2 unique frames to 'slides'
```

## Straight from a Download

With `-i -`, framesift reads the video from standard input, so frames are selected while the
video is still downloading. `tee` keeps a copy on disk at the same time:

```bash
yt-dlp -f "bv*[height<=1080]" -o - "<url>" | tee talk.webm | framesift -i - -o slides --only-diagrams
```

- **Choose a single video-only format.** yt-dlp cannot merge separate video and audio
  streams while writing to a pipe, and framesift ignores audio anyway. `bv` is the best
  video-only format; capping the height speeds up the download and decoding without
  changing which frames are selected, since frames are compared as 480-pixel thumbnails.
  Saved frames have the downloaded resolution.
- **Decoding usually keeps up with the download**, so the run ends a few seconds after it.
- **If the download fails**, the frames selected so far are kept and the run ends with the
  same warning as for a partial file: `frames stopped at 0:08:41 but the video reports a
  length of 0:37:25`.
- **If framesift fails first** (for example, FFmpeg is missing), yt-dlp stops with
  `Broken pipe`; framesift's own error message says why.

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
framesift -i talk.mp4 -o diagrams --only-diagrams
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
hold the last for 3 s. On an hour-long talk with `--only-diagrams`, this folded 279 kept frames
into 41 GIFs (99 frames) and 180 single images.

```bash
framesift -i talk.mp4 -o slides --only-diagrams --gif
```

## Choosing the Metric

MSE weights a change by the square of its contrast, so a line of black text counts far more
than a pale box covering a fifth of the slide, and vivid moving elements or camera noise
cross the threshold easily. Four metrics were compared on an hour-long talk (1,599 diagram
frames sampled at 1 fps), each calibrated to keep the same number of frames, against 37
build steps judged by eye to be real changes that at least one metric missed:

| Metric | Real steps caught | Frames spent on moving dots |
|---|---|---|
| **combined** (changed area or SSIM) | **37 / 37** | **4** |
| MSE | 37 / 37 | 24 |
| perceptual hash (pHash) | 32 / 37 | 10 |
| SSIM alone | 30 / 37 | 7 |
| changed area alone | 27 / 37 | 4 |

Changed area misses thin strokes (few pixels change), SSIM misses pale fills (little
change in grey), pHash misses build steps that keep the layout, and MSE spends its budget on
high-contrast motion. The combination covers both of the first two blind spots. On the same
talk with `--only-diagrams`, it kept 279 frames where MSE kept 346, with 4 frames of marching
dots instead of 38. No metric copes with camera footage; use `--only-diagrams` for that.

### Threshold

- **combined**: `1.0` is the calibrated default; `0.5` also keeps subtler changes, `2.0`
  keeps only large ones.
- **mse**: `100-300` captures subtle changes, `400-600` is balanced, `700+` keeps only major
  scene changes.

## Error Handling

- A PNG that cannot be decoded is reported and skipped; the next frame is compared with the
  last kept frame. The run ends with a count of skipped frames.
- If FFmpeg is missing or cannot read the video, its error output is shown and the tool exits
  with status 1.

## Limitations

- **Perceptual accuracy**: no pixel metric fully matches human judgement. Camera footage,
  with constant motion and noise, keeps many frames under any metric.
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
