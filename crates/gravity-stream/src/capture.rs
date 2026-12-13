//! Captures the Minecraft window (Windows Graphics Capture) and encodes H.264.
//!
//! Capture runs on its own thread and drops each frame into a one-slot mailbox;
//! the encoder thread always takes the newest frame, so a slow network or
//! encoder never builds up delay, it just lowers the frame rate.

use anyhow::{Result, anyhow};
use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, RateControlMode,
    UsageType,
};
use openh264::formats::{BgraSliceU8, YUVBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

pub struct RawFrame {
    data: Vec<u8>,
    w: u32,
    h: u32,
}

#[derive(Default)]
pub struct Shared {
    latest: Mutex<Option<RawFrame>>,
    cv: Condvar,
    pub stop: AtomicBool,
    /// Someone is watching; skip work otherwise.
    pub wanted: AtomicBool,
    pub force_key: AtomicBool,
    pub closed: AtomicBool,
}

struct Handler {
    shared: Arc<Shared>,
    scratch: Vec<u8>,
}

type BoxErr = Box<dyn std::error::Error + Send + Sync>;

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Arc<Shared>;
    type Error = BoxErr;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            shared: ctx.flags,
            scratch: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.shared.stop.load(Ordering::Relaxed) {
            control.stop();
            return Ok(());
        }
        if !self.shared.wanted.load(Ordering::Relaxed) {
            return Ok(());
        }
        let scratch = &mut self.scratch;
        let mut grab = |fb: windows_capture::frame::FrameBuffer| RawFrame {
            w: fb.width(),
            h: fb.height(),
            data: fb.as_nopadding_buffer(scratch).to_vec(),
        };
        let raw = match frame.buffer_without_title_bar().map(&mut grab) {
            Ok(r) => r,
            Err(_) => grab(frame.buffer()?),
        };
        *self.shared.latest.lock().unwrap() = Some(raw);
        self.shared.cv.notify_one();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EncodeSettings {
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub max_height: u32,
}

/// Starts capturing `hwnd`. Encoded packets go to `tx`:
/// `[1][flags: 1 = keyframe][u32 LE ms timestamp][Annex B H.264]`.
pub fn start(
    hwnd: isize,
    enc: EncodeSettings,
    tx: broadcast::Sender<Arc<Vec<u8>>>,
) -> Result<Arc<Shared>> {
    let shared = Arc::new(Shared::default());
    let window = Window::from_raw_hwnd(hwnd as *mut std::ffi::c_void);
    let settings = Settings::new(
        window,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(Duration::from_micros(
            1_000_000 / enc.fps.max(1) as u64,
        )),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        shared.clone(),
    );
    let control = Handler::start_free_threaded(settings)
        .map_err(|e| anyhow!("can't capture the game window: {e:?}"))?;

    let s = shared.clone();
    std::thread::Builder::new()
        .name("gravity-encode".into())
        .spawn(move || {
            if let Err(e) = encode_loop(&s, enc, &tx) {
                eprintln!("stream encoder stopped: {e:#}");
            }
            s.stop.store(true, Ordering::Relaxed);
            let _ = control.stop();
        })?;
    Ok(shared)
}

fn new_encoder(enc: EncodeSettings) -> Result<Encoder> {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(enc.bitrate_kbps * 1000))
        .max_frame_rate(FrameRate::from_hz(enc.fps as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .usage_type(UsageType::CameraVideoRealTime)
        .intra_frame_period(IntraFramePeriod::from_num_frames(enc.fps * 5))
        .skip_frames(true)
        .num_threads(4);
    Ok(Encoder::with_api_config(
        OpenH264API::from_source(),
        config,
    )?)
}

/// Bilinear-ish downscale of BGRA to `(ow, oh)`; also used to trim odd sizes.
fn resize(src: &[u8], w: u32, h: u32, ow: u32, oh: u32, out: &mut Vec<u8>) {
    out.resize((ow * oh * 4) as usize, 0);
    if ow == w && oh == h {
        let n = out.len();
        out.copy_from_slice(&src[..n]);
        return;
    }
    let sx = w as f32 / ow as f32;
    let sy = h as f32 / oh as f32;
    for y in 0..oh {
        let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
        let y0 = (fy as u32).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let wy = fy - y0 as f32;
        for x in 0..ow {
            let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
            let x0 = (fx as u32).min(w - 1);
            let x1 = (x0 + 1).min(w - 1);
            let wx = fx - x0 as f32;
            let o = ((y * ow + x) * 4) as usize;
            for c in 0..4 {
                let p = |xx: u32, yy: u32| src[((yy * w + xx) * 4) as usize + c] as f32;
                let top = p(x0, y0) * (1.0 - wx) + p(x1, y0) * wx;
                let bot = p(x0, y1) * (1.0 - wx) + p(x1, y1) * wx;
                out[o + c] = (top * (1.0 - wy) + bot * wy) as u8;
            }
        }
    }
}

fn encode_loop(
    s: &Shared,
    enc: EncodeSettings,
    tx: &broadcast::Sender<Arc<Vec<u8>>>,
) -> Result<()> {
    let mut encoder = new_encoder(enc)?;
    let mut scaled = Vec::new();
    let mut yuv: Option<YUVBuffer> = None;
    let start = Instant::now();
    let mut last_dims = (0, 0);
    loop {
        let frame = {
            let mut slot = s.latest.lock().unwrap();
            loop {
                if s.stop.load(Ordering::Relaxed) || s.closed.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if let Some(f) = slot.take() {
                    break f;
                }
                slot =
                    s.cv.wait_timeout(slot, Duration::from_millis(500))
                        .unwrap()
                        .0;
            }
        };
        if frame.w < 16 || frame.h < 16 {
            continue; // minimized
        }
        let scale = (enc.max_height as f32 / frame.h as f32).min(1.0);
        let ow = ((frame.w as f32 * scale) as u32) & !1;
        let oh = ((frame.h as f32 * scale) as u32) & !1;
        resize(&frame.data, frame.w, frame.h, ow, oh, &mut scaled);
        if (ow, oh) != last_dims {
            encoder = new_encoder(enc)?;
            yuv = None;
            last_dims = (ow, oh);
        }
        let src = BgraSliceU8::new(&scaled, (ow as usize, oh as usize));
        let buf = match yuv.as_mut() {
            Some(b) => {
                b.read_bgra8(src);
                b
            }
            None => yuv.insert(YUVBuffer::from_bgra8_source(src)),
        };
        if s.force_key.swap(false, Ordering::Relaxed) {
            encoder.force_intra_frame();
        }
        let bs = encoder.encode(buf)?;
        let key = matches!(bs.frame_type(), FrameType::IDR | FrameType::I);
        let mut msg = Vec::with_capacity(6 + 64 * 1024);
        msg.push(1u8);
        msg.push(key as u8);
        msg.extend_from_slice(&(start.elapsed().as_millis() as u32).to_le_bytes());
        bs.write_vec(&mut msg);
        if msg.len() > 6 {
            let _ = tx.send(Arc::new(msg));
        }
    }
}
