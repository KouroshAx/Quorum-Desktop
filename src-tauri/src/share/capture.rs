//! Screen and window capture through the Windows Graphics Capture API (the same one the OS screen
//! recorder and OBS use). Frames arrive on a capture thread and are handed over as plain BGRA bytes.

use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::Serialize;
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings,
    SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

use super::manager::{SourceCtl, SourceSpec};

#[derive(Serialize, Clone, Debug)]
pub struct MonitorInfo {
    /// Number to pass back to start a capture (1-based).
    pub id: usize,
    pub name: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Serialize, Clone, Debug)]
pub struct WindowInfo {
    /// Window handle to pass back to start a capture.
    pub id: isize,
    pub title: String,
    pub process: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Sources {
    pub monitors: Vec<MonitorInfo>,
    pub windows: Vec<WindowInfo>,
}

/// Everything that can be shared right now.
pub fn list_sources() -> Sources {
    let mut out = Sources::default();
    if let Ok(list) = Monitor::enumerate() {
        for (i, m) in list.iter().enumerate() {
            let (w, h) = (m.width().unwrap_or(0), m.height().unwrap_or(0));
            let name = m.name().unwrap_or_else(|_| format!("Display {}", i + 1));
            out.monitors.push(MonitorInfo { id: i + 1, name, w, h });
        }
    }
    let own = std::process::id();
    if let Ok(list) = Window::enumerate() {
        for w in list {
            let Ok(title) = w.title() else { continue };
            if title.trim().is_empty() {
                continue;
            }
            // Quorum's own windows are not worth sharing.
            if w.process_id().map(|p| p == own).unwrap_or(false) {
                continue;
            }
            let process = w.process_name().unwrap_or_default();
            out.windows.push(WindowInfo { id: w.as_raw_hwnd() as isize, title, process });
        }
    }
    out
}

/// One captured picture, tightly packed BGRA.
pub struct RawFrame {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

pub struct Geometry {
    pub title: String,
    pub w: u32,
    pub h: u32,
}

struct Handler {
    tx: SyncSender<RawFrame>,
    ctl: SourceCtl,
    scratch: Vec<u8>,
    min_gap: Duration,
    last: Instant,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = (SyncSender<RawFrame>, SourceCtl, u32);
    type Error = String;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (tx, ctl, fps) = ctx.flags;
        let min_gap = Duration::from_micros(1_000_000 / fps.max(1) as u64 * 9 / 10);
        Ok(Self { tx, ctl, scratch: Vec::new(), min_gap, last: Instant::now() - Duration::from_secs(1) })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
        if self.ctl.stop.load(Ordering::Relaxed) {
            control.stop();
            return Ok(());
        }
        // The system delivers a frame for every screen update, often faster than the stream's rate.
        if self.last.elapsed() < self.min_gap {
            return Ok(());
        }
        self.last = Instant::now();
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        let buffer = frame.buffer().map_err(|e| e.to_string())?;
        let data = buffer.as_nopadding_buffer(&mut self.scratch);
        // If the encoder is still busy with the previous picture, skip this one rather than queue up.
        let _ = self.tx.try_send(RawFrame { w, h, bgra: data.to_vec() });
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.ctl.fail("The shared window was closed.".to_string());
        Ok(())
    }
}

pub struct Capture {
    control: Option<CaptureControl<Handler, String>>,
}

impl Capture {
    pub fn stop(&mut self) {
        if let Some(c) = self.control.take() {
            let _ = c.stop();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn settings<T: TryInto<windows_capture::settings::GraphicsCaptureItemType>>(
    item: T,
    flags: (SyncSender<RawFrame>, SourceCtl, u32),
) -> Settings<(SyncSender<RawFrame>, SourceCtl, u32), T> {
    Settings::new(
        item,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        flags,
    )
}

/// What is about to be captured, and start capturing it.
pub fn start(source: &SourceSpec, fps: u32, tx: SyncSender<RawFrame>, ctl: SourceCtl) -> Result<(Capture, Geometry)> {
    let flags = (tx, ctl, fps);
    match source {
        SourceSpec::Monitor(index) => {
            let m = Monitor::from_index(*index).map_err(|e| anyhow!("That display is not available ({e})"))?;
            let geo = Geometry {
                title: m.name().unwrap_or_else(|_| format!("Display {index}")),
                w: m.width().unwrap_or(0),
                h: m.height().unwrap_or(0),
            };
            let control = Handler::start_free_threaded(settings(m, flags)).map_err(|e| anyhow!("Could not start capturing the display ({e})"))?;
            Ok((Capture { control: Some(control) }, geo))
        }
        SourceSpec::Window(hwnd) => {
            let w = Window::from_raw_hwnd(*hwnd as *mut std::ffi::c_void);
            if !w.is_valid() {
                return Err(anyhow!("That window is no longer available."));
            }
            let rect = w.rect().map_err(|e| anyhow!("Could not read the window size ({e})"))?;
            let geo = Geometry {
                title: w.title().unwrap_or_else(|_| "Window".to_string()),
                w: (rect.right - rect.left).max(0) as u32,
                h: (rect.bottom - rect.top).max(0) as u32,
            };
            let control = Handler::start_free_threaded(settings(w, flags)).map_err(|e| anyhow!("Could not start capturing the window ({e})"))?;
            Ok((Capture { control: Some(control) }, geo))
        }
    }
}
