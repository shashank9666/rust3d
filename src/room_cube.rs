//! Cube-map filtering shared by baked room probes and optional sky IBL.
//! Face order and handedness follow wgpu's cube texture sampling convention.
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub(super) const DIFFUSE_KERNEL: [f32; 9] =
    [1., 2. / 3., 2. / 3., 2. / 3., 0.25, 0.25, 0.25, 0.25, 0.25];

pub(crate) fn sh_basis(d: Vec3) -> [f32; 9] {
    [
        0.2820948,
        0.48860252 * d.y,
        0.48860252 * d.z,
        0.48860252 * d.x,
        1.0925485 * d.x * d.y,
        1.0925485 * d.y * d.z,
        0.31539157 * (3. * d.z * d.z - 1.),
        1.0925485 * d.x * d.z,
        0.54627424 * (d.x * d.x - d.y * d.y),
    ]
}

fn face_direction(face: usize, s: f32, t: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1., -t, -s),
        1 => Vec3::new(-1., -t, s),
        2 => Vec3::new(s, 1., t),
        3 => Vec3::new(s, -1., -t),
        4 => Vec3::new(s, -t, 1.),
        _ => Vec3::new(-s, -t, -1.),
    }
    .normalize()
}

pub(super) fn from_direction(d: Vec3) -> (usize, Vec2) {
    let a = d.abs();
    let (face, u, v, major) = if a.x >= a.y.max(a.z) {
        if d.x > 0. {
            (0, -d.z, -d.y, a.x)
        } else {
            (1, d.z, -d.y, a.x)
        }
    } else if a.y >= a.z {
        if d.y > 0. {
            (2, d.x, d.z, a.y)
        } else {
            (3, d.x, -d.z, a.y)
        }
    } else if d.z > 0. {
        (4, d.x, -d.y, a.z)
    } else {
        (5, -d.x, -d.y, a.z)
    };
    (face, Vec2::new(u, v) / (2. * major) + 0.5)
}

fn grid(edge: u32) -> impl Iterator<Item = (Vec3, f32)> {
    (0..6).flat_map(move |face| {
        (0..edge).flat_map(move |y| {
            (0..edge).map(move |x| {
                let s = (x as f32 + 0.5) * 2. / edge as f32 - 1.;
                let t = (y as f32 + 0.5) * 2. / edge as f32 - 1.;
                let denom: f32 = 1. + s * s + t * t;
                (face_direction(face, s, t), 1. / (denom * denom.sqrt()))
            })
        })
    })
}

/// CPU room rays vary greatly in cost: a sky miss is cheap; following
/// several diffuse bounces through an interior is not. Share short tiles
/// rather than assigning a mostly blocked cube face to one worker. Each
/// tile owns its output slice; floating-point reductions stay serial.
fn room_samples<T: Default + Clone + Send>(
    edge: u32,
    workers: usize,
    lookup: impl Fn(Vec3) -> T + Sync,
) -> Vec<T> {
    debug_assert!(edge.is_power_of_two());
    if edge < 16 || workers <= 1 {
        return grid(edge).map(|(ray, _)| lookup(ray)).collect();
    }

    const TILE: usize = 64;
    let directions: Vec<_> = grid(edge).map(|(ray, _)| ray).collect();
    let mut out = vec![T::default(); directions.len()];
    let tiles = std::sync::Mutex::new(
        directions.chunks(TILE).zip(out.chunks_mut(TILE)),
    );
    let work = || loop {
        // Release the lock before tracing or other lanes can't progress.
        let next = tiles.lock().expect("room capture tiles").next();
        let Some((rays, pixels)) = next else { break };
        for (&ray, pixel) in rays.iter().zip(pixels) {
            *pixel = lookup(ray);
        }
    };
    std::thread::scope(|scope| {
        // The bake thread participates. If another thread can't be created
        // the existing workers can finish all remaining tiles.
        for _ in 1..workers.min(4) {
            if std::thread::Builder::new().spawn_scoped(scope, &work).is_err() {
                break;
            }
        }
        work();
    });
    out
}

fn room_workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// One CPU capture in linear radiance units.
pub(crate) struct Cube {
    edge: u32,
    values: Vec<Vec3>,
}

impl Cube {
    pub(crate) fn capture(edge: u32, mut lookup: impl FnMut(Vec3) -> Vec3) -> Self {
        debug_assert!(edge.is_power_of_two());
        Self {
            edge,
            values: grid(edge)
                .map(|(ray, _)| lookup(ray).clamp(Vec3::ZERO, Vec3::splat(65504.)))
                .collect(),
        }
    }

    /// Pack the visible backdrop without prefiltering a second GGX chain.
    pub(crate) fn into_radiance(self) -> Vec<u16> {
        pack_radiance(self.values.into_iter())
    }

    /// Only for the expensive ray-traced room bake. HDR image lookups
    /// and stateful callbacks continue to use the serial capture above.
    pub(super) fn capture_room(edge: u32, lookup: impl Fn(Vec3) -> Vec3 + Sync) -> Self {
        let values = room_samples(edge, room_workers(), |ray| {
            lookup(ray).clamp(Vec3::ZERO, Vec3::splat(65504.))
        });
        Self { edge, values }
    }

    pub(crate) fn capture_with_distance(
        edge: u32, lookup: impl Fn(Vec3) -> (Vec3, f32) + Sync,
    ) -> (Self, Vec<u16>) {
        let samples = room_samples(edge, room_workers(), |ray| {
            let (rgb, depth) = lookup(ray);
            (rgb.clamp(Vec3::ZERO, Vec3::splat(65504.)), to_f16(depth))
        });
        let (values, distances) = samples.into_iter().unzip();
        (Self { edge, values }, distances)
    }

    // One traversal per ray. Only HDR emitter bakes need a second RGB
    // stream: reflections keep full radiance, diffuse uses weighted emission.
    pub(super) fn capture_split(
        edge: u32, lookup: impl Fn(Vec3) -> (Vec3, f32, Vec3) + Sync,
    ) -> (Self, Vec<u16>, Self) {
        let samples = room_samples(edge, room_workers(), lookup);
        let (mut rgb, mut depth, mut diffuse) = (
            Vec::with_capacity(samples.len()), Vec::with_capacity(samples.len()),
            Vec::with_capacity(samples.len()),
        );
        for (color, d, weighted) in samples {
            rgb.push(color.clamp(Vec3::ZERO, Vec3::splat(65504.)));
            depth.push(to_f16(d));
            diffuse.push(weighted.clamp(Vec3::ZERO, Vec3::splat(65504.)));
        }
        (Self { edge, values: rgb }, depth, Self { edge, values: diffuse })
    }

    fn sample(&self, dir: Vec3) -> Vec3 {
        let (face, uv) = from_direction(dir);
        let pixel = uv * self.edge as f32 - 0.5;
        let frac = pixel - pixel.floor();
        let pixel = pixel.floor().as_ivec2();
        let fetch = |x: i32, y: i32| {
            if (0..self.edge as i32).contains(&x) && (0..self.edge as i32).contains(&y) {
                self.values
                    [(face * self.edge as usize + y as usize) * self.edge as usize + x as usize]
            } else {
                // Seam taps project onto the adjoining cube face.
                let (other, uv) = from_direction(face_direction(
                    face,
                    (x as f32 + 0.5) * 2. / self.edge as f32 - 1.,
                    (y as f32 + 0.5) * 2. / self.edge as f32 - 1.,
                ));
                let p = (uv * self.edge as f32)
                    .as_uvec2()
                    .min(glam::UVec2::splat(self.edge - 1));
                self.values[(other * self.edge as usize + p.y as usize) * self.edge as usize
                    + p.x as usize]
            }
        };
        fetch(pixel.x, pixel.y)
            .lerp(fetch(pixel.x + 1, pixel.y), frac.x)
            .lerp(
                fetch(pixel.x, pixel.y + 1).lerp(fetch(pixel.x + 1, pixel.y + 1), frac.x),
                frac.y,
            )
    }

    /// SH projection followed by normalized cosine-kernel convolution.
    pub(crate) fn diffuse(&self) -> [[f32; 4]; 9] {
        let mut coeff = [Vec3::ZERO; 9];
        let mut sum = 0.;
        for ((d, weight), &radiance) in grid(self.edge).zip(&self.values) {
            sum += weight;
            for ((coefficient, basis), convolution) in coeff.iter_mut().zip(sh_basis(d)).zip(DIFFUSE_KERNEL) {
                *coefficient += radiance * (basis * weight * convolution);
            }
        }
        coeff.map(|c| (c * (4. * PI / sum)).extend(0.).to_array())
    }

    /// Prefilter an authored HDRI with a footprint for every importance sample.
    /// Directly sampling base-level texels with a short equidistant quadrature
    /// misses small bright sources and imprints the quadrature on satin highlights.
    /// A mip pyramid of linear radiance is used only for integrating the rough
    /// lobes. Level zero (mirror and background) remains bit-for-bit unchanged.
    pub(crate) fn environment_mips(&self) -> Vec<(u32, Vec<u16>)> {
        let mut source = vec![Self { edge: self.edge, values: self.values.clone() }];
        while let Some(prev) = source.last() {
            if prev.edge <= 1 { break; }
            let edge = prev.edge / 2;
            let mut values = Vec::with_capacity((6 * edge * edge) as usize);
            let stride = prev.edge as usize;
            let weight = |x: usize, y: usize| {
                let u = (x as f32 + 0.5) * 2. / prev.edge as f32 - 1.;
                let v = (y as f32 + 0.5) * 2. / prev.edge as f32 - 1.;
                let s = 1. + u*u + v*v;
                1. / (s * s.sqrt())
            };
            for face in 0..6 {
                for y in 0..edge as usize {
                    for x in 0..edge as usize {
                        let mut sum = Vec3::ZERO;
                        let mut mass = 0.;
                        for (ox, oy) in [(0,0), (1,0), (0,1), (1,1)] {
                            let (sx, sy) = (x * 2 + ox, y * 2 + oy);
                            let w = weight(sx, sy);
                            sum += prev.values[(face * stride + sy) * stride + sx] * w;
                            mass += w;
                        }
                        values.push(sum / mass);
                    }
                }
            }
            source.push(Self { edge, values });
        }
        let texel_area = 4. * PI / (6. * self.edge.pow(2) as f32);
        let last = (source.len() - 1) as f32;
        const TAPS: u32 = 128;
        (0..source.len()).map(|level| {
            let edge = source[level].edge;
            if level == 0 { return (edge, pack_radiance(self.values.iter().copied())); }
            let rough = level as f32 / last;
            let alpha2 = rough.powi(4);
            let taps: Vec<_> = (0..TAPS).filter_map(|i| {
                let azimuth = TAU * (i as f32 + 0.5) / TAPS as f32;
                let r = i.reverse_bits() as f64 * (1. / 4294967296.);
                let hz_sq = (1. - r as f32) / (1. + (alpha2 - 1.) * r as f32);
                let sz = 2. * hz_sq - 1.;
                if sz <= 0. { return None; }
                let lateral = 2. * (hz_sq * (1. - hz_sq)).max(0.).sqrt();
                let ray = Vec3::new(lateral * azimuth.cos(), lateral * azimuth.sin(), sz);
                // Reflection half vectors drawn from D(H)*NdotH. With V=N,
                // the Jacobian to the reflected ray gives pdf(L)=D(H)/4.
                let den = 1. - hz_sq * (1. - alpha2);
                let pdf = alpha2 / (4. * PI * den * den);
                let area = 1. / (TAPS as f32 * pdf);
                let lod = (0.5 * (area / texel_area).log2()).clamp(0.,last);
                Some((ray,lod))
            }).collect();
            let norm = taps.iter().map(|(l,_)| l.z).sum::<f32>();
            let radiance = grid(edge).map(|(n,_)| {
                let right = (if n.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y }).cross(n).normalize();
                let up = n.cross(right);
                taps.iter().map(|(l,lod)| {
                    let ray = right*l.x + up*l.y + n*l.z;
                    let level = lod.floor() as usize;
                    let mix = lod - level as f32;
                    let near = source[level].sample(ray);
                    let value = if mix > 0. { near.lerp(source[level+1].sample(ray),mix) } else { near };
                    value*l.z
                }).sum::<Vec3>() / norm
            });
            (edge,pack_radiance(radiance))
        }).collect()
    }

    /// Prefilter GGX radiance for roughness = level / (mips - 1). The split-sum
    /// approximation treats V=N for convolution. The runtime handles Fresnel.
    pub(crate) fn mips(&self) -> Vec<(u32, Vec<u16>)> {
        let count = self.edge.ilog2() + 1;
        (0..count)
            .map(|level| {
                let edge = self.edge >> level;
                let values: Vec<Vec3> = if level == 0 {
                    self.values.clone()
                } else {
                    // Reuse the local low-discrepancy sample set for every texel.
                    let roughness = level as f32 / (count - 1) as f32;
                    let alpha2 = roughness.powi(4);
                    let taps: Vec<_> = (0u32..64)
                        .filter_map(|i| {
                            let phi = TAU * (i as f32 + 0.5) / 64.;
                            let u = i.reverse_bits() as f64 * (1.0 / 4294967296.0);
                            let c = ((1. - u as f32) / (1. + (alpha2 - 1.) * u as f32)).sqrt();
                            let s = (1. - c * c).max(0.).sqrt();
                            let l = Vec3::new(
                                phi.cos() * s * 2. * c,
                                phi.sin() * s * 2. * c,
                                2. * c * c - 1.,
                            );
                            (l.z > 0.).then_some(l)
                        })
                        .collect();
                    let sum = taps.iter().map(|tap| tap.z).sum::<f32>();
                    grid(edge)
                        .map(|(n, _)| {
                            let up = if n.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
                            let u = up.cross(n).normalize();
                            let v = n.cross(u);
                            taps.iter()
                                .map(|l| self.sample(u * l.x + v * l.y + n * l.z) * l.z)
                                .sum::<Vec3>()
                                / sum
                        })
                        .collect()
                };
                (
                    edge,
                    values
                        .into_iter()
                        .flat_map(|v| [to_f16(v.x), to_f16(v.y), to_f16(v.z), 0x3c00])
                        .collect(),
                )
            })
            .collect()
    }
}

fn pack_radiance(values: impl Iterator<Item = Vec3>) -> Vec<u16> {
    values.flat_map(|v| [to_f16(v.x),to_f16(v.y),to_f16(v.z),0x3c00]).collect()
}

/// IEEE binary16 for finite nonnegative linear-light samples, rounded to the
/// nearest representable value with ties to even. RGB16F is filterable in wgpu.
pub(crate) fn to_f16(x: f32) -> u16 {
    let b = x.clamp(0., 65504.).to_bits();
    let e = ((b >> 23) & 255) as i32 - 112;
    if e < -10 {
        return 0;
    }
    if e <= 0 {
        let sig = (b & 0x007fffff) | 0x00800000;
        let shift = 14 - e;
        ((sig + (1 << (shift - 1)) - 1 + ((sig >> shift) & 1)) >> shift) as u16
    } else {
        let mantissa = (b & 0x007fffff) + 0xfff + ((b >> 13) & 1);
        (((e as u32) << 10) + (mantissa >> 13)) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_tiles_keep_every_direction_in_order_with_or_without_workers() {
        for edge in [8, 16, 32, 64] {
            let expected: Vec<_> = grid(edge).map(|(ray, _)| ray).collect();
            for workers in [1, 2, 3, 4, 9] {
                let calls = std::sync::atomic::AtomicUsize::new(0);
                let actual = room_samples(edge, workers, |ray| {
                    calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    ray
                });
                assert_eq!(actual, expected);
                assert_eq!(calls.into_inner(), expected.len());
            }
        }
    }

    #[test]
    fn room_radiance_keeps_serial_hdr_clamping_and_irradiance() {
        let lookup = |d: Vec3| Vec3::new(d.x, d.y + 1., (d.z + 1.) * 65504.);
        let serial = Cube::capture(32, lookup);
        let tiled = Cube::capture_room(32, lookup);
        assert_eq!(serial.values, tiled.values);
        assert_eq!(serial.diffuse(), tiled.diffuse());
        assert_eq!(serial.mips(), tiled.mips());
    }

    #[test]
    fn parallel_depth_cube_respects_serial_face_order() {
        let lookup = |d: Vec3| ((d+1.)*0.25,(d.z+1.)*0.4+0.1);
        let serial = Cube::capture(16, |d|lookup(d).0);
        let (parallel, depth) = Cube::capture_with_distance(16,lookup);
        assert_eq!(serial.mips()[0],parallel.mips()[0]);
        assert_eq!(depth,grid(16).map(|(d,_)|to_f16(lookup(d).1)).collect::<Vec<_>>());
    }

    #[test]
    fn environment_mips_keep_mirror_and_do_not_change_uniform_energy() {
        let color = Vec3::new(0.25,0.5,4.);
        let cube = Cube::capture(16, |_| color);
        let mips = cube.environment_mips();
        assert_eq!(mips.first(), cube.mips().first());
        assert!(mips.iter().all(|(_, data)| data.chunks_exact(4)
            .all(|value| value == [to_f16(color.x),to_f16(color.y),to_f16(color.z),0x3c00])));
    }

    #[test]
    fn constant_sky_has_constant_irradiance_and_mips() {
        let cube = Cube::capture(16, |_| Vec3::new(0.25, 0.75, 6.));
        let sh = cube.diffuse();
        for d in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Z] {
            let rgb: Vec3 = sh_basis(d)
                .into_iter()
                .zip(sh)
                .map(|(b, c)| Vec3::new(c[0], c[1], c[2]) * b)
                .sum();
            assert!((rgb - Vec3::new(0.25, 0.75, 6.)).length() < 0.001);
        }
        let mips = cube.mips();
        assert_eq!(mips.last().unwrap().0, 1);
        assert!(mips
            .iter()
            .all(|(edge, v)| v.len() == 6 * 4 * (*edge as usize).pow(2)
                && v.chunks_exact(4)
                    .all(|p| p == [0x3400, 0x3a00, 0x4600, 0x3c00])));
        assert_eq!(to_f16(2f32.powi(-24)), 1);
    }

    #[test]
    fn face_axes_encode_and_seams_remain_in_correct_direction() {
        let cube = Cube::capture(32, |d| d * 0.5 + 0.5);
        for d in grid(37).map(|(d, _)| d) {
            assert!((cube.sample(d) - (d * 0.5 + 0.5)).length() < 0.01, "{d:?}");
        }
    }
}
