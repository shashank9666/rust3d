#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
}

impl Mesh {
    pub fn center_radius(&self) -> (glam::Vec3, f32) {
        let mut low = glam::Vec3::splat(f32::INFINITY);
        let mut high = glam::Vec3::splat(f32::NEG_INFINITY);
        for v in &self.vertices {
            let p = glam::Vec3::from_array(v.position);
            low = low.min(p);
            high = high.max(p);
        }
        if !low.is_finite() || !high.is_finite() {
            return (glam::Vec3::ZERO, 1.);
        }
        (
            low * 0.5 + high * 0.5,
            ((high - low).length() * 0.5).max(0.01),
        )
    }
}
