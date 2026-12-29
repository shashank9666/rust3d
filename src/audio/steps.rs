//! Runtime foot contacts use short, original effects. The sound generator is
//! deterministic and pure; hardware output never runs on the render thread.
#[cfg(any(test, windows))]
pub(super) const RATE: u32 = 48_000;
#[cfg(any(test, windows))]
const SAMPLES: usize = (RATE as usize * 160) / 1000;

pub(crate) struct StepPlayer {
    pub(crate) enabled: bool,
    pub(crate) error: Option<String>,
    #[cfg(windows)]
    gain: f32,
    #[cfg(windows)]
    worker: Option<native::Worker>,
}

impl StepPlayer {
    pub(crate) fn new(gain: f32) -> Self {
        Self {
            enabled: cfg!(windows) && gain > 0.,
            error: None,
            #[cfg(windows)]
            gain,
            #[cfg(windows)]
            worker: None,
        }
    }

    pub(crate) fn play(&mut self, speed: f32) {
        if !self.enabled || self.error.is_some() || !speed.is_finite() { return; }
        #[cfg(windows)]
        {
            if self.worker.is_none() {
                match native::Worker::new(self.gain) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(error) => { self.error = Some(error.to_string()); return; }
                }
            }
            if let Some(worker) = &self.worker {
                self.error = worker.post(speed);
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        #[cfg(windows)]
        if let Some(worker) = &self.worker { worker.stop(); }
    }
}

/// A soft heel thud and short sole scrape. No loops or generated music.
/// Running raises the gain and shortens the gap between heel and sole.
#[cfg(any(test, windows))]
pub(super) fn render_contact(speed: f32, gain: f32, variant: u32) -> Vec<u8> {
    let force = ((speed - 1.2) / 3.8).clamp(0., 1.);
    let mut seed = variant.wrapping_mul(7919).wrapping_add(0x6ca41e21);
    let freq = 82. + 5. * (variant % 5) as f32 + 15. * force;
    let sole_at = 0.034 - 0.011 * force;
    let volume = if gain.is_finite() { gain.clamp(0., 1.) } else { 0. };
    let mut low = 0.;
    let mut body = 0.;
    let mut bytes = Vec::with_capacity(SAMPLES * 2);
    for i in 0..SAMPLES {
        let t = i as f32 / RATE as f32;
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let n = (seed >> 8) as f32 / 8_388_608. - 1.;
        low += 0.043 * (n - low);
        body += 0.22 * (n - body);
        let heel = (freq * std::f32::consts::TAU * t).sin() * (-t * 80.).exp();
        let texture = (body - low) * (-t * 97.).exp();
        let sole_t = (t - sole_at).max(0.);
        let scrape = (body - low * 0.65) * (sole_t * 380.).min(1.) * (-sole_t * 43.).exp();
        let edges = (t * 620.).min(1.) * (((SAMPLES - 1 - i) as f32) / 680.).min(1.);
        let out = (0.39 * heel + 0.28 * texture + 0.33 * scrape)
            * edges * volume * (0.59 + 0.41 * force);
        bytes.extend_from_slice(&((out * i16::MAX as f32).round() as i16).to_le_bytes());
    }
    bytes
}

#[cfg(windows)]
mod native {
    use super::{render_contact, RATE};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, SyncSender, RecvTimeoutError},
        },
        time::{Duration, Instant},
    };

    struct Trigger { speed: f32, epoch: u64 }
    pub(super) struct Worker {
        send: SyncSender<Trigger>,
        errors: Receiver<String>,
        epoch: Arc<AtomicU64>,
    }

    impl Worker {
        pub fn new(gain: f32) -> std::io::Result<Self> {
            let (send, receive) = mpsc::sync_channel::<Trigger>(1);
            let (send_error, errors) = mpsc::sync_channel(1);
            let epoch = Arc::new(AtomicU64::new(0));
            let generation = Arc::clone(&epoch);
            std::thread::Builder::new().name("rust3d-footsteps".into()).spawn(move || {
                let mut output: Option<(super::super::preview::OneShot, Instant, u64)> = None;
                let mut variant: u32 = 0;
                loop {
                    let event = if output.is_some() {
                        receive.recv_timeout(Duration::from_millis(20))
                    } else {
                        receive.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    let current = generation.load(Ordering::Acquire);
                    if output.as_ref().is_some_and(|(_, started, e)|
                        *e != current || started.elapsed() > Duration::from_millis(190))
                    {
                        output = None;
                    }
                    match event {
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => break,
                        Ok(event) if event.epoch != current => continue,
                        Ok(event) => {
                            variant = variant.wrapping_add(1);
                            let pcm = render_contact(event.speed, gain, variant);
                            if generation.load(Ordering::Acquire) != event.epoch { continue; }
                            // Never retain multiple device handles per player.
                            drop(output.take());
                            match super::super::preview::play_mono(RATE, pcm) {
                                Ok(clip) => output = Some((clip, Instant::now(), event.epoch)),
                                Err(error) => { let _ = send_error.try_send(error.to_string()); break; }
                            }
                        }
                    }
                }
            })?;
            Ok(Self { send, errors, epoch })
        }

        pub fn post(&self, speed: f32) -> Option<String> {
            if let Ok(error) = self.errors.try_recv() { return Some(error); }
            // A busy driver should drop an effect, not queue stale rhythm or
            // stall movement. The next actual foot contact is the retry.
            let event = Trigger { speed, epoch: self.epoch.load(Ordering::Acquire) };
            let _ = self.send.try_send(event);
            None
        }

        pub fn stop(&self) { self.epoch.fetch_add(1, Ordering::AcqRel); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(collision: Vec<crate::physics::Body>) -> crate::gameplay::PlaySession {
        use glam::Vec3;
        let mut p = crate::gameplay::PlaySession::new(crate::viewport::OrbitCamera {
            target: Vec3::new(0., 1.6, -1.), distance: 1., yaw: 0., pitch: 0., roll: 0.,
        }, collision, None);
        assert!(p.set_pace(1.65, 4.));
        p
    }

    #[test]
    fn footsteps_follow_solved_contacts_and_ignore_the_camera_toggle() {
        use glam::{Mat4, Vec2, Vec3};
        let (mut plain, mut sway) = (player(vec![]), player(vec![]));
        sway.set_camera_sway(true);
        let mut heard = 0;
        for i in 0..480 {
            if i == 137 { sway.set_camera_sway(false); }
            if i == 226 { sway.set_camera_sway(true); }
            plain.tick(1. / 120., 0., 1., Vec2::ZERO, false, false);
            sway.tick(1. / 120., 0., 1., Vec2::ZERO, false, false);
            let event = plain.take_step_contact();
            assert_eq!(event, sway.take_step_contact());
            assert!(plain.take_step_contact().is_none());
            heard += usize::from(event.is_some());
        }
        assert!((7..=8).contains(&heard), "{heard} contacts during four seconds of walking");

        plain.clear_input();
        for _ in 0..120 {
            plain.tick(1. / 120., 0., 0., Vec2::ZERO, false, false);
            assert!(plain.take_step_contact().is_none());
        }
        plain.tick(1. / 120., 0., 1., Vec2::ZERO, true, true);
        for _ in 0..40 {
            plain.tick(1. / 120., 0., 1., Vec2::ZERO, false, true);
            assert_eq!(plain.ground_speed(), 0.);
            assert!(plain.take_step_contact().is_none());
        }
        let wall = crate::physics::Body {
            transform: Mat4::from_translation(Vec3::new(0., 1., -1.5)),
            bounds_min: Vec3::new(-2., -1., -0.15),
            bounds_max: Vec3::new(2., 1., 0.15),
            settings: crate::physics::PhysicsSettings::default(),
        };
        let mut blocked = player(vec![wall]);
        for i in 0..240 {
            blocked.tick(1. / 120., 0., 1., Vec2::ZERO, false, true);
            let current = blocked.take_step_contact();
            if i >= 130 { assert!(current.is_none(), "No contacts while blocked"); }
        }
    }

    #[test]
    fn render_walk_stop_and_run_from_the_actual_simulation() -> anyhow::Result<()> {
        let mut p = player(Vec::new());
        let mut mix = vec![0_u8; RATE as usize * 5 * 2];
        let mut walk_contacts = 0_u32;
        let mut sprint_contacts = 0_u32;
        for tick in 0..600 {
            let walk = (36..270).contains(&tick);
            let sprint = (328..560).contains(&tick);
            p.tick(1. / 120., 0., f32::from(walk || sprint), glam::Vec2::ZERO, false, sprint);
            if let Some(speed) = p.take_step_contact() {
                if walk { walk_contacts += 1; }
                if sprint { sprint_contacts += 1; }
                let pcm = render_contact(speed, 0.72, walk_contacts + sprint_contacts);
                let offset = tick * RATE as usize / 120 * 2;
                let count = pcm.len().min(mix.len() - offset);
                mix[offset..offset + count].copy_from_slice(&pcm[..count]);
            }
        }
        assert!((3..=4).contains(&walk_contacts));
        assert!((5..=6).contains(&sprint_contacts));
        // Compare a quiet interval after the last walking effect decays and
        // before the first true running contact can happen.
        assert!(mix[2 * RATE as usize * 25 / 10..2 * RATE as usize * 27 / 10]
            .iter().all(|sample| *sample == 0));
        if let Some(path) = std::env::var_os("RUST3D_FOOTSTEP_SAMPLE") {
            std::fs::write(path, super::super::encode(RATE, 1, &mix))?;
        }
        eprintln!("Step simulation: {walk_contacts} walk contacts, {sprint_contacts} sprint contacts");
        Ok(())
    }

    #[test]
    fn effects_are_bounded_distinct_and_runnable_without_a_sound_card() {
        let quiet = render_contact(1.65, 0.65, 0);
        let next = render_contact(1.65, 0.65, 1);
        let fast = render_contact(4., 0.65, 0);
        assert_eq!(quiet.len(), SAMPLES * 2);
        assert_eq!(&quiet[..2], &[0, 0]);
        assert_eq!(&quiet[quiet.len() - 2..], &[0, 0]);
        assert_ne!(quiet, next);
        let energy = |data: &[u8]| data.chunks_exact(2).map(|x|
            (i16::from_le_bytes([x[0], x[1]]) as f64).powi(2)).sum::<f64>();
        assert!(energy(&quiet) > 1. && energy(&fast) > energy(&quiet) * 1.4);
        assert!(render_contact(4., 0., 0).iter().all(|sample| *sample == 0));
        let peak = fast.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]).unsigned_abs()).max().unwrap();
        assert!(peak > 2000 && peak < 24000);
    }
}
