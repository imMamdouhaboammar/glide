//! Change-gated screen frame ring buffer to eliminate idle token burn.

use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub width: u32,
    pub height: u32,
    pub digest: [u8; 32],
    pub bytes: Vec<u8>,
}

impl Frame {
    pub fn from_bytes(seq: u64, timestamp_ms: u64, width: u32, height: u32, bytes: Vec<u8>) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let digest: [u8; 32] = hasher.finalize().into();
        Self {
            seq,
            timestamp_ms,
            width,
            height,
            digest,
            bytes,
        }
    }
}

/// Drops identical or near-identical frames before they reach a vision model.
pub struct FrameGate {
    last_digest: Option<[u8; 32]>,
    last_bytes: Option<Vec<u8>>,
    min_change_ratio: f64,
}

impl FrameGate {
    pub fn new(min_change_ratio: f64) -> Self {
        Self {
            last_digest: None,
            last_bytes: None,
            min_change_ratio: min_change_ratio.clamp(0.0, 1.0),
        }
    }

    /// Returns true if the frame changed enough to warrant model inference.
    pub fn should_emit(&mut self, frame: &Frame) -> bool {
        if self.last_digest == Some(frame.digest) {
            return false;
        }
        if let Some(prev) = &self.last_bytes
            && prev.len() == frame.bytes.len()
            && !prev.is_empty()
        {
            let diff_bytes = prev
                .iter()
                .zip(&frame.bytes)
                .filter(|(a, b)| a != b)
                .count();
            let ratio = diff_bytes as f64 / prev.len() as f64;
            if ratio < self.min_change_ratio {
                return false;
            }
        }
        self.last_digest = Some(frame.digest);
        self.last_bytes = Some(frame.bytes.clone());
        true
    }
}

/// Bounded ring buffer of recent changed frames.
pub struct FrameRing {
    capacity: usize,
    frames: VecDeque<Frame>,
}

impl FrameRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            frames: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn push(&mut self, frame: Frame) {
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    pub fn latest(&self) -> Option<&Frame> {
        self.frames.back()
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_identical_frames() {
        let mut gate = FrameGate::new(0.02);
        let f1 = Frame::from_bytes(1, 100, 100, 100, vec![10; 1000]);
        let f2 = Frame::from_bytes(2, 200, 100, 100, vec![10; 1000]);
        assert!(gate.should_emit(&f1));
        assert!(!gate.should_emit(&f2));
    }

    #[test]
    fn emits_when_change_exceeds_threshold() {
        let mut gate = FrameGate::new(0.05);
        let f1 = Frame::from_bytes(1, 100, 10, 10, vec![0; 100]);
        let mut data = vec![0; 100];
        for b in &mut data[..10] {
            *b = 255;
        }
        let f2 = Frame::from_bytes(2, 200, 10, 10, data);
        assert!(gate.should_emit(&f1));
        assert!(gate.should_emit(&f2));
    }
}
