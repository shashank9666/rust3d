//! CPU-only fixed-step Play Test. No window, adapter, audio or editor startup.
use crate::{
    game_course::{Course, Phase, Run},
    gameplay::PlaySession,
    project::Project,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Read, path::Path};

const MAX_TICKS: u32 = 108_000;
const HZ: u32 = 60;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    ticks: u32,
    #[serde(default)]
    forward: f32,
    #[serde(default)]
    right: f32,
    #[serde(default)]
    look: glam::Vec2,
    #[serde(default)]
    sprint: bool,
    #[serde(default)]
    jump: bool,
    #[serde(default)]
    interact: bool,
    #[serde(default)]
    skip: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replay {
    steps: Vec<Step>,
    expect: Option<String>,
}

impl Replay {
    fn read(path: Option<&Path>, ticks: Option<u32>) -> Result<Self> {
        let replay = if let Some(file) = path {
            ensure!(ticks.is_none(), "Use --ticks or --replay, not both");
            let mut bytes = Vec::new();
            let input = std::fs::File::open(file).context("Open replay")?;
            ensure!(input.metadata()?.is_file(), "Expected a replay file");
            input.take(262145).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 262144, "Replay exceeds 256 KiB");
            serde_json::from_slice(&bytes).context("Invalid replay JSON")?
        } else {
            Self {
                steps: vec![Step {
                    ticks: ticks.unwrap_or(HZ),
                    ..Default::default()
                }],
                expect: None,
            }
        };
        ensure!(!replay.steps.is_empty(), "Replay has no steps");
        let mut left = MAX_TICKS;
        for (i, s) in replay.steps.iter().enumerate() {
            ensure!(
                s.ticks > 0 && s.ticks <= left,
                "Step {i}: positive ticks required; limit {MAX_TICKS} total"
            );
            ensure!(
                s.forward.abs() <= 1. && s.right.abs() <= 1. && s.look.abs().max_element() <= 4096.,
                "Step {i}: axes must be in [-1,1] and look in [-4096,4096]"
            );
            left -= s.ticks;
        }
        if let Some(expected) = replay.expect.as_deref() {
            ensure!(
                matches!(
                    expected,
                    "free_play" | "intro" | "playing" | "outro" | "complete" | "failed"
                ),
                "Unknown expected phase"
            );
        }
        Ok(replay)
    }
}

fn phase(run: Option<&Run>) -> &'static str {
    match run.map(|run| run.phase) {
        None => "free_play",
        Some(Phase::Intro) => "intro",
        Some(Phase::Playing) => "playing",
        Some(Phase::Outro) => "outro",
        Some(Phase::Complete) => "complete",
        Some(Phase::Failed) => "failed",
    }
}

fn simulate(path: &Path, replay: Replay) -> Result<Value> {
    let project = Project::open_existing(path)?;
    let course = Course::load(&project.root)?;
    let player_fov = crate::editor::project_player_fov(&project.root)?;
    let mut bounds = std::collections::HashMap::new();
    let (mut player, _) =
        PlaySession::from_project(&project, Default::default(), course.as_ref(), |i| {
            *bounds
                .entry(i)
                .or_insert_with(|| project.assets[i].mesh.bounds())
        })?;
    let mut game = course.map(|course| Run::for_player(course, &player));
    if let Some(run) = &mut game {
        run.logic.enable_trace();
    }
    let mut ticks = 0;
    let dt = 1. / HZ as f32;
    let mut transitions = vec![json!({"tick":0, "phase":phase(game.as_ref())})];
    'steps: for step in replay.steps {
        for index in 0..step.ticks {
            ticks += 1;
            let first = index == 0;
            let previous = phase(game.as_ref());
            if let Some(run) = game.as_mut().filter(|run| run.phase != Phase::Playing) {
                run.update_shot(dt, first && step.skip);
            } else {
                player.tick(
                    dt,
                    step.right,
                    step.forward,
                    step.look,
                    first && step.jump,
                    step.sprint,
                );
                if let Some(run) = &mut game {
                    player.advance_course(run, dt, step.sprint, first && step.interact);
                }
            }
            ensure!(
                player.feet().is_finite(),
                "Nonfinite position at tick {ticks}"
            );
            let current = phase(game.as_ref());
            if current != previous {
                transitions.push(json!({"tick":ticks, "phase":current}));
            }
            if matches!(current, "complete" | "failed") {
                break 'steps;
            }
        }
    }
    let run = game.as_ref();
    let result = phase(run);
    let ok = replay
        .expect
        .as_deref()
        .map_or(result != "failed", |expected| expected == result);
    let trace: Vec<_> = run
        .and_then(|r| r.logic.trace())
        .into_iter()
        .flatten()
        .map(|e| json!({"node":e.id,"seconds":e.at,"branch":e.branch,"score":e.score}))
        .collect();
    let player_view = player.camera();
    let (camera, fov) = run.map_or((player_view, player_fov), |r| {
        r.view_frame(player_view, player_fov)
    });
    Ok(json!({
        "camera":{"fov_deg":fov,"blend_blocked":run.is_some_and(|r|r.blend_blocked),"eye":camera.eye(),"yaw_rad":camera.yaw,"pitch_rad":camera.pitch},
        "ok":ok, "mode":"headless", "hz":HZ, "ticks":ticks, "actors":project.actors.len(),
        "phase":result, "expected":replay.expect, "feet":player.feet(),
        "objective":run.map(Run::objective), "failure":run.filter(|r| r.phase == Phase::Failed).and_then(Run::failure_text),
        "score":run.map(|r| r.logic.score), "transitions":transitions, "logic_trace":trace
    }))
}

pub(crate) fn run(path: &Path, replay: Option<&Path>, ticks: Option<u32>) -> bool {
    let report = Replay::read(replay, ticks)
        .and_then(|inputs| simulate(path, inputs))
        .unwrap_or_else(|error| json!({"ok":false,"mode":"headless","error":format!("{error:#}")}));
    println!("{report}");
    report["ok"] == true
}
