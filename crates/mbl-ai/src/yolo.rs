//! YOLO before and after the model: the frame as a letterboxed square tensor, and the raw output
//! (Ultralytics YOLOv8/v11 detection heads, 4 box values + 80 class scores per anchor) as COCO
//! detections in the same shape the Hailo NPU gives.

use image::{DynamicImage, GenericImageView, imageops::FilterType};
use mbl_hailo::runtime::{COCO_CLASSES, CocoDetection};

/// Detections below this score are dropped.
pub const SCORE_THRESHOLD: f32 = 0.35;
/// Boxes of the same class overlapping more than this are one object.
pub const IOU_THRESHOLD: f32 = 0.45;
/// At most this many detections per frame.
pub const MAX_DETECTIONS: usize = 50;

/// How a frame was fitted into the model's square input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letterbox {
    pub scale: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub width: u32,
    pub height: u32,
}

/// The frame scaled to fit `size`×`size` with grey bars, as NCHW floats in `0..=1`.
pub fn preprocess(img: &DynamicImage, size: u32) -> (Vec<f32>, Letterbox) {
    let (w, h) = img.dimensions();
    let scale = (size as f32 / w.max(1) as f32).min(size as f32 / h.max(1) as f32);
    let nw = ((w as f32 * scale).round() as u32).clamp(1, size);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, size);
    let resized = img.resize_exact(nw, nh, FilterType::Triangle).to_rgb8();
    let pad_x = (size - nw) / 2;
    let pad_y = (size - nh) / 2;
    let plane = (size * size) as usize;
    let mut data = vec![114.0 / 255.0; plane * 3];
    for (x, y, px) in resized.enumerate_pixels() {
        let idx = ((y + pad_y) * size + (x + pad_x)) as usize;
        for c in 0..3 {
            data[c * plane + idx] = f32::from(px[c]) / 255.0;
        }
    }
    (data, Letterbox { scale, pad_x: pad_x as f32, pad_y: pad_y as f32, width: w, height: h })
}

fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let (y0, x0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (y1, x1) = (a[2].min(b[2]), a[3].min(b[3]));
    let inter = (y1 - y0).max(0.0) * (x1 - x0).max(0.0);
    let area = |r: &[f32; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    let union = area(a) + area(b) - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// The model's output as detections, boxes normalised to the original frame
/// (`[y_min, x_min, y_max, x_max]`). `shape` is `[1, 84, N]` (Ultralytics' default) or
/// `[1, N, 84]`; other shapes give nothing.
pub fn decode(output: &[f32], shape: &[usize], letterbox: &Letterbox) -> Vec<CocoDetection> {
    let classes = COCO_CLASSES.len();
    let attrs = 4 + classes;
    let (anchors, channels_first) = match shape {
        [1, a, n] if *a == attrs => (*n, true),
        [1, n, a] if *a == attrs => (*n, false),
        _ => return Vec::new(),
    };
    if output.len() < anchors * attrs {
        return Vec::new();
    }
    let at = |anchor: usize, attr: usize| {
        if channels_first { output[attr * anchors + anchor] } else { output[anchor * attrs + attr] }
    };
    let (fw, fh) = (letterbox.width.max(1) as f32, letterbox.height.max(1) as f32);
    let mut found: Vec<CocoDetection> = Vec::new();
    for anchor in 0..anchors {
        let (mut best, mut score) = (0, f32::MIN);
        for c in 0..classes {
            let s = at(anchor, 4 + c);
            if s > score {
                (best, score) = (c, s);
            }
        }
        if score < SCORE_THRESHOLD {
            continue;
        }
        let (cx, cy, w, h) = (at(anchor, 0), at(anchor, 1), at(anchor, 2), at(anchor, 3));
        let unbox = |x: f32, pad: f32| (x - pad) / letterbox.scale;
        let x0 = (unbox(cx - w / 2.0, letterbox.pad_x) / fw).clamp(0.0, 1.0);
        let x1 = (unbox(cx + w / 2.0, letterbox.pad_x) / fw).clamp(0.0, 1.0);
        let y0 = (unbox(cy - h / 2.0, letterbox.pad_y) / fh).clamp(0.0, 1.0);
        let y1 = (unbox(cy + h / 2.0, letterbox.pad_y) / fh).clamp(0.0, 1.0);
        found.push(CocoDetection {
            class_id: best,
            label: COCO_CLASSES[best],
            score,
            bbox: [y0, x0, y1, x1],
        });
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<CocoDetection> = Vec::new();
    for d in found {
        if kept.iter().any(|k| k.class_id == d.class_id && iou(&k.bbox, &d.bbox) > IOU_THRESHOLD) {
            continue;
        }
        kept.push(d);
        if kept.len() >= MAX_DETECTIONS {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(boxes: &[(f32, f32, f32, f32, usize, f32)], anchors: usize) -> Vec<f32> {
        let attrs = 84;
        let mut out = vec![0.0; attrs * anchors];
        for (i, (cx, cy, w, h, class, score)) in boxes.iter().enumerate() {
            out[i] = *cx;
            out[anchors + i] = *cy;
            out[2 * anchors + i] = *w;
            out[3 * anchors + i] = *h;
            out[(4 + class) * anchors + i] = *score;
        }
        out
    }

    #[test]
    fn letterbox_keeps_the_picture_centred() {
        let img = DynamicImage::new_rgb8(1280, 720);
        let (data, lb) = preprocess(&img, 640);
        assert_eq!(data.len(), 3 * 640 * 640);
        assert!((lb.scale - 0.5).abs() < 1e-6);
        assert_eq!((lb.pad_x, lb.pad_y), (0.0, 140.0));
        // Bars are grey, the picture (black here) is 0.
        assert!((data[0] - 114.0 / 255.0).abs() < 1e-6);
        assert_eq!(data[(320 * 640 + 320) as usize], 0.0);
    }

    #[test]
    fn decodes_boxes_and_drops_overlaps() {
        let lb = Letterbox { scale: 0.5, pad_x: 0.0, pad_y: 140.0, width: 1280, height: 720 };
        // Two overlapping people, a cup, and a weak dog.
        let out = output(
            &[
                (320.0, 320.0, 100.0, 200.0, 0, 0.9),
                (322.0, 318.0, 100.0, 200.0, 0, 0.8),
                (100.0, 400.0, 20.0, 20.0, 41, 0.6),
                (500.0, 300.0, 50.0, 50.0, 16, 0.1),
            ],
            10,
        );
        let found = decode(&out, &[1, 84, 10], &lb);
        let labels: Vec<_> = found.iter().map(|d| d.label).collect();
        assert_eq!(labels, vec!["person", "cup"]);
        let person = &found[0].bbox;
        // x: (320-50)/0.5/1280 = 0.421875; y: (220-140)/0.5/720 = 0.2222
        assert!((person[1] - 0.421_875).abs() < 1e-4, "{person:?}");
        assert!((person[0] - 0.222_2).abs() < 1e-3, "{person:?}");
        assert_eq!(mbl_hailo::count_labels(&found), vec!["person", "cup"]);
        // Transposed output gives the same.
        let mut t = vec![0.0; 84 * 10];
        for a in 0..10 {
            for k in 0..84 {
                t[a * 84 + k] = out[k * 10 + a];
            }
        }
        assert_eq!(decode(&t, &[1, 10, 84], &lb).len(), 2);
        assert!(decode(&out, &[1, 85, 10], &lb).is_empty());
    }
}
