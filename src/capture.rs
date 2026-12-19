//! A window-scoped Windows Graphics Capture session. COM objects and the
//! immediate GPU context never leave this thread. Callbacks only signal work.
use crate::frame::{EDGE, Sampler, Slot};
use anyhow::{Context, Result, bail, ensure};
use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, IDXGIDevice},
        },
        System::WinRT::{
            Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED,
            RoInitialize, RoUninitialize,
        },
    },
    core::{Interface, factory},
};

pub struct Feed {
    pub frames: watch::Receiver<Slot>,
    pub error: watch::Receiver<Option<String>>,
    signal: mpsc::SyncSender<()>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Feed {
    /// hwnd is the selected top-level window. A closed or resized source
    /// invalidates the coordinate system and terminates the whole session.
    pub fn start(hwnd: isize, expected: (i32, i32)) -> Result<Self> {
        let (tx, frames) = watch::channel(None);
        let (err, error) = watch::channel(None);
        let (signal, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let wake = signal.clone();
        let killed = stop.clone();
        thread::Builder::new()
            .name("opendive-capture".into())
            .spawn(move || {
                let result = run(hwnd, expected, tx, wake, rx, &killed);
                if let Err(e) = result {
                    err.send_replace(Some(format!("Window capture failed. {e:#}")));
                }
            })?;
        Ok(Self {
            frames,
            error,
            signal,
            stop,
        })
    }

    pub fn latest(&self) -> Result<Arc<crate::frame::Frame>> {
        ensure!(
            self.error.has_changed().is_ok() && self.error.borrow().is_none(),
            "Capture stopped"
        );
        self.frames
            .borrow()
            .clone()
            .context("Waiting for the first frame")
    }

    pub async fn after(&mut self, time: Instant) -> Result<Arc<crate::frame::Frame>> {
        loop {
            let slot = self.frames.borrow_and_update().clone();
            if let Some(frame) = slot
                && frame.received >= time
            {
                return Ok(frame);
            }
            tokio::select! {
                changed=self.error.changed()=>{
                    let reason=self.error.borrow().clone();
                    bail!("{}",reason.unwrap_or_else(||format!("Capture ended ({changed:?})")));
                },
                changed=self.frames.changed()=> if changed.is_err(){
                    let _=self.error.changed().await;
                    bail!("{}",self.error.borrow().as_deref().unwrap_or("Capture ended"));
                }
            }
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = self.signal.try_send(());
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn run(
    hwnd: isize,
    expected: (i32, i32),
    tx: watch::Sender<Slot>,
    wake: mpsc::SyncSender<()>,
    rx: mpsc::Receiver<()>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    // SAFETY: all handles are supplied by Windows and used on this worker.
    // RoInitialize precedes factory access and is balanced after COM drops.
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _apartment = Apartment;
    ensure!(
        GraphicsCaptureSession::IsSupported()?,
        "Windows Graphics Capture is unavailable"
    );
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe {
        interop
            .CreateForWindow(HWND(hwnd as _))
            .context("Cannot select this window")?
    };
    let size = item.Size()?;
    ensure!(
        (size.Width, size.Height) == expected,
        "Capture bounds differ from the window. Restore the window and retry."
    );
    let (w, h) = (size.Width as usize, size.Height as usize);
    let sample = Sampler::new(w, h, EDGE)?;
    let (mut dev, mut ctx) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )?;
    }
    let dev = dev.context("No D3D11 device")?;
    let ctx = ctx.context("No D3D11 context")?;
    let gpu: IDirect3DDevice =
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()? };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w as u32,
        Height: h as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut staging = None;
    unsafe {
        dev.CreateTexture2D(&desc, None, Some(&mut staging))?;
    }
    let staging = staging.context("Could not allocate staging texture")?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &gpu,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        size,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    session.SetIsCursorCaptureEnabled(false)?;
    let event = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
        let _ = wake.try_send(());
        Ok(())
    }))?;
    let result = (|| -> Result<()> {
        session
            .StartCapture()
            .context("Windows refused to start capture")?;
        let mut seq = 0;
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
                Ok(()) => (),
            }
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            // A coalesced wake can be stale. The native pool holds at most two frames.
            let mut frame = match pool.TryGetNextFrame() {
                Ok(f) => f,
                Err(e) if e.code().is_ok() => continue,
                Err(e) => return Err(e.into()),
            };
            if let Ok(newer) = pool.TryGetNextFrame() {
                frame = newer;
            }
            let received = Instant::now();
            let content = frame.ContentSize()?;
            ensure!(
                (content.Width, content.Height) == expected,
                "Window resized. Start again."
            );
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let src: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let mut actual = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                src.GetDesc(&mut actual);
            }
            ensure!(
                actual.Width == desc.Width
                    && actual.Height == desc.Height
                    && actual.Format == desc.Format,
                "Unexpected capture surface"
            );
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // The read-only slice is scoped to the successful Map / Unmap pair.
            // No reference to GPU memory escapes the sample call.
            let sampled = unsafe {
                ctx.CopyResource(&staging, &src);
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let pitch = mapped.RowPitch as usize;
                let data = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * h);
                seq += 1;
                let f = sample.sample(data, pitch, received, seq);
                ctx.Unmap(&staging, 0);
                f
            };
            frame.Close()?;
            tx.send_replace(Some(Arc::new(sampled?)));
        }
        Ok(())
    })();
    let _ = pool.RemoveFrameArrived(event);
    let _ = session.Close();
    let _ = pool.Close();
    result
}
