use crate::client::Shot;
use anyhow::{Context, Result, ensure};
use windows::{
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

#[derive(Debug, Clone)]
pub struct Label {
    pub text: String,
    pub center: (i32, i32),
}

struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub struct Reader {
    engine: OcrEngine,
    _apt: Apartment,
}
impl Reader {
    pub fn new() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let apt = Apartment(Default::default());
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .context("Windows OCR language unavailable")?;
        Ok(Self { engine, _apt: apt })
    }
    pub fn read(&self, image: &Shot) -> Result<Vec<Label>> {
        self.lines(image, 96)
    }
    pub(crate) fn lines(&self, image: &Shot, limit: usize) -> Result<Vec<Label>> {
        let r = image.area;
        ensure!(
            r.w > 0 && r.h > 0 && image.bgra.len() == r.w as usize * r.h as usize * 4,
            "Invalid client image"
        );
        let writer = DataWriter::new()?;
        writer.WriteBytes(&image.bgra)?;
        let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            r.w,
            r.h,
            BitmapAlphaMode::Ignore,
        )?;
        let result = self.engine.RecognizeAsync(&bmp)?.join()?;
        bmp.Close()?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            let mut start = (f32::MAX, f32::MAX);
            let mut end = (0f32, 0f32);
            for word in line.Words()? {
                let b = word.BoundingRect()?;
                start = (start.0.min(b.X), start.1.min(b.Y));
                end = (end.0.max(b.X + b.Width), end.1.max(b.Y + b.Height));
            }
            if start.0 >= end.0 || start.1 >= end.1 {
                continue;
            }
            let text = line.Text()?.to_string();
            if text.trim().is_empty() || text.chars().count() > limit {
                continue;
            }
            let center = (
                r.x + ((start.0 + end.0) * 0.5).round() as i32,
                r.y + ((start.1 + end.1) * 0.5).round() as i32,
            );
            lines.push(Label { text, center });
        }
        ensure!(!lines.is_empty(), "No readable labels found");
        Ok(lines)
    }
}
