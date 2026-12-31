//! H.264 "Annex B" helpers: the byte-stream format with `00 00 01` start codes that encoders produce,
//! RTP carries and the browser's video decoder accepts.
//!
//! Self-contained (std only) so it can be tested on its own.

pub const NAL_SLICE_NON_IDR: u8 = 1;
pub const NAL_SLICE_IDR: u8 = 5;
pub const NAL_SPS: u8 = 7;
pub const NAL_PPS: u8 = 8;

/// Split an Annex B buffer into NAL units, without their start codes. Accepts 3 and 4 byte start codes.
pub fn split_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts: Vec<(usize, usize)> = Vec::new(); // (position of start code, length of start code)
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                starts.push((i, 3));
                i += 3;
                continue;
            }
            if i + 4 <= data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                starts.push((i, 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::with_capacity(starts.len());
    for (n, (pos, len)) in starts.iter().enumerate() {
        let begin = pos + len;
        let mut end = starts.get(n + 1).map(|s| s.0).unwrap_or(data.len());
        // Trailing zero bytes belong to the next start code or are padding.
        while end > begin && data[end - 1] == 0 {
            end -= 1;
        }
        if end > begin {
            out.push(&data[begin..end]);
        }
    }
    out
}

pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map(|b| b & 0x1f).unwrap_or(0)
}

/// Join NAL units into one Annex B access unit (4 byte start codes).
pub fn join_nals<'a>(nals: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nals {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(n);
    }
    out
}

/// True if the data starts with an Annex B start code.
pub fn has_start_code(data: &[u8]) -> bool {
    data.starts_with(&[0, 0, 1]) || data.starts_with(&[0, 0, 0, 1])
}

/// Convert length-prefixed H.264 (the "AVCC" form, 4 byte lengths) to Annex B. Some encoders produce it.
/// Returns None if the lengths do not add up.
pub fn avcc_to_annexb(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut i = 0;
    while i + 4 <= data.len() {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        i += 4;
        if len == 0 || i + len > data.len() {
            return None;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
    }
    if i == data.len() && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// True if the access unit contains an IDR slice (a frame that can be decoded on its own).
pub fn is_keyframe(au: &[u8]) -> bool {
    split_nals(au).iter().any(|n| nal_type(n) == NAL_SLICE_IDR)
}

/// "avc1.PPCCLL" as the browser's decoder wants it, from a sequence parameter set (with NAL header).
pub fn codec_string(sps: &[u8]) -> Option<String> {
    if sps.len() < 4 || nal_type(sps) != NAL_SPS {
        return None;
    }
    Some(format!("avc1.{:02x}{:02x}{:02x}", sps[1], sps[2], sps[3]))
}

/// Remembers the latest SPS/PPS and makes sure every keyframe carries them, because a viewer that joins
/// (or recovers from loss) at a keyframe needs them to start decoding.
#[derive(Default)]
pub struct ParamSets {
    pub sps: Option<Vec<u8>>,
    pub pps: Option<Vec<u8>>,
}

impl ParamSets {
    /// Seed from the encoder's sequence header (an Annex B blob with SPS and PPS), if it gives one.
    pub fn seed(&mut self, header: &[u8]) {
        for n in split_nals(header) {
            self.remember(n);
        }
    }

    fn remember(&mut self, nal: &[u8]) {
        match nal_type(nal) {
            NAL_SPS => self.sps = Some(nal.to_vec()),
            NAL_PPS => self.pps = Some(nal.to_vec()),
            _ => {}
        }
    }

    /// Returns the access unit (with SPS/PPS added in front of a keyframe that lacks them) and whether it
    /// is a keyframe.
    pub fn process(&mut self, au: &[u8]) -> (Vec<u8>, bool) {
        let nals = split_nals(au);
        let mut has_sps = false;
        let mut has_pps = false;
        let mut key = false;
        for n in &nals {
            match nal_type(n) {
                NAL_SPS => {
                    has_sps = true;
                    self.remember(n);
                }
                NAL_PPS => {
                    has_pps = true;
                    self.remember(n);
                }
                NAL_SLICE_IDR => key = true,
                _ => {}
            }
        }
        if !key || (has_sps && has_pps) {
            return (join_nals(nals.iter().copied()), key);
        }
        let mut list: Vec<&[u8]> = Vec::new();
        if !has_sps {
            if let Some(s) = &self.sps {
                list.push(s);
            }
        }
        if !has_pps {
            if let Some(p) = &self.pps {
                list.push(p);
            }
        }
        list.extend(nals.iter().copied());
        (join_nals(list), key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nal(t: u8, len: usize) -> Vec<u8> {
        let mut v = vec![0x60 | t];
        v.extend((0..len).map(|i| (i % 200) as u8 + 1)); // never zero, so no accidental start codes
        v
    }

    #[test]
    fn splits_mixed_start_codes() {
        let a = nal(NAL_SPS, 10);
        let b = nal(NAL_PPS, 4);
        let c = nal(NAL_SLICE_IDR, 300);
        let mut buf = vec![0, 0, 0, 1];
        buf.extend(&a);
        buf.extend([0, 0, 1]);
        buf.extend(&b);
        buf.extend([0, 0, 0, 1]);
        buf.extend(&c);
        let parts = split_nals(&buf);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], &a[..]);
        assert_eq!(parts[1], &b[..]);
        assert_eq!(parts[2], &c[..]);
        assert!(is_keyframe(&buf));
    }

    #[test]
    fn delta_frame_is_not_a_keyframe() {
        let buf = join_nals([&nal(NAL_SLICE_NON_IDR, 50)[..]]);
        assert!(!is_keyframe(&buf));
    }

    #[test]
    fn keyframes_get_parameter_sets() {
        let sps = nal(NAL_SPS, 12);
        let pps = nal(NAL_PPS, 5);
        let idr = nal(NAL_SLICE_IDR, 80);
        let delta = nal(NAL_SLICE_NON_IDR, 40);
        let mut p = ParamSets::default();
        p.seed(&join_nals([&sps[..], &pps[..]]));

        // A bare IDR gets SPS and PPS in front.
        let (out, key) = p.process(&join_nals([&idr[..]]));
        assert!(key);
        let parts = split_nals(&out);
        assert_eq!(parts.len(), 3);
        assert_eq!(nal_type(parts[0]), NAL_SPS);
        assert_eq!(nal_type(parts[1]), NAL_PPS);
        assert_eq!(parts[2], &idr[..]);

        // An IDR that already has them is left alone.
        let full = join_nals([&sps[..], &pps[..], &idr[..]]);
        let (out2, key2) = p.process(&full);
        assert!(key2);
        assert_eq!(out2, full);

        // Delta frames pass through.
        let d = join_nals([&delta[..]]);
        let (out3, key3) = p.process(&d);
        assert!(!key3);
        assert_eq!(out3, d);
    }

    #[test]
    fn avcc_converts_and_rejects_bad_lengths() {
        let a = nal(NAL_SPS, 10);
        let b = nal(NAL_SLICE_IDR, 30);
        let mut avcc = Vec::new();
        for n in [&a, &b] {
            avcc.extend((n.len() as u32).to_be_bytes());
            avcc.extend(n.iter());
        }
        let annex = avcc_to_annexb(&avcc).unwrap();
        assert!(has_start_code(&annex));
        let parts = split_nals(&annex);
        assert_eq!(parts, vec![&a[..], &b[..]]);
        assert!(!has_start_code(&avcc));
        avcc.truncate(avcc.len() - 3);
        assert!(avcc_to_annexb(&avcc).is_none());
    }

    #[test]
    fn codec_string_from_sps() {
        // High profile (100 = 0x64), no constraint flags, level 4.0 (0x28).
        let sps = [0x67, 0x64, 0x00, 0x28, 0xac];
        assert_eq!(codec_string(&sps).as_deref(), Some("avc1.640028"));
        assert_eq!(codec_string(&[0x68, 1, 2, 3]), None);
    }
}
