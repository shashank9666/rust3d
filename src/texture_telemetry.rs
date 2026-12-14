//! Payload accounting for renderer-owned material textures. This reports
//! Rust3D allocations, not driver residency, alignment overhead, or VRAM.
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextureFootprint {
    pub textures: u32,
    pub levels: u32,
    pub base_bytes: u64,
    pub mip_bytes: u64,
}

impl TextureFootprint {
    pub fn add_rgba8(&mut self, width: u32, height: u32, levels: u32, payload_bytes: usize) {
        let base = u64::from(width) * u64::from(height) * 4;
        debug_assert!((payload_bytes as u64) >= base);
        self.textures += 1;
        self.levels += levels;
        self.base_bytes += base;
        self.mip_bytes += payload_bytes as u64 - base;
    }

    pub fn bytes(self) -> u64 { self.base_bytes + self.mip_bytes }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextureMemory {
    pub live: TextureFootprint,
    pub peak_bytes: u64,
    pub uploaded_bytes: u64,
}

#[derive(Clone, Default)]
pub(crate) struct TextureMeter(Arc<Mutex<TextureMemory>>);

impl TextureMeter {
    pub(crate) fn snapshot(&self) -> TextureMemory {
        *self.0.lock().expect("texture meter")
    }

    pub(crate) fn track(&self, footprint: TextureFootprint) -> Option<Arc<TextureLease>> {
        if footprint.textures == 0 { return None; }
        let mut metrics = self.0.lock().expect("texture meter");
        metrics.live.textures += footprint.textures;
        metrics.live.levels += footprint.levels;
        metrics.live.base_bytes += footprint.base_bytes;
        metrics.live.mip_bytes += footprint.mip_bytes;
        metrics.peak_bytes = metrics.peak_bytes.max(metrics.live.bytes());
        metrics.uploaded_bytes += footprint.bytes();
        Some(Arc::new(TextureLease { meter: self.clone(), footprint }))
    }
}

// Bind groups own the real GPU references; this token follows their CPU
// lifetime, including re-use by posed meshes and movie scene snapshots.
pub(crate) struct TextureLease {
    meter: TextureMeter,
    footprint: TextureFootprint,
}

impl Drop for TextureLease {
    fn drop(&mut self) {
        let mut metrics = self.meter.0.lock().expect("texture meter");
        metrics.live.textures -= self.footprint.textures;
        metrics.live.levels -= self.footprint.levels;
        metrics.live.base_bytes -= self.footprint.base_bytes;
        metrics.live.mip_bytes -= self.footprint.mip_bytes;
    }
}

#[test]
fn texture_meter_counts_retained_and_replaced_texture_payloads_once() {
    let meter = TextureMeter::default();
    let mut f = TextureFootprint::default();
    f.add_rgba8(5, 3, 3, 72); // 5x3 + 2x1 + 1x1
    let allocation = meter.track(f).unwrap();
    let borrowed_mesh = allocation.clone();
    assert_eq!(meter.snapshot().live, f);
    drop(allocation);
    assert_eq!(meter.snapshot().live, f);
    let replacement = meter.track(f).unwrap();
    assert_eq!(meter.snapshot().peak_bytes, 144);
    drop(borrowed_mesh);
    assert_eq!(meter.snapshot().live, f);
    drop(replacement);
    assert_eq!(meter.snapshot().live.bytes(), 0);
    assert_eq!(meter.snapshot().uploaded_bytes, 144);
}

