# Screenshotter

A high-performance Rust tool for extracting unique frames from video sequences using Mean Squared Error (MSE) analysis.

## Overview

Screenshotter processes sequential PNG frames extracted from video files and identifies visually distinct images by computing pixel-level differences between consecutive frames. The tool employs parallel processing to efficiently handle large frame sequences.

## Algorithm

The core algorithm implements Mean Squared Error calculation between consecutive frames:

1. **Frame Processing**: Loads PNG images from input directory in lexicographical order
2. **MSE Computation**: For each pixel (i,j), calculates:
   ```
   MSE = Σ[(R₂-R₁)² + (G₂-G₁)² + (B₂-B₁)²] / (3 × width × height)
   ```
3. **Threshold Evaluation**: Frames exceeding the MSE threshold are copied to output directory
4. **Parallel Execution**: Uses thread pool sized to available CPU cores for concurrent processing

**Initial Frame Handling**: The first frame is compared against a white baseline image, assuming typical video sequences begin with dark frames.

## Installation

```bash
git clone <repository-url>
cd screenshotter
cargo build --release
```

## Usage

### Basic Operation
```bash
screenshotter --input <frame_directory> --output <output_directory> [--threshold <value>]
```

### Parameters
- `--input, -i`: Source directory containing sequential PNG frames
- `--output, -o`: Destination directory for unique frames
- `--threshold, -t`: MSE threshold value (default: 499.0)

### Video Frame Extraction
Extract frames using FFmpeg with consistent naming:
```bash
ffmpeg -i video.mp4 -vf "fps=1" frames/frame_%04d.png
```
## Threshold Calibration

MSE values correlate with visual change magnitude:

- **100-300**: High sensitivity, captures subtle lighting changes
- **400-600**: Balanced sensitivity for general content
- **700+**: Low sensitivity, major scene transitions only

## Limitations

- **Perceptual Accuracy**: MSE may not correlate with human visual perception
- **Transition Artifacts**: Gradual effects (fades, dissolves) can produce false positives
- **Format Constraints**: PNG input only, no format conversion
- **Temporal Assumptions**: Requires chronologically ordered input files

## Author

Fernando Meyer <fm@pobox.com>

## Version

0.1.0
