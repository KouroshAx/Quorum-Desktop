//! H.264 encoding through Windows Media Foundation. Windows ships a software encoder, and graphics
//! drivers (NVIDIA, AMD, Intel) add hardware ones; this tries a hardware encoder first so the game keeps
//! its processor time, and falls back to the built-in one.
//!
//! The two kinds work differently. A *synchronous* encoder is simply fed a picture and asked for output.
//! An *asynchronous* (usually hardware) one announces by event when it wants input and when output is
//! ready. Both are handled here behind one `encode` call.
//!
//! Nothing in this file can be tried outside Windows, so every step logs what it did.

use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use windows::core::Interface;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::{VARIANT, VT_UI4};

use super::annexb::{self, ParamSets};

/// Media Foundation stores a width/height or a ratio as two 32-bit numbers in one 64-bit attribute
/// (the C header has an inline helper for this that the Rust bindings do not include).
fn set_pair(attrs: &IMFMediaType, key: &windows::core::GUID, hi: u32, lo: u32) -> windows::core::Result<()> {
    unsafe { attrs.SetUINT64(key, ((hi as u64) << 32) | lo as u64) }
}

/// A 32-bit unsigned number in the form the codec settings interface takes.
fn variant_u32(v: u32) -> VARIANT {
    let mut var = VARIANT::default();
    unsafe {
        let inner = &mut *var.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = v;
    }
    var
}

pub struct H264Encoder {
    transform: IMFTransform,
    events: Option<IMFMediaEventGenerator>,
    codec: Option<ICodecAPI>,
    is_async: bool,
    provides_samples: bool,
    out_size: u32,
    fps: u32,
    frame_index: i64,
    /// Input requests the asynchronous encoder has announced and we have not used yet.
    need_input: u32,
    params: ParamSets,
    pub hardware: bool,
    pub name: String,
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = MFShutdown();
        }
    }
}

/// Take ownership of the activation objects `MFTEnumEx` returns and free its array.
unsafe fn take_activates(array: *mut Option<IMFActivate>, count: u32) -> Vec<IMFActivate> {
    let mut out = Vec::new();
    if array.is_null() {
        return out;
    }
    for i in 0..count as usize {
        // Moves the reference out, so it is released when the vector's items drop.
        if let Some(a) = std::ptr::read(array.add(i)) {
            out.push(a);
        }
    }
    CoTaskMemFree(Some(array as *const _));
    out
}

fn enumerate(flags: MFT_ENUM_FLAG) -> Vec<IMFActivate> {
    unsafe {
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        let mut array: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        match MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, Some(&input), Some(&output), &mut array, &mut count) {
            Ok(()) => take_activates(array, count),
            Err(e) => {
                tracing::debug!("share: MFTEnumEx failed: {e}");
                Vec::new()
            }
        }
    }
}

fn friendly_name(a: &IMFActivate) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let mut len = 0u32;
        if a.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut len)).is_ok() {
            return String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        }
    }
    "unknown encoder".to_string()
}

impl H264Encoder {
    /// Open an encoder for `w` x `h` NV12 pictures at `fps`, aiming for `bitrate_bps`.
    pub fn new(w: u32, h: u32, fps: u32, bitrate_bps: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| anyhow!("Media Foundation is not available ({e})"))?;
        }
        let mut last_error = String::from("no H.264 encoder found");
        // Hardware encoders first, then the software one that comes with Windows.
        let candidates: Vec<(bool, IMFActivate)> = enumerate(MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER)
            .into_iter()
            .map(|a| (true, a))
            .chain(enumerate(MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER).into_iter().map(|a| (false, a)))
            .collect();
        for (hardware, activate) in candidates {
            let name = friendly_name(&activate);
            match Self::open(&activate, hardware, name.clone(), w, h, fps, bitrate_bps) {
                Ok(enc) => {
                    tracing::info!("share: using {} H.264 encoder \"{name}\"", if hardware { "hardware" } else { "software" });
                    return Ok(enc);
                }
                Err(e) => {
                    tracing::warn!("share: encoder \"{name}\" could not be used: {e}");
                    last_error = format!("{name}: {e}");
                }
            }
        }
        unsafe {
            let _ = MFShutdown();
        }
        Err(anyhow!("No usable H.264 encoder ({last_error})"))
    }

    fn open(activate: &IMFActivate, hardware: bool, name: String, w: u32, h: u32, fps: u32, bitrate: u32) -> Result<Self> {
        unsafe {
            let transform: IMFTransform = activate.ActivateObject()?;

            // Asynchronous encoders must be unlocked before use.
            let mut is_async = false;
            if let Ok(attrs) = transform.GetAttributes() {
                if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    is_async = true;
                    attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
                }
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            }

            // Output (H.264) type first, then the input (NV12) type.
            let out_type = MFCreateMediaType()?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            set_pair(&out_type, &MF_MT_FRAME_SIZE, w, h)?;
            set_pair(&out_type, &MF_MT_FRAME_RATE, fps, 1)?;
            set_pair(&out_type, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
            // Tag the colours as BT.709 so the viewer's decoder shows them correctly.
            let _ = out_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = out_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
            transform.SetOutputType(0, &out_type, 0).map_err(|e| anyhow!("output type refused ({e})"))?;

            let in_type = MFCreateMediaType()?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            set_pair(&in_type, &MF_MT_FRAME_SIZE, w, h)?;
            set_pair(&in_type, &MF_MT_FRAME_RATE, fps, 1)?;
            set_pair(&in_type, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            let _ = in_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32);
            let _ = in_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32);
            transform.SetInputType(0, &in_type, 0).map_err(|e| anyhow!("input type refused ({e})"))?;

            // Rate control and latency, through the codec API. Not every encoder supports every
            // setting, so failures are only noted.
            let codec: Option<ICodecAPI> = transform.cast().ok();
            if let Some(c) = &codec {
                let set = |key: &windows::core::GUID, v: u32, what: &str| {
                    if let Err(e) = c.SetValue(key, &variant_u32(v)) {
                        tracing::debug!("share: encoder setting {what} not accepted: {e}");
                    }
                };
                set(&CODECAPI_AVLowLatencyMode, 1, "low latency");
                set(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32, "rate control");
                set(&CODECAPI_AVEncCommonMeanBitRate, bitrate, "bitrate");
                set(&CODECAPI_AVEncCommonMaxBitRate, bitrate.saturating_mul(3) / 2, "peak bitrate");
                set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0, "no B-frames");
                // A full picture is several times the size of a normal frame, so every one is a burst that has to queue behind
                // the connection's pacing. They are also sent whenever a viewer needs one, so the regular ones can be rare.
                set(&CODECAPI_AVEncMPVGOPSize, fps * 10, "keyframe interval");
            }

            let info = transform.GetOutputStreamInfo(0)?;
            let provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let out_size = info.cbSize.max(1 << 20);

            let events: Option<IMFMediaEventGenerator> = if is_async { transform.cast().ok() } else { None };
            if is_async && events.is_none() {
                return Err(anyhow!("asynchronous encoder without an event source"));
            }

            transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            // The encoder may state its SPS/PPS in the output type.
            let mut params = ParamSets::default();
            if let Ok(t) = transform.GetOutputCurrentType(0) {
                let mut buf = vec![0u8; 512];
                let mut got = 0u32;
                if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut buf, Some(&mut got)).is_ok() && got > 0 {
                    let header = &buf[..got as usize];
                    if annexb::has_start_code(header) {
                        params.seed(header);
                    }
                }
            }

            Ok(Self {
                transform,
                events,
                codec,
                is_async,
                provides_samples,
                out_size,
                fps,
                frame_index: 0,
                need_input: 0,
                params,
                hardware,
                name,
            })
        }
    }

    /// Change the average bitrate while running.
    pub fn set_bitrate(&mut self, bps: u32) {
        if let Some(c) = &self.codec {
            unsafe {
                let _ = c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &variant_u32(bps));
                let _ = c.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &variant_u32(bps.saturating_mul(3) / 2));
            }
        }
    }

    /// Encode one NV12 picture. Returns the access units that came out (usually one, sometimes none while
    /// the encoder is busy, as Annex B with parameter sets on keyframes) and whether each is a keyframe.
    pub fn encode(&mut self, nv12: &[u8], force_key: bool) -> Result<Vec<(Vec<u8>, bool)>> {
        let mut out: Vec<(Vec<u8>, bool)> = Vec::new();
        unsafe {
            if self.is_async {
                self.pump_events(&mut out, false)?;
                // Wait briefly for the encoder to ask for input; if it is overloaded, drop this picture.
                let deadline = Instant::now() + Duration::from_millis(60);
                while self.need_input == 0 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                    self.pump_events(&mut out, false)?;
                }
                if self.need_input == 0 {
                    tracing::debug!("share: encoder busy, dropping a picture");
                    return Ok(out);
                }
            }

            if force_key {
                if let Some(c) = &self.codec {
                    let _ = c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &variant_u32(1));
                }
            }

            let sample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32)?;
            {
                let mut ptr: *mut u8 = std::ptr::null_mut();
                buffer.Lock(&mut ptr, None, None)?;
                std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
                buffer.Unlock()?;
                buffer.SetCurrentLength(nv12.len() as u32)?;
            }
            sample.AddBuffer(&buffer)?;
            let duration = 10_000_000i64 / self.fps.max(1) as i64;
            sample.SetSampleTime(self.frame_index * duration)?;
            sample.SetSampleDuration(duration)?;
            self.frame_index += 1;

            self.transform.ProcessInput(0, &sample, 0).map_err(|e| anyhow!("the encoder refused a picture ({e})"))?;
            if self.is_async {
                self.need_input = self.need_input.saturating_sub(1);
                // Give it a moment to produce this picture's output.
                let deadline = Instant::now() + Duration::from_millis(25);
                let before = out.len();
                while out.len() == before && Instant::now() < deadline {
                    self.pump_events(&mut out, true)?;
                    if out.len() == before {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            } else {
                while let Some(au) = self.take_output()? {
                    self.finish_unit(au, &mut out);
                }
            }
        }
        Ok(out)
    }

    /// Handle every event the asynchronous encoder has queued. With `stop_after_output`, return as soon as
    /// one output was collected.
    unsafe fn pump_events(&mut self, out: &mut Vec<(Vec<u8>, bool)>, stop_after_output: bool) -> Result<()> {
        let Some(events) = self.events.clone() else { return Ok(()) };
        loop {
            let event = match events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(e) => e,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                Err(e) => return Err(anyhow!("encoder event error ({e})")),
            };
            let kind = event.GetType()?;
            if kind == METransformNeedInput.0 as u32 {
                self.need_input += 1;
            } else if kind == METransformHaveOutput.0 as u32 {
                if let Some(au) = self.take_output()? {
                    self.finish_unit(au, out);
                    if stop_after_output {
                        return Ok(());
                    }
                }
            } else if kind == MEError.0 as u32 {
                let status = event.GetStatus().map(|s| s.0).unwrap_or(0);
                return Err(anyhow!("the encoder reported an error (0x{:08x})", status as u32));
            }
        }
    }

    /// Fetch one finished access unit from the encoder, if there is one.
    unsafe fn take_output(&mut self) -> Result<Option<Vec<u8>>> {
        for _attempt in 0..2 {
            let mut own_sample: Option<IMFSample> = None;
            if !self.provides_samples {
                let s = MFCreateSample()?;
                let b = MFCreateMemoryBuffer(self.out_size)?;
                s.AddBuffer(&b)?;
                own_sample = Some(s);
            }
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(own_sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            let result = self.transform.ProcessOutput(0, &mut buffers, &mut status);
            let sample = ManuallyDrop::take(&mut buffers[0].pSample);
            let _events = ManuallyDrop::take(&mut buffers[0].pEvents);
            match result {
                Ok(()) => {
                    let Some(sample) = sample else { return Ok(None) };
                    let contiguous = sample.ConvertToContiguousBuffer()?;
                    let mut ptr: *mut u8 = std::ptr::null_mut();
                    let mut len = 0u32;
                    contiguous.Lock(&mut ptr, None, Some(&mut len))?;
                    let bytes = std::slice::from_raw_parts(ptr, len as usize).to_vec();
                    contiguous.Unlock()?;
                    return Ok(Some(bytes));
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // The encoder settled on a different output type; adopt it and ask again.
                    let t = self.transform.GetOutputAvailableType(0, 0)?;
                    self.transform.SetOutputType(0, &t, 0)?;
                    continue;
                }
                Err(e) => return Err(anyhow!("the encoder failed ({e})")),
            }
        }
        Ok(None)
    }

    fn finish_unit(&mut self, raw: Vec<u8>, out: &mut Vec<(Vec<u8>, bool)>) {
        let data = if annexb::has_start_code(&raw) {
            raw
        } else if let Some(converted) = annexb::avcc_to_annexb(&raw) {
            converted
        } else {
            tracing::warn!("share: the encoder produced data in an unknown format ({} bytes)", raw.len());
            return;
        };
        let (au, key) = self.params.process(&data);
        out.push((au, key));
    }
}
