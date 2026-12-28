//! Pure-Rust offline captcha OCR using `tract-onnx` with embedded `common_old.onnx`.
//!
//! Applies an in-memory `ModelProto` adapter to dequantize and transpose the single
//! `DynamicQuantizeLSTM` node into a standard `ai.onnx::LSTM`, keeping the 13.6 MB
//! `common_old.onnx` asset unmodified and leaving all 21 `ConvInteger` layers INT8.

use std::collections::HashMap;
use std::io::Cursor;

use image::GrayImage;
use image::imageops::FilterType;
use thiserror::Error;
use tract_onnx::pb::{ModelProto, TensorProto};
use tract_onnx::prelude::*;

const MODEL_BYTES: &[u8] = include_bytes!("../../../assets/common_old.onnx");
const CHARSET_JSON: &str = include_str!("../../../assets/charset_old.json");

#[derive(Debug, Error)]
pub enum OcrError {
    #[error("OCR model load error: {0}")]
    ModelLoad(String),
    #[error("invalid captcha image: {0}")]
    InvalidImage(String),
    #[error("OCR inference error: {0}")]
    Inference(String),
}

pub struct CaptchaRecognizer {
    proto: ModelProto,
    charset: Vec<String>,
}

impl CaptchaRecognizer {
    pub fn new() -> Result<Self, OcrError> {
        let charset: Vec<String> = serde_json::from_str(CHARSET_JSON)
            .map_err(|e| OcrError::ModelLoad(format!("charset parse failed: {e}")))?;
        let mut proto = tract_onnx::onnx()
            .proto_model_for_read(&mut Cursor::new(MODEL_BYTES))
            .map_err(|e| OcrError::ModelLoad(format!("proto decode failed: {e}")))?;
        patch_dynamic_quantize_lstm(&mut proto)
            .map_err(|e| OcrError::ModelLoad(format!("LSTM adapter failed: {e}")))?;
        Ok(Self { proto, charset })
    }

    /// Recognize captcha text using grayscale -> threshold(128) -> 3x3 median filter -> OCR.
    pub fn recognize(&self, img_bytes: &[u8]) -> Result<String, OcrError> {
        self.recognize_inner(img_bytes, true)
    }

    /// Recognize captcha text without binarization and median filtering.
    pub fn recognize_without_binarize(&self, img_bytes: &[u8]) -> Result<String, OcrError> {
        self.recognize_inner(img_bytes, false)
    }

    fn recognize_inner(&self, img_bytes: &[u8], binarize: bool) -> Result<String, OcrError> {
        if img_bytes.is_empty() {
            return Err(OcrError::InvalidImage("empty image bytes".into()));
        }
        let decoded = image::load_from_memory(img_bytes)
            .map_err(|e| OcrError::InvalidImage(e.to_string()))?;
        if decoded.width() == 0 || decoded.height() == 0 {
            return Err(OcrError::InvalidImage("zero-sized image".into()));
        }

        let target_h = 64u32;
        let target_w = ((decoded.width() as f32) * (target_h as f32 / decoded.height() as f32))
            .round()
            .max(1.0) as u32;

        let mut gray = decoded
            .resize_exact(target_w, target_h, FilterType::Lanczos3)
            .to_luma8();

        if binarize {
            binarize_in_place(&mut gray, 128);
            gray = median_filter_3x3(&gray);
        }

        let data: Vec<f32> = gray.as_raw().iter().map(|&p| p as f32 / 255.0).collect();
        let input = tract_ndarray::Array4::from_shape_vec(
            (1, 1, target_h as usize, target_w as usize),
            data,
        )
        .map_err(|e| OcrError::Inference(e.to_string()))?
        .into_tensor();

        let mut model = tract_onnx::onnx()
            .model_for_proto_model(&self.proto)
            .map_err(|e| OcrError::ModelLoad(e.to_string()))?;
        model
            .set_input_fact(
                0,
                f32::fact([1usize, 1, target_h as usize, target_w as usize]).into(),
            )
            .map_err(|e| OcrError::ModelLoad(e.to_string()))?;

        let runnable = model
            .into_typed()
            .and_then(|m| m.into_decluttered())
            .and_then(|m| m.into_optimized())
            .and_then(|m| m.into_runnable())
            .map_err(|e| OcrError::Inference(e.to_string()))?;

        let outputs = runnable
            .run(tvec!(input.into()))
            .map_err(|e| OcrError::Inference(e.to_string()))?;

        let out_tensor = outputs[0].clone().into_tensor();
        let raw_text = ctc_greedy_decode(&out_tensor, &self.charset)
            .map_err(|e| OcrError::Inference(e.to_string()))?;
        Ok(strip_captcha_noise(&raw_text))
    }
}

fn binarize_in_place(img: &mut GrayImage, threshold: u8) {
    for p in img.as_mut() {
        *p = if *p > threshold { 255 } else { 0 };
    }
}

fn median_filter_3x3(src: &GrayImage) -> GrayImage {
    let (w, h) = src.dimensions();
    let mut dst = src.clone();
    if w < 3 || h < 3 {
        return dst;
    }
    let mut window = [0u8; 9];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let mut idx = 0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    window[idx] = src.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)[0];
                    idx += 1;
                }
            }
            window.sort_unstable();
            dst.put_pixel(x, y, image::Luma([window[4]]));
        }
    }
    dst
}

fn strip_captcha_noise(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '.' | ':'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                        | '-'
                        | '+'
                        | '!'
                        | '@'
                        | '#'
                        | '$'
                        | '%'
                        | '^'
                        | '&'
                        | '￥'
                        | '*'
                        | '_'
                        | '='
                        | ';'
                        | ','
                        | '?'
                        | '/'
                )
        })
        .collect()
}

fn read_f32_vec(t: &TensorProto) -> Result<Vec<f32>, String> {
    if !t.float_data.is_empty() {
        return Ok(t.float_data.clone());
    }
    if !t.raw_data.len().is_multiple_of(4) {
        return Err(format!(
            "raw_data length {} not divisible by 4 for {}",
            t.raw_data.len(),
            t.name
        ));
    }
    Ok(t.raw_data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect())
}

fn read_q_as_f32_vec(t: &TensorProto) -> Result<Vec<f32>, String> {
    match t.data_type {
        2 => {
            if !t.int32_data.is_empty() {
                Ok(t.int32_data.iter().map(|&v| v as u8 as f32).collect())
            } else {
                Ok(t.raw_data.iter().map(|&b| b as f32).collect())
            }
        }
        3 => {
            if !t.int32_data.is_empty() {
                Ok(t.int32_data.iter().map(|&v| v as i8 as f32).collect())
            } else {
                Ok(t.raw_data.iter().map(|&b| b as i8 as f32).collect())
            }
        }
        other => Err(format!(
            "unsupported quantized data_type {other} for {}",
            t.name
        )),
    }
}

fn resolve_param(
    values: &[f32],
    num_dir: usize,
    g4: usize,
    d: usize,
    g: usize,
    name: &str,
) -> Result<f32, String> {
    if values.len() == 1 {
        Ok(values[0])
    } else if values.len() == num_dir {
        Ok(values[d])
    } else if values.len() == num_dir * g4 {
        Ok(values[d * g4 + g])
    } else {
        Err(format!(
            "unexpected param length {} for {name}",
            values.len()
        ))
    }
}

fn dequant_transpose_lstm_weight(
    w_q: &TensorProto,
    scale: &TensorProto,
    zp: &TensorProto,
    new_name: String,
) -> Result<TensorProto, String> {
    if w_q.dims.len() != 3 {
        return Err(format!(
            "expected 3D LSTM weight {}, got {:?}",
            w_q.name, w_q.dims
        ));
    }
    let num_dir = w_q.dims[0] as usize;
    let k = w_q.dims[1] as usize;
    let g4 = w_q.dims[2] as usize;

    let q_vals = read_q_as_f32_vec(w_q)?;
    let s_vals = read_f32_vec(scale)?;
    let zp_vals = read_q_as_f32_vec(zp)?;

    if q_vals.len() != num_dir * k * g4 {
        return Err(format!(
            "unexpected weight element count for {}: got {}, expected {}",
            w_q.name,
            q_vals.len(),
            num_dir * k * g4
        ));
    }

    let mut out = vec![0.0f32; num_dir * g4 * k];
    for d in 0..num_dir {
        for ki in 0..k {
            for g in 0..g4 {
                let s = resolve_param(&s_vals, num_dir, g4, d, g, &scale.name)?;
                let z = resolve_param(&zp_vals, num_dir, g4, d, g, &zp.name)?;
                let q = q_vals[d * k * g4 + ki * g4 + g];
                out[d * g4 * k + g * k + ki] = (q - z) * s;
            }
        }
    }

    Ok(TensorProto {
        dims: vec![num_dir as i64, g4 as i64, k as i64],
        data_type: 1,
        float_data: out,
        name: new_name,
        ..Default::default()
    })
}

fn patch_dynamic_quantize_lstm(proto: &mut ModelProto) -> Result<usize, String> {
    let graph = proto
        .graph
        .as_mut()
        .ok_or_else(|| "ModelProto missing graph".to_string())?;

    let init_map: HashMap<String, usize> = graph
        .initializer
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.clone(), i))
        .collect();

    let mut new_inits = Vec::new();
    let mut patched = 0usize;

    for node in &mut graph.node {
        if node.op_type != "DynamicQuantizeLSTM" {
            continue;
        }
        if node.input.len() < 12 {
            return Err(format!(
                "DynamicQuantizeLSTM {} has {} inputs, expected >= 12",
                node.name,
                node.input.len()
            ));
        }

        let w_q = &graph.initializer[init_map[&node.input[1]]];
        let r_q = &graph.initializer[init_map[&node.input[2]]];
        let w_scale = &graph.initializer[init_map[&node.input[8]]];
        let w_zp = &graph.initializer[init_map[&node.input[9]]];
        let r_scale = &graph.initializer[init_map[&node.input[10]]];
        let r_zp = &graph.initializer[init_map[&node.input[11]]];

        let new_w_name = format!("{}_dequant_w", node.name);
        let new_r_name = format!("{}_dequant_r", node.name);

        let new_w = dequant_transpose_lstm_weight(w_q, w_scale, w_zp, new_w_name.clone())?;
        let new_r = dequant_transpose_lstm_weight(r_q, r_scale, r_zp, new_r_name.clone())?;

        new_inits.push(new_w);
        new_inits.push(new_r);

        node.op_type = "LSTM".to_string();
        node.domain.clear();
        node.input[1] = new_w_name;
        node.input[2] = new_r_name;
        node.input.truncate(8);
        patched += 1;
    }

    graph.initializer.extend(new_inits);
    Ok(patched)
}

fn ctc_greedy_decode(output: &Tensor, charset: &[String]) -> Result<String, String> {
    let view = output
        .to_plain_array_view::<f32>()
        .map_err(|e| e.to_string())?;
    let shape = view.shape();
    let (seq_len, num_classes, seq_first) = if shape.len() == 3 {
        if shape[1] == 1 {
            (shape[0], shape[2], true)
        } else if shape[0] == 1 {
            (shape[1], shape[2], false)
        } else {
            return Err(format!("unexpected 3D output shape: {shape:?}"));
        }
    } else if shape.len() == 2 {
        (shape[0], shape[1], true)
    } else {
        return Err(format!("unexpected output shape: {shape:?}"));
    };

    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for t in 0..seq_len {
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for c in 0..num_classes {
            let v = if shape.len() == 2 {
                view[[t, c]]
            } else if seq_first {
                view[[t, 0, c]]
            } else {
                view[[0, t, c]]
            };
            if v > best_val {
                best_val = v;
                best_idx = c;
            }
        }
        if prev != Some(best_idx) {
            if best_idx != 0 && best_idx < charset.len() {
                out.push_str(&charset[best_idx]);
            }
            prev = Some(best_idx);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Luma};

    fn render_digits_png(text: &str) -> Vec<u8> {
        let glyph = |ch: char| -> [&'static str; 7] {
            match ch {
                '3' => [
                    "11110", "00001", "00001", "01110", "00001", "00001", "11110",
                ],
                '8' => [
                    "01110", "10001", "10001", "01110", "10001", "10001", "01110",
                ],
                '5' => [
                    "11111", "10000", "10000", "11110", "00001", "00001", "11110",
                ],
                '2' => [
                    "01110", "10001", "00001", "00110", "01000", "10000", "11111",
                ],
                _ => panic!("unsupported glyph"),
            }
        };

        let (w, h) = (160u32, 64u32);
        let mut img = GrayImage::from_pixel(w, h, Luma([255]));
        let scale = 5u32;
        let char_w = 5 * scale;
        let gap = 10u32;
        let total_w = (text.len() as u32) * char_w + ((text.len() as u32) - 1) * gap;
        let start_x = (w - total_w) / 2;
        let start_y = (h - 7 * scale) / 2;

        for (idx, ch) in text.chars().enumerate() {
            let bmp = glyph(ch);
            let ox = start_x + (idx as u32) * (char_w + gap);
            for (ry, row) in bmp.iter().enumerate() {
                for (rx, bit) in row.bytes().enumerate() {
                    if bit == b'1' {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                img.put_pixel(
                                    ox + (rx as u32) * scale + sx,
                                    start_y + (ry as u32) * scale + sy,
                                    Luma([20]),
                                );
                            }
                        }
                    }
                }
            }
        }

        let mut png = Vec::new();
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        png
    }

    #[test]
    fn invalid_image_bytes_return_err_without_panic() {
        let ocr = CaptchaRecognizer::new().expect("load embedded model");
        assert!(matches!(ocr.recognize(&[]), Err(OcrError::InvalidImage(_))));
        assert!(matches!(
            ocr.recognize(b"not an image"),
            Err(OcrError::InvalidImage(_))
        ));
        assert!(matches!(
            ocr.recognize(b"\x89PNG\r\n\x1a\ntruncated"),
            Err(OcrError::InvalidImage(_))
        ));
    }

    #[test]
    fn synthetic_captcha_regression() {
        let ocr = CaptchaRecognizer::new().expect("load embedded model");
        let png = render_digits_png("3852");
        assert_eq!(ocr.recognize(&png).expect("recognize 3852"), "3852");
    }

    #[test]
    fn strip_captcha_noise_removes_punctuation_and_spaces() {
        assert_eq!(strip_captcha_noise(" a-b! 3:8?￥ "), "ab38");
    }
}
