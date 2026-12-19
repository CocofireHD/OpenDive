use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{sync::Arc, time::Instant};

pub const EDGE: usize = 1024;
#[derive(Debug, Clone, Copy)]
pub enum Codec {
    Fastest,
    Fast,
    Level1,
    Balanced,
}

#[derive(Debug)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
    pub received: Instant,
    pub sequence: u64,
}

pub type Slot = Option<Arc<Frame>>;

/// Reuse the horizontal map until the session ends. Sample pixel centres and
/// compact BGRA directly from the mapped texture, respecting D3D row padding.
pub struct Sampler {
    src_w: usize,
    src_h: usize,
    cols: Vec<usize>,
    rows: Vec<usize>,
}

fn centers(src: usize, dst: usize) -> Vec<usize> {
    (0..dst).map(|p| ((2 * p + 1) * src) / (2 * dst)).collect()
}

impl Sampler {
    pub fn new(w: usize, h: usize, max_edge: usize) -> Result<Self> {
        ensure!(
            (1..=16384).contains(&w) && (1..=16384).contains(&h) && max_edge > 0,
            "Invalid surface dimensions"
        );
        let long = w.max(h);
        let size = |v: usize| ((v * long.min(max_edge) + long / 2) / long).max(1);
        Ok(Self {
            src_w: w,
            src_h: h,
            cols: centers(w, size(w)),
            rows: centers(h, size(h)),
        })
    }

    pub fn sample(
        &self,
        bytes: &[u8],
        pitch: usize,
        received: Instant,
        sequence: u64,
    ) -> Result<Frame> {
        ensure!(
            pitch >= self.src_w * 4 && bytes.len() / pitch >= self.src_h,
            "Short texture"
        );
        let (w, h) = (self.cols.len(), self.rows.len());
        let mut rgb = vec![0; w * h * 3];
        for (row, &y) in rgb.chunks_exact_mut(w * 3).zip(&self.rows) {
            let from = &bytes[y * pitch..(y + 1) * pitch];
            for (dst, &x) in row.as_chunks_mut::<3>().0.iter_mut().zip(&self.cols) {
                let p = &from[x * 4..x * 4 + 3];
                dst.copy_from_slice(&[p[2], p[1], p[0]]);
            }
        }
        Ok(Frame {
            w,
            h,
            rgb,
            received,
            sequence,
        })
    }
}

impl Frame {
    pub fn encode(&self, compression: Codec) -> Result<String> {
        let mut out = Vec::with_capacity(self.w * self.h / 4);
        let mut writer = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
        writer.set_color(png::ColorType::Rgb);
        writer.set_depth(png::BitDepth::Eight);
        match compression {
            Codec::Level1 => {
                writer.set_filter(png::Filter::NoFilter);
                writer.set_deflate_compression(png::DeflateCompression::Level(1));
            }
            Codec::Fast => writer.set_compression(png::Compression::Fast),
            Codec::Fastest => writer.set_compression(png::Compression::Fastest),
            Codec::Balanced => writer.set_compression(png::Compression::Balanced),
        }
        writer.write_header()?.write_image_data(&self.rgb)?;
        Ok(STANDARD.encode(out))
    }

    /// Ignore tiny changes such as a blinking caret. Around the proposed
    /// target require identical sampled pixels, even for small icons.
    pub fn compatible(&self, other: &Self, point: Option<(u16, u16)>) -> bool {
        if self.w != other.w || self.h != other.h {
            return false;
        }
        if self.sequence == other.sequence {
            return true;
        }
        if let Some((x, y)) = point {
            let x = (x as usize * (self.w - 1) + 500) / 1000;
            let y = (y as usize * (self.h - 1) + 500) / 1000;
            for row in y.saturating_sub(18)..(y + 19).min(self.h) {
                let a = (row * self.w + x.saturating_sub(18)) * 3;
                let b = (row * self.w + (x + 19).min(self.w)) * 3;
                if self.rgb[a..b] != other.rgb[a..b] {
                    return false;
                }
            }
        }
        let max_change = (self.rgb.len() / 3 / 500).max(1);
        self.rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(other.rgb.as_chunks::<3>().0)
            .filter(|(a, b)| a != b)
            .take(max_change + 1)
            .count()
            <= max_change
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoders_preserve_every_sample() {
        let src: Vec<u8> = (0..60).collect();
        let f = Sampler::new(5, 3, 5)
            .unwrap()
            .sample(&src, 20, Instant::now(), 1)
            .unwrap();
        for codec in [Codec::Fastest, Codec::Fast, Codec::Level1, Codec::Balanced] {
            let data = STANDARD.decode(f.encode(codec).unwrap()).unwrap();
            let mut reader = png::Decoder::new(std::io::Cursor::new(data))
                .read_info()
                .unwrap();
            let mut buf = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut buf).unwrap();
            assert_eq!((info.width, info.height), (5, 3));
            assert_eq!(buf, f.rgb);
        }
    }
    #[test]
    fn padding_and_bgra() {
        let f = Sampler::new(1, 2, 10)
            .unwrap()
            .sample(
                &[1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8, 0, 0, 0, 0],
                8,
                Instant::now(),
                1,
            )
            .unwrap();
        assert_eq!(f.rgb, [3, 2, 1, 7, 6, 5]);
        assert!(f.encode(Codec::Fastest).unwrap().starts_with("iVBOR"));
        assert!(
            Sampler::new(2, 2, 2)
                .unwrap()
                .sample(&[0; 12], 6, Instant::now(), 1)
                .is_err()
        );
    }
    #[test]
    fn stale_targets_and_background() {
        let make = |sequence| Frame {
            w: 100,
            h: 100,
            rgb: vec![0; 30000],
            received: Instant::now(),
            sequence,
        };
        let a = make(1);
        let mut b = make(2);
        b.rgb[0] = 255;
        assert!(a.compatible(&b, Some((900, 900))));
        assert!(!a.compatible(&b, Some((0, 0))));
        b.rgb[0..150].fill(200);
        assert!(!a.compatible(&b, None));
    }
    #[test]
    fn latest_only() {
        let (tx, rx) = tokio::sync::watch::channel(None);
        for sequence in 1..=100 {
            tx.send_replace(Some(Arc::new(Frame {
                w: 1,
                h: 1,
                rgb: vec![1, 2, 3],
                received: Instant::now(),
                sequence,
            })));
        }
        assert_eq!(rx.borrow().as_ref().unwrap().sequence, 100);
    }
}
